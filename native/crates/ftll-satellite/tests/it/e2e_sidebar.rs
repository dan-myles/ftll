//! Thread management against a real `opencode serve` on a free model: OpenCode titles the thread,
//! a fork from the reply carries the history on OpenCode's side too, regenerate titles it again,
//! and delete removes OpenCode's session.
//!
//! Needs `opencode` 2.x on `PATH` and network access, so it's ignored by default:
//! `cargo test -p ftll-satellite --test it e2e_sidebar:: -- --ignored --nocapture`.

#![cfg(unix)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_backend::SessionId;
use ftll_opencode::{OpenCode, ServerConfig};
use ftll_protocol::{
    Command, Event, Reply, Request, RunOutcome, StreamItem, Thread, ThreadId, ThreadSnapshot, TurnItemBody,
};
use ftll_satellite::Orchestrator;
use ftll_satellite::manage::Options;
use ftll_satellite::store::Store;
use ftll_testkit::Client;

const MODEL: &str = "opencode/big-pickle";

/// Not a test: this test binary plays the satellite's watchdog when started as one (the `ftll`
/// binary is the watchdog in a real satellite).
#[test]
fn watchdog_entry() {
    if std::env::var_os(ftll_opencode::watchdog::SPEC_ENV).is_some() {
        std::process::exit(ftll_opencode::watchdog::run());
    }
}

/// OpenCode's start-up config, with this test binary as its watchdog.
fn server_config() -> ServerConfig {
    let exe = std::env::current_exe().unwrap();
    ServerConfig {
        watchdog: ftll_opencode::watchdog::Launch(
            [
                exe.into_os_string(),
                "--exact".into(),
                "e2e_sidebar::watchdog_entry".into(),
                "--nocapture".into(),
                "--test-threads=1".into(),
            ]
            .into(),
        ),
        ..ServerConfig::default()
    }
}
const WAIT: Duration = Duration::from_secs(180);

async fn command(client: &mut Client, command: Command) -> Reply {
    match client.command(command.clone()).await {
        Ok(reply) => reply,
        Err(error) => panic!("{command:?} failed: {error}"),
    }
}

