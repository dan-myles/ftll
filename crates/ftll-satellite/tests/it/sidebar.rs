//! Thread management and search through the protocol, on a scripted backend.

use std::time::Duration;

use ftll_protocol::{
    Command, ErrorCode, Project, Reply, Request, SearchHit, Shelf, StreamItem, Thread, ThreadId,
    ThreadStatus, TurnItemBody,
};
use ftll_testkit::{Client, Daemon};

pub(crate) async fn add_project(client: &mut Client, path: &std::path::Path) -> Project {
    match client
        .command(Command::ProjectAdd {
            path: path.to_str().unwrap().into(),
        })
        .await
    {
        Ok(Reply::Project { project }) => project,
        other => panic!("expected a project, got {other:?}"),
    }
}

pub(crate) async fn create_thread(client: &mut Client, project: &Project) -> Thread {
    match client
        .command(Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("expected a thread, got {other:?}"),
    }
}

async fn search(client: &mut Client, query: &str) -> Vec<SearchHit> {
    match client
        .command(Command::ThreadSearch {
            query: query.into(),
            limit: 20,
            channel: None,
        })
        .await
    {
        Ok(Reply::SearchResults { hits, .. }) => hits,
        other => panic!("expected search results, got {other:?}"),
    }
}

/// The thread as a new shell subscriber sees it.
pub(crate) async fn shell_thread(daemon: &Daemon, id: &ThreadId) -> Option<Thread> {
    let mut client = Client::connect(daemon.addr).await;
    client
        .request(Request::SubscribeShell { after: None })
        .await
        .unwrap();
    let snapshot = match client.next_item().await {
        StreamItem::Shell(snapshot) => snapshot,
        other => panic!("expected a shell snapshot, got {other:?}"),
    };
    snapshot.threads.into_iter().find(|t| &t.id == id)
}

