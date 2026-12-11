//! Thread transfer (H9) across a commander crash: `ftll commander` with two scripted satellites as
//! child processes moves a thread, and is killed (SIGKILL) once the export is done and before the
//! import. Started again, it finishes the move by itself, once: the thread is on the destination
//! with its transcript and its uncommitted edit, nowhere else, and in the sidebar once.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ftll_protocol::git::WorkspaceChoice;
use ftll_protocol::placement::{self, Place};
use ftll_protocol::transfer::{self, Move, Step};
use ftll_protocol::{
    Command, ErrorCode, Event, EventRecord, MachineId, Project, Reply, Request, RequestId, StreamItem,
    Thread, ThreadId, TurnItemBody,
};
use ftll_testkit::fleet::Launcher;
use ftll_testkit::{Client, Fleet};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const WAIT: Duration = Duration::from_secs(60);

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Two clones of one upstream, one per machine.
fn checkouts(root: &Path) -> (PathBuf, PathBuf) {
    let upstream = root.join("upstream.git");
    git(
        root,
        &["init", "-q", "--bare", "-b", "main", upstream.to_str().unwrap()],
    );
    let seed = root.join("seed");
    std::fs::create_dir_all(&seed).unwrap();
    git(&seed, &["init", "-q", "-b", "main"]);
    std::fs::write(seed.join("README.md"), "# app\n").unwrap();
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-q", "-m", "first"]);
    git(&seed, &["push", "-q", upstream.to_str().unwrap(), "main"]);
    let clone = |name: &str| {
        let dir = root.join(name);
        git(
            root,
            &["clone", "-q", upstream.to_str().unwrap(), dir.to_str().unwrap()],
        );
        dir.canonicalize().unwrap()
    };
    (clone("app-0"), clone("app-1"))
}

async fn add(client: &mut Client, path: &Path, machine: &str, project: Option<&Project>) -> Project {
    let command = Command::Placement(placement::Command::ProjectAdd {
        path: path.to_str().unwrap().into(),
        machine: Some(machine.into()),
        project: project.map(|p| p.id.clone()),
    });
    match client.command(command).await {
        Ok(Reply::Project { project }) => project,
        other => panic!("a project: {other:?}"),
    }
}

async fn read_until(client: &mut Client, subscription: &RequestId, until: impl Fn(&StreamItem) -> bool) {
    loop {
        let (id, item) = client.next_stream_within(WAIT).await;
        if id == *subscription && until(&item) {
            return;
        }
    }
}