/// Sends `text` on `thread` over a connection of its own and returns the reply once the run ends.
async fn converse(addr: std::net::SocketAddr, thread: &ThreadId, text: &str) -> String {
    let client = &mut Client::connect(addr).await;
    client
        .request(Request::SubscribeThread {
            thread: thread.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    assert!(matches!(client.next_item().await, StreamItem::Thread(_)));
    command(
        client,
        Command::MessageSend {
            thread: thread.clone(),
            text: text.into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        },
    )
    .await;
    let mut reply = String::new();
    loop {
        let item = tokio::time::timeout(WAIT, client.next_item())
            .await
            .expect("the run ends in time");
        match item {
            StreamItem::Event(record) => match record.event {
                Event::ItemUpserted { item } => {
                    if let TurnItemBody::AssistantMessage {
                        text,
                        streaming: false,
                    } = item.body
                    {
                        reply.push_str(&text);
                    }
                }
                Event::RunFinished { outcome, .. } => {
                    assert_eq!(outcome, RunOutcome::Completed);
                    return reply;
                }
                _ => {}
            },
            // Git status and other news of the thread's workspace.
            StreamItem::Git(_) => {}
            other => panic!("unexpected {other:?}"),
        }
    }
}

async fn thread(orchestrator: &Orchestrator<OpenCode>, id: &ThreadId) -> Option<Thread> {
    let id = id.clone();
    orchestrator.read(move |store| store.thread(&id)).await.unwrap()
}

async fn snapshot(orchestrator: &Orchestrator<OpenCode>, id: &ThreadId) -> ThreadSnapshot {
    let id = id.clone();
    orchestrator
        .read(move |store| store.thread_snapshot(&id))
        .await
        .unwrap()
        .unwrap()
}

async fn session(orchestrator: &Orchestrator<OpenCode>, id: &ThreadId) -> SessionId {
    let id = id.clone();
    orchestrator
        .read(move |store| store.session(&id))
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH and network access"]
async fn opencode_titles_forks_and_deletes_sessions() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (sink, events) = tokio::sync::mpsc::unbounded_channel();
    let backend = Arc::new(OpenCode::start(&server_config(), sink).await.unwrap());
    let opencode = backend.client().expect("opencode is running");
    let store = Store::open(&data.path().join("ftlld.sqlite")).unwrap();
    let orchestrator = Orchestrator::with_options(store, Some(backend.clone()), Options::default()).unwrap();
    tokio::spawn(orchestrator.clone().follow_backend(events));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let serving = orchestrator.clone();
    tokio::spawn(async move { ftll_satellite::serve(listener, "e2e".into(), serving).await });
    let mut client = Client::connect(addr).await;

    let Reply::Project { project } = command(
        &mut client,
        Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        },
    )
    .await
    else {
        panic!("expected a project");
    };
    let Reply::Thread { thread: original } = command(
        &mut client,
        Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: Some(MODEL.into()),
            workspace: Default::default(),
        },
    )
    .await
    else {
        panic!("expected a thread");
    };
    println!("created {} titled {:?}", original.id, original.title);

    let started = Instant::now();
    let reply = converse(
        addr,
        &original.id,
        "Name three marsupials native to Australia, one line each, nothing else.",
    )
    .await;
    println!("reply in {:?}:\n{reply}", started.elapsed());

    // OpenCode names the session itself after the first message; the daemon maps that rename.
    let deadline = Instant::now() + WAIT;
    let title = loop {
        let title = thread(&orchestrator, &original.id).await.unwrap().title;
        if title != "New thread" {
            break title;
        }
        assert!(Instant::now() < deadline, "OpenCode never titled the session");
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    println!("auto title from OpenCode: {title:?}");

    let hits = match command(
        &mut client,
        Command::ThreadSearch {
            query: reply.split_whitespace().next().unwrap().into(),
            limit: 5,
            channel: None,
        },
    )
    .await
    {
        Reply::SearchResults { hits, .. } => hits,
        other => panic!("expected search results, got {other:?}"),
    };
    println!(
        "search for a word of the reply finds: {:?}",
        hits.iter().map(|h| &h.title).collect::<Vec<_>>()
    );
    assert!(hits.iter().any(|h| h.thread == original.id));

    let original_items = snapshot(&orchestrator, &original.id).await.items;
    let answer = original_items
        .iter()
        .find(|i| matches!(i.body, TurnItemBody::AssistantMessage { .. }))
        .unwrap()
        .id
        .clone();
    let Reply::Thread { thread: fork } = command(
        &mut client,
        Command::ThreadFork {
            thread: original.id.clone(),
            item: Some(answer),
        },
    )
    .await
    else {
        panic!("expected the fork");
    };
    let fork_session = session(&orchestrator, &fork.id).await;
    let fork_items = snapshot(&orchestrator, &fork.id).await.items;
    println!(
        "fork {} ({:?}) on OpenCode session {fork_session}: {} items copied, OpenCode holds {} user message(s)",
        fork.id,
        fork.title,
        fork_items.len(),
        opencode.user_messages(&fork_session).await.unwrap().len()
    );
    let recalled = converse(
        addr,
        &fork.id,
        "Repeat the second animal you named, one word, nothing else.",
    )
    .await;
    println!("the fork remembers: {recalled:?}");
    let second = reply
        .lines()
        .filter(|l| !l.trim().is_empty())
        .nth(1)
        .unwrap_or_default()
        .to_lowercase();
    let word = recalled.trim().trim_matches('.').to_lowercase();
    assert!(
        !word.is_empty() && second.contains(&word),
        "the fork's answer {recalled:?} comes from the original reply {reply:?}"
    );

    command(
        &mut client,
        Command::ThreadRegenerateTitle {
            thread: fork.id.clone(),
        },
    )
    .await;
    println!(
        "regenerated title: {:?}",
        thread(&orchestrator, &fork.id).await.unwrap().title
    );

    let session = session(&orchestrator, &original.id).await;
    assert!(
        opencode.user_messages(&session).await.is_ok(),
        "the session exists before"
    );
    command(
        &mut client,
        Command::ThreadDelete {
            thread: original.id.clone(),
        },
    )
    .await;
    let gone = opencode.user_messages(&session).await.unwrap_err();
    println!("after delete, OpenCode says of {session}: {gone}");
    assert!(gone.to_string().contains("404"), "{gone}");
    assert!(thread(&orchestrator, &original.id).await.is_none());
    assert!(
        opencode.user_messages(&fork_session).await.is_ok(),
        "the fork lives on"
    );
}

// Thread extras (U4)
/// `/clear` on a real session: the agent forgets, and a fork from before the clear is refused.
#[tokio::test]
#[ignore = "needs opencode 2.x on PATH and network access"]
async fn opencode_clear_forgets_and_a_fork_from_before_it_is_refused() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (sink, events) = tokio::sync::mpsc::unbounded_channel();
    let backend = Arc::new(OpenCode::start(&server_config(), sink).await.unwrap());
    let opencode = backend.client().expect("opencode is running");
    let store = Store::open(&data.path().join("ftlld.sqlite")).unwrap();
    let orchestrator = Orchestrator::with_options(store, Some(backend.clone()), Options::default()).unwrap();
    tokio::spawn(orchestrator.clone().follow_backend(events));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let serving = orchestrator.clone();
    tokio::spawn(async move { ftll_satellite::serve(listener, "e2e".into(), serving).await });
    let mut client = Client::connect(addr).await;
    let Reply::Project { project } = command(
        &mut client,
        Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        },
    )
    .await
    else {
        panic!("expected a project");
    };
    let Reply::Thread { thread: t } = command(
        &mut client,
        Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: Some(MODEL.into()),
            workspace: Default::default(),
        },
    )
    .await
    else {
        panic!("expected a thread");
    };
    let said = converse(
        addr,
        &t.id,
        "Remember this code word: PELICAN. Reply with OK and nothing else.",
    )
    .await;
    println!("before /clear: {said:?}");
    let old = session(&orchestrator, &t.id).await;

    assert_eq!(
        command(&mut client, Command::ThreadClear { thread: t.id.clone() }).await,
        Reply::Accepted
    );
    let fresh = session(&orchestrator, &t.id).await;
    println!("/clear: session {old} -> {fresh}");
    assert_ne!(old, fresh, "a new OpenCode session");
    assert!(opencode.user_messages(&fresh).await.unwrap().is_empty());
    let forgot = converse(
        addr,
        &t.id,
        "What code word were you told to remember? If you were told none, reply NONE and nothing else.",
    )
    .await;
    println!("after /clear: {forgot:?}");
    assert!(!forgot.to_lowercase().contains("pelican"), "{forgot:?}");
    // A fork from before the clear is refused: the new session never had that turn.
    let items = snapshot(&orchestrator, &t.id).await.items;
    let above = items
        .iter()
        .find(|i| matches!(i.body, TurnItemBody::AssistantMessage { .. }))
        .unwrap()
        .id
        .clone();
    let refused = client
        .command(Command::ThreadFork {
            thread: t.id.clone(),
            item: Some(above),
        })
        .await
        .unwrap_err();
    println!("a fork from before the clear: {}", refused.message);
    assert_eq!(refused.message, ftll_satellite::manage::BEFORE_CLEAR);
}