/// Sends `text` and waits until the thread is idle again with its reply recorded.
pub(crate) async fn converse(client: &mut Client, daemon: &Daemon, thread: &ThreadId, text: &str) {
    client
        .command(Command::MessageSend {
            thread: thread.clone(),
            text: text.into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();
    for _ in 0..200 {
        if shell_thread(daemon, thread)
            .await
            .is_some_and(|t| !t.status.is_running())
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the reply to {text:?} never finished");
}

#[tokio::test]
async fn search_finds_a_reply_after_a_restart_and_follows_renames_and_deletes() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let quokka = create_thread(&mut client, &project).await;
    let other = create_thread(&mut client, &project).await;
    converse(
        &mut client,
        &daemon,
        &quokka.id,
        "say The quokka lives on Rottnest Island",
    )
    .await;
    converse(&mut client, &daemon, &other.id, "say Nothing to see here").await;
    drop(client);
    daemon.stop();

    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let hits = search(&mut client, "rottnest").await;
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0].thread, quokka.id);
    assert!(
        hits[0].snippet.as_deref().unwrap().contains("Rottnest"),
        "the snippet shows the match: {hits:?}"
    );
    assert!(hits[0].item.is_some());
    assert_eq!(
        search(&mut client, "quok").await.len(),
        1,
        "a prefix matches while typing"
    );
    assert_eq!(
        search(&mut client, "\"quokka").await.len(),
        1,
        "stray syntax is literal"
    );

    client
        .command(Command::ThreadRename {
            thread: quokka.id.clone(),
            title: "  Marsupial   notes ".into(),
        })
        .await
        .unwrap();
    let hits = search(&mut client, "marsupial").await;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title, "Marsupial notes");
    assert_eq!(hits[0].snippet, None, "a title match needs no passage");
    let titled: Vec<ThreadId> = search(&mut client, "new thread")
        .await
        .into_iter()
        .map(|h| h.thread)
        .collect();
    assert_eq!(
        titled,
        std::slice::from_ref(&other.id),
        "the old title is gone from the index"
    );
    assert!(
        daemon
            .backend
            .titles
            .lock()
            .unwrap()
            .iter()
            .any(|(_, title)| title == "Marsupial notes"),
        "OpenCode is told the title, so it won't title over it"
    );

    client
        .command(Command::ThreadDelete {
            thread: quokka.id.clone(),
        })
        .await
        .unwrap();
    assert!(search(&mut client, "rottnest").await.is_empty());
    assert!(search(&mut client, "marsupial").await.is_empty());
    assert_eq!(
        daemon.backend.deleted.lock().unwrap().len(),
        1,
        "the backend session went too"
    );
    assert!(shell_thread(&daemon, &quokka.id).await.is_none());

    client
        .command(Command::ThreadShelve {
            thread: other.id.clone(),
            shelf: Shelf::Archived,
        })
        .await
        .unwrap();
    assert!(
        search(&mut client, "nothing").await.is_empty(),
        "archived threads leave search"
    );
    let refused = client
        .command(Command::MessageSend {
            thread: other.id.clone(),
            text: "hello?".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap_err();
    assert_eq!(
        refused.code,
        ErrorCode::Conflict,
        "archived threads take no messages"
    );
}

#[tokio::test]
async fn a_fork_from_a_reply_copies_the_history_up_to_it() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    converse(&mut client, &daemon, &thread.id, "say first answer").await;
    converse(&mut client, &daemon, &thread.id, "say second answer").await;

    client
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    let StreamItem::Thread(snapshot) = client.next_item().await else {
        panic!("expected a thread snapshot");
    };
    let first_reply = snapshot
        .items
        .iter()
        .find(|i| matches!(&i.body, TurnItemBody::AssistantMessage { text, .. } if text == "first answer"))
        .unwrap()
        .id
        .clone();

    let fork = match client
        .command(Command::ThreadFork {
            thread: thread.id.clone(),
            item: Some(first_reply),
        })
        .await
    {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("expected the fork, got {other:?}"),
    };
    assert_eq!(fork.title, "New thread (fork)");
    assert_eq!(fork.project, project.id);
    let users: Vec<String> = snapshot
        .items
        .iter()
        .filter(|i| matches!(i.body, TurnItemBody::UserMessage { .. }))
        .map(|i| daemon.backend.prompts.lock().unwrap()[i.run.as_ref().unwrap()].clone())
        .collect();
    let at = daemon.backend.forked.lock().unwrap()[0].1.clone();
    assert_eq!(at.keep, users[..1], "the first turn is kept");
    assert_eq!(at.later, users[1..], "and the backend is told where it stops");

    let mut reader = Client::connect(daemon.addr).await;
    reader
        .request(Request::SubscribeThread {
            thread: fork.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    let StreamItem::Thread(forked) = reader.next_item().await else {
        panic!("expected the fork's snapshot");
    };
    let bodies: Vec<TurnItemBody> = forked.items.into_iter().map(|i| i.body).collect();
    assert_eq!(
        bodies,
        [
            TurnItemBody::UserMessage {
                text: "say first answer".into(),
                attachments: Vec::new(),
            },
            TurnItemBody::AssistantMessage {
                text: "first answer".into(),
                streaming: false
            },
        ]
    );

    converse(
        &mut client,
        &daemon,
        &fork.id,
        "say the fork answers on its own session",
    )
    .await;
    assert_eq!(search(&mut client, "own session").await[0].thread, fork.id);
}

#[tokio::test]
async fn a_reply_is_unread_and_new_activity_wakes_a_snoozed_thread() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let first = create_thread(&mut client, &project).await;
    let second = create_thread(&mut client, &project).await;

    converse(&mut client, &daemon, &first.id, "hello").await;
    let read = shell_thread(&daemon, &first.id).await.unwrap();
    assert!(read.sidebar.unread, "a finished reply is unread");
    assert_eq!(read.status, ThreadStatus::Idle);
    client
        .command(Command::ThreadMarkRead {
            thread: first.id.clone(),
            through: read.sidebar.finished,
        })
        .await
        .unwrap();
    client
        .command(Command::ThreadShelve {
            thread: first.id.clone(),
            shelf: Shelf::Snoozed { until: None },
        })
        .await
        .unwrap();
    client
        .command(Command::ThreadReorder {
            threads: vec![second.id.clone(), first.id.clone()],
        })
        .await
        .unwrap();
    let snoozed = shell_thread(&daemon, &first.id).await.unwrap();
    assert_eq!(snoozed.sidebar.shelf, Shelf::Snoozed { until: None });
    assert_eq!(snoozed.sidebar.rank, Some(1));
    assert!(!snoozed.sidebar.unread);
    assert_eq!(
        shell_thread(&daemon, &second.id).await.unwrap().sidebar.rank,
        Some(0)
    );

    converse(&mut client, &daemon, &first.id, "again").await;
    let woken = shell_thread(&daemon, &first.id).await.unwrap();
    assert_eq!(woken.sidebar.shelf, Shelf::Active, "a new message wakes it");
    assert_eq!(woken.sidebar.rank, None, "at the top");
    assert!(woken.sidebar.unread);

    client
        .command(Command::ThreadRegenerateTitle {
            thread: first.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(
        shell_thread(&daemon, &first.id).await.unwrap().title,
        "A generated title"
    );
}

#[tokio::test]
async fn scratch_threads_get_a_folder_that_can_become_a_project() {
    let data = tempfile::tempdir().unwrap();
    let options = ftll_satellite::manage::Options {
        scratch_dir: Some(data.path().join("scratch")),
        settle_after: None,
        database: None,
        title_retry: None,
        keep_merged: false,
        question_files: None,
        max_runtime_mode: None,
        doctor: None,
    };
    let daemon = Daemon::start_with(data.path(), options).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = match client.command(Command::ScratchCreate { model: None }).await {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("expected a scratch thread, got {other:?}"),
    };
    let Ok(Reply::Projects { projects }) = client.command(Command::ProjectList).await else {
        panic!("expected projects");
    };
    let scratch = projects.iter().find(|p| p.id == thread.project).unwrap();
    assert!(scratch.sidebar.scratch);
    assert!(
        std::path::Path::new(&scratch.path).is_dir(),
        "the daemon made the folder"
    );
    assert!(scratch.path.contains("/scratch/"), "{}", scratch.path);
    client
        .command(Command::ProjectPromote {
            project: scratch.id.clone(),
        })
        .await
        .unwrap();
    let Ok(Reply::Projects { projects }) = client.command(Command::ProjectList).await else {
        panic!("expected projects");
    };
    assert!(!projects[0].sidebar.scratch, "turned into a project in place");
}

#[tokio::test]
async fn without_a_scratch_folder_scratch_is_refused_and_projects_pin_and_archive() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let refused = client
        .command(Command::ScratchCreate { model: None })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unsupported);

    let project = add_project(&mut client, folder.path()).await;
    let promote = client
        .command(Command::ProjectPromote {
            project: project.id.clone(),
        })
        .await
        .unwrap_err();
    assert_eq!(
        promote.code,
        ErrorCode::BadRequest,
        "only scratch folders promote"
    );
    for command in [
        Command::ProjectPin {
            project: project.id.clone(),
            pinned: true,
        },
        Command::ProjectArchive {
            project: project.id.clone(),
            archived: true,
        },
    ] {
        client.command(command).await.unwrap();
    }
    let Ok(Reply::Projects { projects }) = client.command(Command::ProjectList).await else {
        panic!("expected projects");
    };
    assert!(projects[0].sidebar.pinned && projects[0].sidebar.archived);
}

// Regressions from the review of 067b541. Each failed there.

pub(crate) async fn transcript(daemon: &Daemon, id: &ThreadId) -> ftll_protocol::ThreadSnapshot {
    let mut client = Client::connect(daemon.addr).await;
    client
        .request(Request::SubscribeThread {
            thread: id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    match client.next_item().await {
        StreamItem::Thread(snapshot) => snapshot,
        other => panic!("expected a thread snapshot, got {other:?}"),
    }
}

/// Every shell event so far, in log order.
async fn shell_events(daemon: &Daemon) -> Vec<ftll_protocol::Event> {
    let mut client = Client::connect(daemon.addr).await;
    client
        .request(Request::SubscribeShell {
            after: Some(ftll_protocol::Seq(0)),
        })
        .await
        .unwrap();
    let mut events = Vec::new();
    while let Ok(item) = tokio::time::timeout(Duration::from_millis(300), client.next_item()).await {
        if let StreamItem::Event(record) = item {
            events.push(record.event);
        }
    }
    events
}

/// The ids the user messages of `snapshot` were sent under.
fn user_ids(backend: &ftll_testkit::Scripted, snapshot: &ftll_protocol::ThreadSnapshot) -> Vec<String> {
    let prompts = backend.prompts.lock().unwrap();
    snapshot
        .items
        .iter()
        .filter(|i| matches!(i.body, TurnItemBody::UserMessage { .. }))
        .map(|i| prompts[i.run.as_ref().unwrap()].clone())
        .collect()
}

pub(crate) fn reply_saying(
    snapshot: &ftll_protocol::ThreadSnapshot,
    said: &str,
) -> ftll_protocol::TurnItemId {
    snapshot
        .items
        .iter()
        .find(|i| matches!(&i.body, TurnItemBody::AssistantMessage { text, .. } if text == said))
        .unwrap()
        .id
        .clone()
}

pub(crate) async fn fork(client: &mut Client, thread: &ThreadId, item: ftll_protocol::TurnItemId) -> Thread {
    match client
        .command(Command::ThreadFork {
            thread: thread.clone(),
            item: Some(item),
        })
        .await
    {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("expected the fork, got {other:?}"),
    }
}

#[tokio::test]
async fn a_fork_after_a_failed_send_names_the_next_turn_as_its_end() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    converse(&mut client, &daemon, &thread.id, "fail please").await;
    converse(&mut client, &daemon, &thread.id, "say apple").await;
    converse(&mut client, &daemon, &thread.id, "say banana").await;
    let snapshot = transcript(&daemon, &thread.id).await;
    let users = user_ids(&daemon.backend, &snapshot);
    assert_eq!(users.len(), 3);

    fork(&mut client, &thread.id, reply_saying(&snapshot, "apple")).await;
    let at = daemon.backend.forked.lock().unwrap()[0].1.clone();
    // Every message's id is minted before sending, so the failed one is named too, among those
    // kept: the backend never received it, so it skips it. The fork stops at the banana turn.
    // Counting turns the backend has forked one turn late here.
    assert_eq!(at.keep, users[..2]);
    assert_eq!(at.later, users[2..]);
}

#[tokio::test]
async fn a_fork_of_a_fork_cuts_at_the_ids_the_backend_gave_the_copies() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    converse(&mut client, &daemon, &thread.id, "say first").await;
    converse(&mut client, &daemon, &thread.id, "say second").await;
    let source = transcript(&daemon, &thread.id).await;
    let first = fork(&mut client, &thread.id, reply_saying(&source, "second")).await;
    let copied = transcript(&daemon, &first.id).await;
    assert_eq!(copied.items.len(), source.items.len());
    fork(&mut client, &first.id, reply_saying(&copied, "first")).await;

    let at = daemon.backend.forked.lock().unwrap()[1].1.clone();
    let source_users = user_ids(&daemon.backend, &source);
    assert_eq!(
        at.keep,
        [format!("{}@fork1", source_users[0])],
        "the fork's own id for the kept message"
    );
    assert_eq!(at.later, [format!("{}@fork1", source_users[1])]);
}

#[tokio::test]
async fn an_archive_racing_a_send_never_lets_a_run_start_after_it() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut setup = Client::connect(daemon.addr).await;
    let project = add_project(&mut setup, folder.path()).await;
    let mut threads = Vec::new();
    for _ in 0..60 {
        threads.push(create_thread(&mut setup, &project).await);
    }
    let mut sender = Client::connect(daemon.addr).await;
    let mut archiver = Client::connect(daemon.addr).await;
    for thread in &threads {
        let (sent, archived) = tokio::join!(
            sender.command(Command::MessageSend {
                thread: thread.id.clone(),
                text: "hang".into(),
                attachments: Vec::new(),
                delivery: ftll_protocol::composer::Delivery::Queue,
            }),
            archiver.command(Command::ThreadShelve {
                thread: thread.id.clone(),
                shelf: Shelf::Archived,
            }),
        );
        archived.unwrap();
        if let Err(error) = sent {
            assert_eq!(error.code, ErrorCode::Conflict, "{error:?}");
        }
    }
    let events = shell_events(&daemon).await;
    for thread in &threads {
        let mine = |e: &&ftll_protocol::Event| e.thread() == Some(&thread.id);
        let archived = events.iter().filter(mine).position(|e| {
            matches!(e, ftll_protocol::Event::ThreadPlaced { place, .. } if place.shelf == Shelf::Archived)
        });
        let started = events
            .iter()
            .filter(mine)
            .position(|e| matches!(e, ftll_protocol::Event::RunStarted { .. }));
        if let (Some(archived), Some(started)) = (archived, started) {
            assert!(started < archived, "a run started after its thread was archived");
        }
    }
}

