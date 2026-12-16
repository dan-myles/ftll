//! Thread transfer (H9), in this process: two satellites on the scripted backend hold checkouts of
//! one repository, and a thread with an unpushed commit and an uncommitted edit moves from one to
//! the other through the commander. Its subscriber follows it, it keeps its id and transcript, its
//! work arrives in a new worktree, the old worktree goes, and it runs on the new machine. A message
//! racing the move runs once on whichever machine held the thread, and a move that fails halfway
//! rolls back, leaving the thread where it was and working.

use ftll_commander::Commander;
use ftll_protocol::git::WorkspaceChoice;
use ftll_protocol::machine::Fleet;
use ftll_protocol::placement::{self, Place};
use ftll_protocol::transfer::{self, Carried, Move, Step};
use ftll_protocol::{
    Command, ErrorCode, Event, EventRecord, MachineId, Project, Reply, Request, RequestId, StreamItem,
    Thread, ThreadId, TurnItemBody,
};
use ftll_satellite::git::Config;
use ftll_testkit::{Client, Daemon};
use std::path::{Path, PathBuf};

use crate::routing::{HEARTBEAT, add, commander, linked, local, online, prepared, until};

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

/// A repository pushed to a bare upstream, and a second clone of it: one checkout per machine.
fn checkouts(root: &Path) -> (PathBuf, PathBuf) {
    let upstream = root.join("upstream.git");
    git(
        root,
        &["init", "-q", "--bare", "-b", "main", upstream.to_str().unwrap()],
    );
    let one = root.join("app-one");
    std::fs::create_dir_all(&one).unwrap();
    git(&one, &["init", "-q", "-b", "main"]);
    std::fs::write(one.join("README.md"), "# app\n").unwrap();
    git(&one, &["add", "-A"]);
    git(&one, &["commit", "-q", "-m", "first"]);
    git(&one, &["remote", "add", "origin", upstream.to_str().unwrap()]);
    git(&one, &["push", "-q", "-u", "origin", "main"]);
    git(&one, &["remote", "set-head", "origin", "main"]);
    let two = root.join("app-two");
    git(
        root,
        &["clone", "-q", upstream.to_str().unwrap(), two.to_str().unwrap()],
    );
    (one.canonicalize().unwrap(), two.canonicalize().unwrap())
}

async fn satellite(root: &Path, name: &str, commander: &Commander, addr: std::net::SocketAddr) -> Daemon {
    let data = prepared(root, name);
    let mut daemon = Daemon::start(&data).await;
    daemon.orchestrator.git.configure(Config {
        worktrees: Some(data.join("worktrees")),
        prefix: "ftll/".into(),
        ..Config::default()
    });
    daemon.dial_commander(name, local(commander, addr), HEARTBEAT);
    online(commander, name).await;
    daemon
}

async fn worktree_thread(app: &mut Client, project: &Project, on: &str) -> Thread {
    let command = Command::Placement(placement::Command::ThreadCreate {
        project: project.id.clone(),
        title: Some("Fix the outbox".into()),
        model: None,
        workspace: WorkspaceChoice::NewWorktree { base: None },
        on: Place::Machine { machine: on.into() },
    });
    match app.command(command).await {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("expected a thread, got {other:?}"),
    }
}

fn send(thread: &ThreadId, text: &str) -> Command {
    Command::MessageSend {
        thread: thread.clone(),
        text: text.into(),
        attachments: Vec::new(),
        delivery: Default::default(),
    }
}

fn move_to(thread: &ThreadId, to: &str) -> Command {
    Command::Transfer(transfer::Command::Move {
        thread: thread.clone(),
        to: to.into(),
        interrupt: false,
    })
}

/// `thread`'s latest move as the fleet shows it, once `done` says so. `fleet` follows the fleet.
async fn moved(fleet: &mut Client, thread: &ThreadId, done: impl Fn(&Move) -> bool) -> Move {
    loop {
        let (_, item) = fleet.next_stream_within(std::time::Duration::from_secs(60)).await;
        if let StreamItem::Fleet(shown) = item {
            let shown: Fleet = *shown;
            if let Some(found) = shown.move_of(thread).filter(|m| done(m)) {
                return found.clone();
            }
        }
    }
}