/// The review of 067b541 found a fork from the first reply after a failed send carried the next
/// turn too, because the cut was found by counting user messages. This builds that history on a
/// real session (a user message whose send never reached OpenCode, then two real turns), forks at
/// the first real reply, and forks the fork again.
#[tokio::test]
#[ignore = "needs opencode 2.x on PATH and network access"]
async fn a_fork_after_a_failed_send_keeps_only_the_turns_shown() {
    use ftll_backend::{Backend, StartSession};
    use ftll_protocol::{ItemStatus, Project, TurnItem};
    use ftll_satellite::store::Batch;

    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let directory = folder.path().canonicalize().unwrap().display().to_string();
    let (sink, events) = tokio::sync::mpsc::unbounded_channel();
    let backend = Arc::new(OpenCode::start(&server_config(), sink).await.unwrap());
    let opencode = backend.client().expect("opencode is running");
    let source_session = backend
        .start_session(StartSession {
            project_config: true,
            directory: directory.clone(),
            config: ftll_backend::SessionConfig {
                model: Some(MODEL.into()),
                ..ftll_backend::SessionConfig::default()
            },
        })
        .await
        .unwrap();

    let mut store = Store::open(&data.path().join("ftlld.sqlite")).unwrap();
    let project: Project = serde_json::from_value(serde_json::json!({
        "id": "p1", "name": "e2e", "path": directory, "created_at": 1
    }))
    .unwrap();
    let thread: Thread = serde_json::from_value(serde_json::json!({
        "id": "t1", "project": "p1", "title": "Fruit", "backend": "opencode", "model": MODEL,
        "status": "failed", "created_at": 1, "updated_at": 1,
        "sidebar": { "can": { "generate_title": true, "fork": true } }
    }))
    .unwrap();
    let failed = TurnItem {
        id: "itm_failedsend0000000000000000000000".into(),
        thread: "t1".into(),
        run: None,
        ordinal: 0,
        status: ItemStatus::Completed,
        body: TurnItemBody::UserMessage {
            text: "This message never reached OpenCode.".into(),
            attachments: Vec::new(),
        },
        parent: None,
        started_at: None,
        ended_at: None,
    };
    store
        .append(Batch {
            events: vec![
                Event::ProjectAdded { project },
                Event::ThreadCreated { thread },
                Event::ItemUpserted { item: failed },
            ],
            session: Some(("t1".into(), "opencode".into(), source_session.clone())),
            ..Batch::default()
        })
        .unwrap();
    let orchestrator = Orchestrator::with_options(store, Some(backend.clone()), Options::default()).unwrap();
    tokio::spawn(orchestrator.clone().follow_backend(events));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let serving = orchestrator.clone();
    tokio::spawn(async move { ftll_satellite::serve(listener, "e2e".into(), serving).await });
    let mut client = Client::connect(addr).await;

    let source: ThreadId = "t1".into();
    converse(addr, &source, "Reply with only the word apple.").await;
    converse(addr, &source, "Reply with only the word banana.").await;
    assert_eq!(opencode.user_messages(&source_session).await.unwrap().len(), 2);
    let items = snapshot(&orchestrator, &source).await.items;
    let apple = items
        .iter()
        .find(|i| matches!(i.body, TurnItemBody::AssistantMessage { .. }))
        .unwrap()
        .id
        .clone();
    let Reply::Thread { thread: fork } = command(
        &mut client,
        Command::ThreadFork {
            thread: source.clone(),
            item: Some(apple),
        },
    )
    .await
    else {
        panic!("expected the fork");
    };
    let fork_session = session(&orchestrator, &fork.id).await;
    let kept = opencode.user_messages(&fork_session).await.unwrap().len();
    println!("fork at the apple reply: OpenCode kept {kept} user message(s); 067b541 kept 2");
    assert_eq!(kept, 1, "the banana turn isn't in the fork");

    let copied = snapshot(&orchestrator, &fork.id).await.items;
    let copied_reply = copied
        .iter()
        .find(|i| matches!(i.body, TurnItemBody::AssistantMessage { .. }))
        .unwrap()
        .id
        .clone();
    let Reply::Thread { thread: nested } = command(
        &mut client,
        Command::ThreadFork {
            thread: fork.id.clone(),
            item: Some(copied_reply),
        },
    )
    .await
    else {
        panic!("expected the nested fork");
    };
    let nested_session = session(&orchestrator, &nested.id).await;
    let nested_kept = opencode.user_messages(&nested_session).await.unwrap().len();
    println!("fork of the fork at the same reply: OpenCode kept {nested_kept} user message(s)");
    assert_eq!(nested_kept, 1);
    assert_eq!(
        snapshot(&orchestrator, &nested.id).await.items.len(),
        copied.len(),
        "the copied reply's whole run comes along"
    );
}