#[tokio::test]
async fn undo_puts_back_the_shelf_and_rank_and_refuses_when_the_thread_moved() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    client
        .command(Command::ThreadReorder {
            threads: vec![thread.id.clone()],
        })
        .await
        .unwrap();
    let Ok(Reply::Placed { before, revision, .. }) = client
        .command(Command::ThreadShelve {
            thread: thread.id.clone(),
            shelf: Shelf::Archived,
        })
        .await
    else {
        panic!("expected the placements");
    };
    assert_eq!(before.rank, Some(0));
    let undo = Command::ThreadRestore {
        thread: thread.id.clone(),
        place: before,
        revision,
    };
    client.command(undo.clone()).await.unwrap();
    let restored = shell_thread(&daemon, &thread.id).await.unwrap();
    assert_eq!(
        restored.sidebar.placement(),
        before,
        "the dragged rank comes back too"
    );

    let again = client.command(undo).await.unwrap_err();
    assert_eq!(
        again.code,
        ErrorCode::Conflict,
        "undo doesn't claim success when nothing changed"
    );
}

#[tokio::test]
async fn a_regenerated_title_never_replaces_a_rename_made_while_it_was_written() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    daemon
        .backend
        .hold_titles
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let mut regenerating = Client::connect(daemon.addr).await;
    let id = thread.id.clone();
    let regenerate = tokio::spawn(async move {
        regenerating
            .command(Command::ThreadRegenerateTitle { thread: id })
            .await
    });
    daemon.backend.generating.notified().await;
    client
        .command(Command::ThreadRename {
            thread: thread.id.clone(),
            title: "Chosen by hand".into(),
        })
        .await
        .unwrap();
    daemon.backend.release_title.notify_one();
    let refused = regenerate.await.unwrap().unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict);
    assert_eq!(
        shell_thread(&daemon, &thread.id).await.unwrap().title,
        "Chosen by hand"
    );
    let titles = daemon.backend.titles.lock().unwrap();
    assert_eq!(
        titles.last().map(|(_, title)| title.as_str()),
        Some("Chosen by hand"),
        "OpenCode isn't given the stale title either"
    );
}