/// `thread`'s move, as the commander's fleet shows it, once `done` holds.
async fn moved(client: &mut Client, thread: &ThreadId, done: impl Fn(&Move) -> bool) -> Move {
    assert_eq!(
        client.request(Request::SubscribeFleet).await,
        Ok(Reply::Subscribed)
    );
    loop {
        if let (_, StreamItem::Fleet(fleet)) = client.next_stream_within(WAIT).await
            && let Some(found) = fleet.move_of(thread).filter(|m| done(m))
        {
            return found.clone();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_cut_short_by_a_commander_crash_finishes_once_after_it_restarts() {
    let root = tempfile::tempdir().unwrap();
    let mut fleet = Fleet::with_commander(FTLL, root.path())
        .unwrap()
        .launch_with(Launcher::this_test_binary("scripted_satellite"));
    fleet.add_satellite().unwrap();
    fleet.add_satellite().unwrap();
    let mut client = fleet.commander().client().await;
    let (on_0, on_1) = checkouts(root.path());
    // Both machines are in before either takes a project.
    let mut watcher = fleet.commander().client().await;
    assert_eq!(
        watcher.request(Request::SubscribeFleet).await,
        Ok(Reply::Subscribed)
    );
    loop {
        if let (_, StreamItem::Fleet(shown)) = watcher.next_stream_within(WAIT).await
            && ["sat-0", "sat-1"].iter().all(|name| {
                shown
                    .machine(&MachineId((*name).into()))
                    .is_some_and(|m| m.machine.status == ftll_protocol::machine::MachineStatus::Online)
            })
        {
            break;
        }
    }
    drop(watcher);
    let project = add(&mut client, &on_0, "sat-0", None).await;
    add(&mut client, &on_1, "sat-1", Some(&project)).await;

    // A thread on sat-0 says something, and leaves an edit uncommitted in its worktree.
    let create = Command::Placement(placement::Command::ThreadCreate {
        project: project.id.clone(),
        title: Some("Carry the edit".into()),
        model: None,
        workspace: WorkspaceChoice::NewWorktree { base: None },
        on: Place::Machine {
            machine: "sat-0".into(),
        },
    });
    let Ok(Reply::Thread { thread }) = client.command(create).await else {
        panic!("a thread")
    };
    let thread: Thread = thread;
    let watch = client.id();
    let subscribe = Request::SubscribeThread {
        thread: thread.id.clone(),
        after: None,
        log: None,
    };
    assert_eq!(
        client.request_as(watch.clone(), subscribe).await,
        Ok(Reply::Subscribed)
    );
    client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "say the word is pelican".into(),
            attachments: Vec::new(),
            delivery: Default::default(),
        })
        .await
        .unwrap();
    read_until(&mut client, &watch, |item| {
        matches!(
            item,
            StreamItem::Event(EventRecord {
                event: Event::RunFinished { .. },
                ..
            })
        )
    })
    .await;
    let old_tree = PathBuf::from(&thread.workspace.as_ref().unwrap().path);
    std::fs::write(old_tree.join("README.md"), "# app\n\nhalf done\n").unwrap();

    // The commander stops once the export is done, and is killed there.
    let halt = fleet.commander().data_dir.join(ftll_commander::transfer::HALT);
    std::fs::write(&halt, "exporting").unwrap();
    let command = Command::Transfer(transfer::Command::Move {
        thread: thread.id.clone(),
        to: "sat-1".into(),
        interrupt: false,
    });
    let Ok(Reply::Transfer(transfer::Reply::Moving { transfer: started })) = client.command(command).await
    else {
        panic!("the move started")
    };
    let mut watcher = fleet.commander().client().await;
    let cut = moved(&mut watcher, &thread.id, |m| m.step == Step::Carrying).await;
    assert_eq!(cut.id, started.id);
    drop((client, watcher));
    fleet.kill_commander().unwrap();
    std::fs::remove_file(&halt).unwrap();
    fleet.restart_commander().unwrap();

    // It finishes by itself, once.
    let mut client = fleet.commander().client().await;
    let done = moved(&mut client, &thread.id, |m| m.step.is_over()).await;
    assert_eq!(
        (done.id.as_str(), done.step),
        (started.id.as_str(), Step::Done),
        "{done:?}"
    );
    let mut on_one = fleet.satellite(1).client().await;
    let Ok(Reply::Subscribed) = on_one
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
    else {
        panic!("the thread is on sat-1")
    };
    let snapshot = loop {
        if let (_, StreamItem::Thread(snapshot)) = on_one.next_stream_within(WAIT).await {
            break snapshot;
        }
    };
    let said: Vec<&str> = snapshot
        .items
        .iter()
        .filter_map(|item| match &item.body {
            TurnItemBody::UserMessage { text, .. } | TurnItemBody::AssistantMessage { text, .. } => {
                Some(text.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        said,
        ["say the word is pelican", "the word is pelican"],
        "once each"
    );
    let new_tree = PathBuf::from(&snapshot.thread.workspace.as_ref().unwrap().path);
    assert_eq!(
        std::fs::read_to_string(new_tree.join("README.md")).unwrap(),
        "# app\n\nhalf done\n"
    );
    let mut on_zero = fleet.satellite(0).client().await;
    let gone = on_zero
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await;
    assert_eq!(gone.unwrap_err().code, ErrorCode::NotFound, "sat-0 let go of it");
    assert!(!old_tree.exists(), "sat-0's worktree is gone");
    let Ok(Reply::Subscribed) = client.request(Request::SubscribeShell { after: None }).await else {
        panic!("shell")
    };
    let shell = loop {
        if let (_, StreamItem::Shell(shell)) = client.next_stream_within(WAIT).await {
            break shell;
        }
    };
    let copies: Vec<_> = shell.threads.iter().filter(|t| t.id == thread.id).collect();
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].machine.as_ref().map(MachineId::as_str), Some("sat-1"));
    drop((client, on_one, on_zero));
    fleet.stop().unwrap();
}
