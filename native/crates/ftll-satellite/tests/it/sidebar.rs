//! Thread management and search through the protocol, on a scripted backend.

use std::time::Duration;

use ftll_protocol::{Command, Project, Reply, Request, StreamItem, Thread, ThreadId};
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

/// A scratch folder belongs to its project, not to a thread: deleting the project's only thread
/// leaves the folder. Construct deletes the thread `scratch.create` made before its own thread
/// moves in, so a folder that went with its last thread took Construct's working folder away.
#[tokio::test]
async fn deleting_a_scratch_thread_keeps_its_folder() {
    let data = tempfile::tempdir().unwrap();
    let options = ftll_satellite::manage::Options {
        scratch_dir: Some(data.path().join("scratch")),
        ..Default::default()
    };
    let daemon = Daemon::start_with(data.path(), options).await;
    let mut client = Client::connect(daemon.addr).await;
    let thread = match client.command(Command::ScratchCreate { model: None }).await {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("expected a thread, got {other:?}"),
    };
    let project = match client.command(Command::ProjectList).await {
        Ok(Reply::Projects { projects }) => projects.into_iter().find(|p| p.id == thread.project).unwrap(),
        other => panic!("expected projects, got {other:?}"),
    };
    assert!(project.sidebar.scratch);
    let folder = std::path::PathBuf::from(&project.path);
    assert!(folder.is_dir());
    let deleted = client
        .command(Command::ThreadDelete {
            thread: thread.id.clone(),
        })
        .await;
    assert!(matches!(deleted, Ok(Reply::Accepted)), "{deleted:?}");
    assert!(
        folder.is_dir(),
        "the empty scratch folder outlives its last thread"
    );
    // The next thread in the project (Construct's own) still works in it.
    let next = create_thread(&mut client, &project).await;
    assert_eq!(next.project, project.id);
    assert!(folder.is_dir());
    daemon.stop();
}