#[tokio::test]
async fn a_read_that_saw_one_reply_leaves_a_newer_one_unread() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    converse(&mut client, &daemon, &thread.id, "one").await;
    let seen = shell_thread(&daemon, &thread.id).await.unwrap().sidebar.finished;
    converse(&mut client, &daemon, &thread.id, "two").await;
    client
        .command(Command::ThreadMarkRead {
            thread: thread.id.clone(),
            through: seen,
        })
        .await
        .unwrap();
    assert!(shell_thread(&daemon, &thread.id).await.unwrap().sidebar.unread);
}

#[tokio::test]
async fn two_resumes_of_one_stopped_run_start_one_run() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    converse(&mut client, &daemon, &thread.id, "fail now").await;
    assert_eq!(
        shell_thread(&daemon, &thread.id).await.unwrap().status,
        ThreadStatus::Failed
    );
    let mut other = Client::connect(daemon.addr).await;
    let after = shell_thread(&daemon, &thread.id).await.unwrap().sidebar.finished;
    let resume = || Command::ThreadResume {
        thread: thread.id.clone(),
        after,
    };
    let (a, b) = tokio::join!(client.command(resume()), other.command(resume()));
    assert_eq!([&a, &b].iter().filter(|r| r.is_ok()).count(), 1, "{a:?} {b:?}");
    tokio::time::sleep(Duration::from_millis(100)).await;
    let late = client.command(resume()).await.unwrap_err();
    assert_eq!(late.code, ErrorCode::Conflict, "nothing to resume once it ran");
    let continued = daemon
        .backend
        .sent
        .lock()
        .unwrap()
        .iter()
        .filter(|t| *t == "continue")
        .count();
    assert_eq!(continued, 1);
}