fn over(current: &Move) -> bool {
    current.step.is_over()
}

async fn threads_on(daemon: &Daemon) -> Vec<ThreadId> {
    daemon
        .orchestrator
        .read(|store| store.threads())
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.id)
        .collect()
}

fn texts(items: &[ftll_protocol::TurnItem]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| match &item.body {
            TurnItemBody::UserMessage { text, .. } | TurnItemBody::AssistantMessage { text, .. } => {
                Some(text.clone())
            }
            _ => None,
        })
        .collect()
}

/// Reads `subscription` until `until` accepts an item, returning what came.
async fn read_until(
    client: &mut Client,
    subscription: &RequestId,
    until: impl Fn(&StreamItem) -> bool,
) -> Vec<StreamItem> {
    let mut seen = Vec::new();
    loop {
        let (id, item) = client
            .next_stream_within(std::time::Duration::from_secs(60))
            .await;
        if id != *subscription {
            continue;
        }
        let done = until(&item);
        seen.push(item);
        if done {
            return seen;
        }
    }
}

fn finished(item: &StreamItem) -> bool {
    matches!(
        item,
        StreamItem::Event(EventRecord {
            event: Event::RunFinished { .. },
            ..
        })
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_moves_with_its_work_and_its_subscriber_follows_it() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_test_writer()
        .try_init();
    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander"), None).await;
    let one = satellite(root.path(), "sat-1", &commander, addr).await;
    let two = satellite(root.path(), "sat-2", &commander, addr).await;
    let mut app = linked(&commander, addr).await;
    let mut fleet = linked(&commander, addr).await;
    assert_eq!(
        fleet.request(Request::SubscribeFleet).await,
        Ok(Reply::Subscribed)
    );
    let (on_one, on_two) = checkouts(root.path());
    let project = add(&mut app, &on_one, "sat-1", None).await;
    add(&mut app, &on_two, "sat-2", Some(&project)).await;

    // A thread on satellite 1 talks, then gets an unpushed commit and an uncommitted edit.
    let thread = worktree_thread(&mut app, &project, "sat-1").await;
    let old_tree = PathBuf::from(&thread.workspace.as_ref().unwrap().path);
    let watch = app.id();
    let subscribe = Request::SubscribeThread {
        thread: thread.id.clone(),
        after: None,
        log: None,
    };
    assert_eq!(
        app.request_as(watch.clone(), subscribe).await,
        Ok(Reply::Subscribed)
    );
    read_until(&mut app, &watch, |item| matches!(item, StreamItem::Thread(_))).await;
    app.command(send(&thread.id, "say the word is pelican"))
        .await
        .unwrap();
    read_until(&mut app, &watch, finished).await;
    std::fs::write(old_tree.join("outbox.rs"), "fn deliver() {}\n").unwrap();
    git(&old_tree, &["add", "outbox.rs"]);
    git(&old_tree, &["commit", "-q", "-m", "Add the outbox"]);
    std::fs::write(old_tree.join("README.md"), "# app\n\nNow with an outbox.\n").unwrap();
    std::fs::write(old_tree.join("notes.txt"), "half done\n").unwrap();

    // A move somewhere without a checkout is refused before anything happens.
    let nowhere = Command::Transfer(transfer::Command::Move {
        thread: thread.id.clone(),
        to: "sat-3".into(),
        interrupt: false,
    });
    assert_eq!(
        app.command(nowhere).await.unwrap_err().code,
        ErrorCode::BadRequest
    );

    // Two clicks, two request ids, one move; a message racing it runs once, wherever the thread
    // held it then.
    let first = app.command(move_to(&thread.id, "sat-2"));
    let Ok(Reply::Transfer(transfer::Reply::Moving { transfer: started })) = first.await else {
        panic!("the move started")
    };
    let raced = app.command(send(&thread.id, "say raced")).await;
    let Ok(Reply::Transfer(transfer::Reply::Moving { transfer: again })) =
        app.command(move_to(&thread.id, "sat-2")).await
    else {
        panic!("the same move")
    };
    assert_eq!(again.id, started.id, "a second click joins the move going");
    let done = moved(&mut fleet, &thread.id, |m| m.id == started.id && over(m)).await;
    match &raced {
        // Sent before the freeze: the move found it running and was refused, or it ended first.
        Ok(Reply::MessageSent { .. }) => {}
        Err(error) => assert_eq!(error.code, ErrorCode::Conflict, "{error:?}"),
        other => panic!("{other:?}"),
    }
    let done = if done.step == Step::Failed {
        // The racing message was still running at the freeze: move it again now it's idle.
        assert!(raced.is_ok(), "only a run going refuses the move: {done:?}");
        let Ok(Reply::Transfer(transfer::Reply::Moving { .. })) =
            app.command(move_to(&thread.id, "sat-2")).await
        else {
            panic!("moved again")
        };
        moved(&mut fleet, &thread.id, |m| m.step == Step::Done).await
    } else {
        done
    };
    assert_eq!(done.step, Step::Done, "{done:?}");
    assert_eq!(done.carried, Some(Carried::Session));
    assert_eq!(one.backend.imports.lock().unwrap().len(), 0);
    assert_eq!(two.backend.imports.lock().unwrap().len(), 1, "imported once");

    // The subscriber follows it: a snapshot from satellite 2, same id, same transcript.
    let followed = read_until(&mut app, &watch, |item| {
        matches!(item, StreamItem::Thread(s) if s.thread.machine.as_ref().map(MachineId::as_str) == Some("sat-2"))
    })
    .await;
    assert!(
        !followed.iter().any(|item| matches!(
            item,
            StreamItem::Event(EventRecord {
                event: Event::ThreadDeleted { .. },
                ..
            })
        )),
        "the subscriber never saw the thread deleted"
    );
    let Some(StreamItem::Thread(snapshot)) = followed.last() else {
        panic!("a snapshot")
    };
    assert_eq!(snapshot.thread.id, thread.id);
    assert_eq!(snapshot.log.as_ref(), Some(two.orchestrator.log()));
    let said = texts(&snapshot.items);
    assert!(said.contains(&"say the word is pelican".to_owned()), "{said:?}");
    assert!(said.contains(&"the word is pelican".to_owned()), "{said:?}");
    assert_eq!(threads_on(&one).await, Vec::<ThreadId>::new());
    assert_eq!(threads_on(&two).await, vec![thread.id.clone()]);

    // Its work: the commit and the uncommitted edits in a new worktree; the old worktree gone.
    let new_tree = PathBuf::from(&snapshot.thread.workspace.as_ref().unwrap().path);
    let data_two = prepared(root.path(), "sat-2").canonicalize().unwrap();
    assert!(new_tree.starts_with(&data_two), "{}", new_tree.display());
    assert!(git(&new_tree, &["log", "--format=%s"]).contains("Add the outbox"));
    assert_eq!(
        std::fs::read_to_string(new_tree.join("README.md")).unwrap(),
        "# app\n\nNow with an outbox.\n"
    );
    let status = git(&new_tree, &["status", "--porcelain"]);
    assert!(
        status.contains(" M README.md") && status.contains("?? notes.txt"),
        "{status}"
    );
    assert!(!old_tree.exists(), "the old worktree is gone");

    // It runs on satellite 2 now, in the same subscription; the sidebar has one copy of it there.
    let before = two.backend.sent.lock().unwrap().len();
    app.command(send(&thread.id, "say moved")).await.unwrap();
    read_until(&mut app, &watch, finished).await;
    assert_eq!(two.backend.sent.lock().unwrap().len(), before + 1);
    let Ok(Reply::Subscribed) = app.request(Request::SubscribeShell { after: None }).await else {
        panic!("shell")
    };
    let shell = loop {
        if let (_, StreamItem::Shell(shell)) =
            app.next_stream_within(std::time::Duration::from_secs(60)).await
        {
            break shell;
        }
    };
    let copies: Vec<_> = shell.threads.iter().filter(|t| t.id == thread.id).collect();
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(copies[0].machine.as_ref().map(MachineId::as_str), Some("sat-2"));

    // A move that fails halfway rolls back: satellite 3 has a checkout but no worktree folder, so
    // its import fails; the thread stays on satellite 2 and still works there.
    let three = satellite(root.path(), "sat-3", &commander, addr).await;
    three.orchestrator.git.configure(Config::default());
    let on_three = root.path().join("app-three");
    git(
        root.path(),
        &[
            "clone",
            "-q",
            root.path().join("upstream.git").to_str().unwrap(),
            on_three.to_str().unwrap(),
        ],
    );
    add(
        &mut app,
        &on_three.canonicalize().unwrap(),
        "sat-3",
        Some(&project),
    )
    .await;
    app.command(move_to(&thread.id, "sat-3")).await.unwrap();
    let failed = moved(&mut fleet, &thread.id, |m| m.to.as_str() == "sat-3" && over(m)).await;
    assert_eq!(failed.step, Step::Failed, "{failed:?}");
    assert!(
        failed.error.as_deref().unwrap_or_default().contains("worktree"),
        "{failed:?}"
    );
    until("the rollback", async || {
        (threads_on(&three).await.is_empty() && threads_on(&two).await == [thread.id.clone()]).then_some(())
    })
    .await;
    until("the thaw", async || {
        let id = app.id();
        match app
            .command_with(id, send(&thread.id, "say still here"), Default::default())
            .await
        {
            Ok(Reply::MessageSent { .. }) => Some(()),
            _ => None,
        }
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn grouped_move_requires_every_checkout_and_keeps_turn_history() {
    use ftll_protocol::repo;
    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander"), None).await;
    let one = satellite(root.path(), "sat-1", &commander, addr).await;
    let two = satellite(root.path(), "sat-2", &commander, addr).await;
    tokio::spawn(one.orchestrator.clone().keep_checkpoints());
    tokio::spawn(two.orchestrator.clone().keep_checkpoints());
    let mut app = linked(&commander, addr).await;
    let mut fleet = linked(&commander, addr).await;
    fleet.request(Request::SubscribeFleet).await.unwrap();
    let other = tempfile::tempdir().unwrap();
    let (a1, a2) = checkouts(root.path());
    let (b1, b2) = checkouts(other.path());
    let owner = add(&mut app, &a1, "sat-1", None).await;
    add(&mut app, &a2, "sat-2", Some(&owner)).await;
    let stock = add(&mut app, &b1, "sat-1", None).await;
    use ftll_protocol::settings::{self, Level};
    let level = Level::Project {
        project: owner.id.clone(),
    };
    let set = |level, other: &str| {
        Command::Settings(settings::Command::Set {
            key: settings::REPOSITORIES.into(),
            level,
            expect: None,
            value: Some(
                serde_json::json!([{"project":owner.id,"folder":"app/client"},{"project":other,"folder":"api"}]),
            ),
        })
    };
    for invalid in [
        set(Level::Global, stock.id.as_str()),
        set(level.clone(), "missing"),
        set(
            Level::Project {
                project: stock.id.clone(),
            },
            stock.id.as_str(),
        ),
    ] {
        assert_eq!(
            app.command(invalid).await.unwrap_err().code,
            ErrorCode::BadRequest
        );
    }
    app.command(set(level.clone(), stock.id.as_str())).await.unwrap();
    assert!(
        app.command(Command::Placement(placement::Command::ThreadCreate {
            project: owner.id.clone(),
            title: None,
            model: None,
            workspace: WorkspaceChoice::Local,
            on: Place::Machine {
                machine: "sat-2".into()
            },
        }))
        .await
        .is_err()
    );
    let thread = worktree_thread(&mut app, &owner, "sat-1").await;
    app.command(Command::Settings(settings::Command::Set {
        key: settings::REPOSITORIES.into(),
        level,
        expect: None,
        value: None,
    }))
    .await
    .unwrap();
    let old = Path::new(&thread.workspace.as_ref().unwrap().path);
    let wait = async |n: i64| {
        until("both repository checkpoints", async || {
            let count = one
                .orchestrator
                .read(|s| {
                    s.conn()
                        .query_row("SELECT count(*) FROM git_checkpoints", [], |r| r.get::<_, i64>(0))
                        .unwrap()
                })
                .await;
            (count >= n).then_some(())
        })
        .await;
    };
    wait(1).await;
    let Reply::MessageSent { run, .. } = app.command(send(&thread.id, "hang")).await.unwrap() else {
        panic!("run")
    };
    edit_in_same_tick(&old.join("app/client"));
    std::fs::write(old.join("api/README.md"), "service").unwrap();
    app.command(Command::RunInterrupt {
        thread: thread.id.clone(),
        run: run.clone(),
    })
    .await
    .unwrap();
    wait(2).await;
    let attempt = async |app: &mut Client, fleet: &mut Client| {
        let Reply::Transfer(transfer::Reply::Moving { transfer: started }) =
            app.command(move_to(&thread.id, "sat-2")).await.unwrap()
        else {
            panic!("start move")
        };
        moved(fleet, &thread.id, |m| m.id == started.id && over(m)).await
    };
    let failed = attempt(&mut app, &mut fleet).await;
    assert_eq!(failed.step, Step::Failed, "{failed:?}");
    assert!(threads_on(&two).await.is_empty());
    assert_eq!(
        std::fs::read_to_string(old.join("api/README.md")).unwrap(),
        "service"
    );
    assert_eq!(
        git(&a2, &["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        1
    );
    add(&mut app, &b2, "sat-2", Some(&stock)).await;
    let done = attempt(&mut app, &mut fleet).await;
    assert_eq!(done.step, Step::Done, "{done:?}");
    assert!(!old.exists());
    let id = thread.id.clone();
    let ws = two
        .orchestrator
        .read(move |s| s.thread(&id).unwrap().unwrap().workspace.unwrap())
        .await;
    let root = Path::new(&ws.path);
    assert_eq!(
        std::fs::read_to_string(root.join("app/client/README.md")).unwrap(),
        "client"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("api/README.md")).unwrap(),
        "service"
    );
    let Reply::Repo(repo::Reply::RestorePlan { plan }) = app
        .command(Command::Repo(repo::Command::GitRestorePlan {
            thread: thread.id.clone(),
            run: run.clone(),
        }))
        .await
        .unwrap()
    else {
        panic!("plan")
    };
    assert_eq!(plan.files.len(), 2);
    app.command(Command::Repo(repo::Command::GitRestore {
        paths: None,
        thread: thread.id,
        run,
        expect: plan.now,
    }))
    .await
    .unwrap();
    for member in &ws.repositories {
        assert_eq!(
            std::fs::read_to_string(root.join(&member.folder).join("README.md")).unwrap(),
            "# app\n"
        );
    }
}

/// Model a checkout and a same-size edit in one filesystem tick. Git must rehash
/// README.md at checkpoint, export and release even when the index copy happens later.
fn edit_in_same_tick(client: &Path) {
    let readme = client.join("README.md");
    let tick = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    let stamp = |path: &Path| {
        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(tick)
            .unwrap()
    };
    git(client, &["config", "core.trustctime", "false"]);
    git(client, &["config", "core.checkStat", "minimal"]);
    stamp(&readme);
    git(client, &["update-index", "--refresh"]);
    let index = git(
        client,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
    );
    stamp(Path::new(index.trim_end()));
    std::fs::write(&readme, "client").unwrap();
    stamp(&readme);
}