#[tokio::test]
async fn a_delete_that_timed_out_after_deleting_still_deletes_the_thread() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    daemon
        .backend
        .delete_timeouts
        .store(1, std::sync::atomic::Ordering::SeqCst);
    client
        .command(Command::ThreadDelete {
            thread: thread.id.clone(),
        })
        .await
        .unwrap();
    assert!(shell_thread(&daemon, &thread.id).await.is_none());
}

#[tokio::test]
async fn title_generation_and_forks_are_refused_where_the_backend_cannot() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    daemon
        .backend
        .abilities
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    assert!(
        !thread.sidebar.can.generate_title && !thread.sidebar.can.fork,
        "the UI hides both"
    );
    for command in [
        Command::ThreadRegenerateTitle {
            thread: thread.id.clone(),
        },
        Command::ThreadFork {
            thread: thread.id.clone(),
            item: None,
        },
    ] {
        assert_eq!(
            client.command(command).await.unwrap_err().code,
            ErrorCode::Unsupported
        );
    }
}

#[tokio::test]
async fn an_empty_scratch_folder_goes_with_its_last_thread_and_a_used_one_stays() {
    let data = tempfile::tempdir().unwrap();
    let options = ftll_satellite::manage::Options {
        scratch_dir: Some(data.path().join("scratch")),
        settle_after: None,
        database: None,
        title_retry: None,
        keep_merged: false,
        question_files: None,
        max_runtime_mode: None,
        doctor: None,
    };
    let daemon = Daemon::start_with(data.path(), options).await;
    let mut client = Client::connect(daemon.addr).await;
    let mut folders = Vec::new();
    for used in [false, true] {
        let Ok(Reply::Thread { thread }) = client.command(Command::ScratchCreate { model: None }).await
        else {
            panic!("expected a scratch thread");
        };
        let Ok(Reply::Projects { projects }) = client.command(Command::ProjectList).await else {
            panic!("expected projects");
        };
        let folder =
            std::path::PathBuf::from(&projects.iter().find(|p| p.id == thread.project).unwrap().path);
        if used {
            std::fs::write(folder.join("notes.txt"), "keep me").unwrap();
        }
        client
            .command(Command::ThreadDelete {
                thread: thread.id.clone(),
            })
            .await
            .unwrap();
        folders.push(folder);
    }
    assert!(!folders[0].exists(), "an empty scratch folder is removed");
    assert!(
        folders[1].join("notes.txt").exists(),
        "files in a scratch folder are never deleted"
    );
}

// Regressions from the review of bfd6358.

#[tokio::test]
async fn an_undo_is_refused_after_the_thread_went_away_and_came_back_to_the_same_place() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    let shelve = |shelf| Command::ThreadShelve {
        thread: thread.id.clone(),
        shelf,
    };
    let Ok(Reply::Placed { before, revision, .. }) = client.command(shelve(Shelf::Archived)).await else {
        panic!("expected the placements");
    };
    let mut other = Client::connect(daemon.addr).await;
    other.command(shelve(Shelf::Active)).await.unwrap();
    other.command(shelve(Shelf::Archived)).await.unwrap();
    let stale = client
        .command(Command::ThreadRestore {
            thread: thread.id.clone(),
            place: before,
            revision,
        })
        .await
        .unwrap_err();
    assert_eq!(
        stale.code,
        ErrorCode::Conflict,
        "the first archive's undo doesn't undo the second"
    );
    assert_eq!(
        shell_thread(&daemon, &thread.id).await.unwrap().sidebar.shelf,
        Shelf::Archived
    );
}

#[tokio::test]
async fn a_resume_names_the_stop_it_saw_and_a_later_stop_needs_a_new_one() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    converse(&mut client, &daemon, &thread.id, "fail once").await;
    let first = shell_thread(&daemon, &thread.id).await.unwrap().sidebar.finished;
    converse(&mut client, &daemon, &thread.id, "fail twice").await;
    let stale = client
        .command(Command::ThreadResume {
            thread: thread.id.clone(),
            after: first,
        })
        .await
        .unwrap_err();
    assert_eq!(
        stale.code,
        ErrorCode::Conflict,
        "a delayed click doesn't resume a newer failure"
    );
}

// Resume at reset (U6)
/// A thread stopped on a usage limit resumes when its time comes, from the machine alone: once,
/// also when the resume's request comes again (a crash before its time was cleared), and not at
/// all once the thread stopped again since.
#[tokio::test]
async fn the_machine_resumes_a_thread_at_its_time_once() {
    use ftll_protocol::ResumeAt;
    use ftll_satellite::orchestrator::resume;
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    converse(&mut client, &daemon, &thread.id, "fail once").await;
    let after = shell_thread(&daemon, &thread.id).await.unwrap().sidebar.finished;
    let set = |at| Command::ThreadResumeAt {
        thread: thread.id.clone(),
        resume: Some(ResumeAt { after, at }),
    };
    let later = ftll_satellite::store::now() + 3_600_000;
    assert_eq!(client.command(set(later)).await, Ok(Reply::Accepted));
    assert_eq!(daemon.orchestrator.resume_due().await, 0, "not yet");
    let stored = shell_thread(&daemon, &thread.id).await.unwrap();
    assert_eq!(
        stored.resume_at,
        Some(ResumeAt { after, at: later }),
        "kept on the thread"
    );

    let due = ResumeAt { after, at: 0 };
    client.command(set(0)).await.unwrap();
    let sent = || daemon.backend.sent_prompts.lock().unwrap().len();
    let before = sent();
    assert_eq!(daemon.orchestrator.resume_due().await, 1);
    assert_eq!(sent(), before + 1, "continued");
    assert_eq!(
        shell_thread(&daemon, &thread.id).await.unwrap().resume_at,
        None,
        "cleared"
    );
    let again = daemon
        .orchestrator
        .handle(
            resume::request(&thread.id, &due),
            Command::ThreadResume {
                thread: thread.id.clone(),
                after,
            },
        )
        .await;
    assert!(again.is_ok(), "the same resume again replays its outcome");
    assert_eq!(sent(), before + 1, "and doesn't continue twice");

    // Stopped again since: a resume for the old stop is refused, and cleared.
    for _ in 0..200 {
        if !shell_thread(&daemon, &thread.id)
            .await
            .unwrap()
            .status
            .is_running()
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    converse(&mut client, &daemon, &thread.id, "fail twice").await;
    let before = sent();
    client.command(set(0)).await.unwrap();
    daemon.orchestrator.resume_due().await;
    assert_eq!(sent(), before, "nothing continues a stop it wasn't set for");
    assert_eq!(shell_thread(&daemon, &thread.id).await.unwrap().resume_at, None);
}

fn renamed(title: &str) -> ftll_backend::BackendEventKind {
    ftll_backend::BackendEventKind::Renamed { title: title.into() }
}

async fn title_of(daemon: &Daemon, id: &ThreadId) -> String {
    shell_thread(daemon, id).await.unwrap().title
}

/// Waits until the backend has been told `title` at least `times` times.
async fn told(daemon: &Daemon, title: &str, times: usize) {
    // Polled every 10 ms for up to 60 s: only a real hang reaches the end.
    for _ in 0..6000 {
        let count = daemon
            .backend
            .titles
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, t)| t == title)
            .count();
        if count >= times {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the backend was never told {title:?} {times} times");
}

#[tokio::test]
async fn once_the_user_names_a_thread_backend_titles_never_replace_it_in_any_order() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    client
        .command(Command::ThreadRename {
            thread: thread.id.clone(),
            title: "Chosen title".into(),
        })
        .await
        .unwrap();
    told(&daemon, "Chosen title", 1).await;
    // OpenCode's own title, published before the rename reached it, then the rename's echo.
    let session = ftll_backend::SessionId("ses_0".into());
    daemon.backend.emit_any(&session, renamed("Earlier auto title"));
    daemon.backend.emit_any(&session, renamed("Chosen title"));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(title_of(&daemon, &thread.id).await, "Chosen title");
    told(&daemon, "Chosen title", 2).await;
}

#[tokio::test]
async fn a_forks_first_name_coming_back_late_never_replaces_a_rename() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    converse(&mut client, &daemon, &thread.id, "say hi").await;
    let source = transcript(&daemon, &thread.id).await;
    let forked = fork(&mut client, &thread.id, reply_saying(&source, "hi")).await;
    assert_eq!(forked.sidebar.title_source, ftll_protocol::TitleSource::User);
    client
        .command(Command::ThreadRename {
            thread: forked.id.clone(),
            title: "Mine".into(),
        })
        .await
        .unwrap();
    let session = ftll_backend::SessionId("ses_0-fork1".into());
    daemon.backend.emit_any(&session, renamed("New thread (fork)"));
    daemon.backend.emit_any(&session, renamed("Mine"));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(title_of(&daemon, &forked.id).await, "Mine");
}

#[tokio::test]
async fn a_thread_nobody_named_takes_the_backends_title() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    assert_eq!(thread.sidebar.title_source, ftll_protocol::TitleSource::Auto);
    daemon.backend.emit_any(
        &ftll_backend::SessionId("ses_0".into()),
        renamed("Named by the agent"),
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(title_of(&daemon, &thread.id).await, "Named by the agent");
}

#[tokio::test]
async fn after_a_restart_a_stray_backend_title_is_set_back_to_the_users() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    client
        .command(Command::ThreadRename {
            thread: thread.id.clone(),
            title: "Kept across restarts".into(),
        })
        .await
        .unwrap();
    drop(client);
    daemon.stop();

    let daemon = Daemon::start(data.path()).await;
    daemon.backend.emit_any(
        &ftll_backend::SessionId("ses_0".into()),
        renamed("Something else"),
    );
    told(&daemon, "Kept across restarts", 1).await;
    assert_eq!(title_of(&daemon, &thread.id).await, "Kept across restarts");
}

#[tokio::test]
async fn a_thread_from_before_forks_says_so_instead_of_forking() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    {
        let mut store = ftll_satellite::store::Store::open(&data.path().join("ftlld.sqlite")).unwrap();
        let project: Project = serde_json::from_value(serde_json::json!({
            "id": "p1", "name": "old", "path": folder.path().to_str().unwrap(), "created_at": 1
        }))
        .unwrap();
        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": "t1", "project": "p1", "title": "Old work", "backend": "scripted", "model": null,
            "status": "idle", "created_at": 1, "updated_at": 1,
            "sidebar": { "can": { "generate_title": true, "fork": false, "predates_forks": true } }
        }))
        .unwrap();
        store
            .append(ftll_satellite::store::Batch {
                events: vec![
                    ftll_protocol::Event::ProjectAdded { project },
                    ftll_protocol::Event::ThreadCreated { thread },
                ],
                session: Some((
                    "t1".into(),
                    "scripted".into(),
                    ftll_backend::SessionId("ses_old".into()),
                )),
                ..ftll_satellite::store::Batch::default()
            })
            .unwrap();
    }
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let refused = client
        .command(Command::ThreadFork {
            thread: "t1".into(),
            item: None,
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unsupported);
    assert_eq!(refused.message, ftll_satellite::manage::PREDATES_FORKS);
    assert!(
        daemon.backend.forked.lock().unwrap().is_empty(),
        "nothing is guessed"
    );
}

// Regressions from the review of 25037fc.

#[tokio::test]
async fn an_upgrade_keeps_a_named_threads_title_and_lets_an_unnamed_one_take_the_backends() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = data.path().join("ftlld.sqlite");
    {
        let mut store = ftll_satellite::store::Store::open(&path).unwrap();
        let project: Project = serde_json::from_value(serde_json::json!({
            "id": "p1", "name": "old", "path": folder.path().to_str().unwrap(), "created_at": 1
        }))
        .unwrap();
        let thread = |id: &str, title: &str| -> Thread {
            serde_json::from_value(serde_json::json!({
                "id": id, "project": "p1", "title": title, "backend": "scripted", "model": null,
                "status": "idle", "created_at": 1, "updated_at": 1
            }))
            .unwrap()
        };
        store
            .append(ftll_satellite::store::Batch {
                events: vec![
                    ftll_protocol::Event::ProjectAdded { project },
                    ftll_protocol::Event::ThreadCreated {
                        thread: thread("named", "Named by hand"),
                    },
                    ftll_protocol::Event::ThreadCreated {
                        thread: thread("unnamed", "New thread"),
                    },
                ],
                ..ftll_satellite::store::Batch::default()
            })
            .unwrap();
    }
    // Back to legacy schema 3: before title ownership, search, recorded message ids and subjects.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        "DROP TABLE search; DROP TABLE search_docs; DROP TABLE search_titles; DROP TABLE message_refs; DROP TABLE git_checkpoints; DROP TABLE git_pr_marks; DROP TABLE git_pr_wakes; DROP TABLE clone_jobs; DROP TABLE git_restores; DROP TABLE push_hook_approvals;
         DROP TABLE schema_versions; DROP TABLE thread_composer;
         DROP TRIGGER item_blobs; DROP TABLE queue_attachments; DROP TABLE queue; DROP TABLE usage; DROP TABLE usage_by_run;
         DROP TABLE outbox; DROP TABLE session_starts; DROP TABLE attachment_blobs;
         ALTER TABLE sessions DROP COLUMN mark;
         UPDATE threads SET json = json_remove(json, '$.sidebar');
         INSERT INTO sessions (thread, backend, session) VALUES ('named', 'scripted', 'ses_named');
         INSERT INTO sessions (thread, backend, session) VALUES ('unnamed', 'scripted', 'ses_unnamed');
         PRAGMA user_version = 3;",
    )
    .unwrap();
    drop(conn);

    let daemon = Daemon::start(data.path()).await;
    for session in ["ses_named", "ses_unnamed"] {
        daemon.backend.emit_any(
            &ftll_backend::SessionId(session.into()),
            renamed("From the backend"),
        );
    }
    tokio::time::timeout(Duration::from_secs(60), async {
        while title_of(&daemon, &"unnamed".into()).await != "From the backend" {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the backend's rename reached the upgraded thread");
    assert_eq!(
        title_of(&daemon, &"named".into()).await,
        "Named by hand",
        "a name is never overwritten"
    );
    assert_eq!(title_of(&daemon, &"unnamed".into()).await, "From the backend");
}

#[tokio::test]
async fn renaming_to_the_backends_own_title_still_makes_it_the_users() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    let session = ftll_backend::SessionId("ses_0".into());
    daemon.backend.emit_any(&session, renamed("Chosen"));
    tokio::time::sleep(Duration::from_millis(100)).await;
    client
        .command(Command::ThreadRename {
            thread: thread.id.clone(),
            title: "Chosen".into(),
        })
        .await
        .unwrap();
    daemon.backend.emit_any(&session, renamed("Later backend title"));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(title_of(&daemon, &thread.id).await, "Chosen");
}

#[tokio::test]
async fn a_failed_title_write_is_tried_again_later_with_longer_waits_until_it_takes() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let options = ftll_satellite::manage::Options {
        title_retry: Some(Duration::from_millis(40)),
        ..ftll_satellite::manage::Options::default()
    };
    let daemon = Daemon::start_with(data.path(), options).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    daemon
        .backend
        .title_failures
        .store(3, std::sync::atomic::Ordering::SeqCst);
    let started = std::time::Instant::now();
    client
        .command(Command::ThreadRename {
            thread: thread.id.clone(),
            title: "Eventually".into(),
        })
        .await
        .unwrap();
    // The rename's own write fails; the repair tries at once, then after 40 ms, then after 80 ms,
    // when the fourth write takes.
    told(&daemon, "Eventually", 4).await;
    assert!(
        started.elapsed() >= Duration::from_millis(40 + 80),
        "the retries back off: {:?}",
        started.elapsed()
    );
    tokio::time::sleep(Duration::from_millis(400)).await;
    let writes = daemon.backend.titles.lock().unwrap().len();
    assert_eq!(writes, 4, "nothing more once it took");
}

/// Sends a `Usage` event on `session` and waits until the thread shows it. Backend events apply
/// in order and a batch is fully handled before the next starts, so once this second-of-two marker
/// shows, every event sent before the first was applied and its follow-up work queued.
async fn applied(daemon: &Daemon, session: &ftll_backend::SessionId, thread: &ThreadId) {
    for tokens in [1_001, 1_002] {
        daemon.backend.emit_any(
            session,
            ftll_backend::BackendEventKind::Usage {
                context_tokens: tokens,
            },
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        loop {
            let id = thread.clone();
            let usage = daemon
                .orchestrator
                .read(move |store| store.thread_snapshot(&id))
                .await
                .unwrap()
                .and_then(|snapshot| snapshot.usage);
            if usage.is_some_and(|u| u.context_tokens == tokens) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "marker {tokens} never applied"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

/// While the write a stray started is still on its way, nine more strays make exactly one more
/// write. The write is held until all nine are queued (events, not timing), so load can't merge
/// the first stray into the rest or cut the wait short (S5).
#[tokio::test]
async fn many_strays_for_one_thread_while_a_write_is_on_its_way_make_one_more_write() {
    use std::sync::atomic::Ordering;
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    client
        .command(Command::ThreadRename {
            thread: thread.id.clone(),
            title: "Mine".into(),
        })
        .await
        .unwrap();
    told(&daemon, "Mine", 1).await;
    let session = ftll_backend::SessionId("ses_0".into());
    // The first stray's repair write starts, and is held on its way.
    daemon.backend.hold_title_writes.store(true, Ordering::SeqCst);
    daemon.backend.emit_any(&session, renamed("Stray 0"));
    daemon.backend.title_writing.notified().await;
    // Nine more arrive and are queued while it is out.
    for n in 1..10 {
        daemon.backend.emit_any(&session, renamed(&format!("Stray {n}")));
    }
    applied(&daemon, &session, &thread.id).await;
    daemon.backend.hold_title_writes.store(false, Ordering::SeqCst);
    daemon.backend.release_title_write.notify_one();
    told(&daemon, "Mine", 3).await;
    let writes = daemon
        .backend
        .titles
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, title)| title == "Mine")
        .count();
    assert_eq!(
        writes, 3,
        "the rename, the first stray, and one for the other nine"
    );
    assert_eq!(title_of(&daemon, &thread.id).await, "Mine");
}

#[tokio::test]
async fn a_title_repair_a_restart_cut_short_happens_at_the_next_start() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let project = add_project(&mut client, folder.path()).await;
    let thread = create_thread(&mut client, &project).await;
    // Every write fails, so the repair is still pending when the daemon stops.
    daemon
        .backend
        .title_failures
        .store(usize::MAX, std::sync::atomic::Ordering::SeqCst);
    client
        .command(Command::ThreadRename {
            thread: thread.id.clone(),
            title: "Survives a restart".into(),
        })
        .await
        .unwrap();
    told(&daemon, "Survives a restart", 1).await;
    drop(client);
    daemon.stop();

    // The session is empty and OpenCode gave it no title, so it never says a word: the start
    // alone writes the title.
    let daemon = Daemon::start(data.path()).await;
    told(&daemon, "Survives a restart", 1).await;
    assert_eq!(title_of(&daemon, &thread.id).await, "Survives a restart");
}
