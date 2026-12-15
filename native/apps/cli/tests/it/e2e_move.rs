//! A thread moves for real (`docs/COMMANDER.md` §7.2, H9 evidence): `ftll commander` and two
//! `ftll satellite --commander`, each with its own `opencode serve` and data folder, hold clones of
//! one repository. A thread on sat-1 is told a code word, gets an unpushed commit and an
//! uncommitted edit, and moves to sat-2: its OpenCode session is exported there and imported here
//! (or, failing that, a fresh one gets a brief). A follow-up on sat-2 asks for the code word,
//! which only the earlier conversation has.
//!
//! The model: `FTLL_E2E_MODEL` when set; else the user's gateway through BYOK when
//! `~/.ftll-coord/secrets/e2e-gateway.env` is there (its key on stdin, never printed or stored);
//! else `opencode/big-pickle`. Ignored by default: `scripts/e2e/move.sh`, or
//! `cargo test -p ftll-cli --test it e2e_move:: -- --ignored --nocapture`.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::time::{Duration, Instant};

use ftll_protocol::git::WorkspaceChoice;
use ftll_protocol::machine::MachineStatus;
use ftll_protocol::placement::{self, Place};
use ftll_protocol::transfer::{self, Move, Step};
use ftll_protocol::{
    Command, Event, EventRecord, Reply, Request, RequestId, RunOutcome, StreamItem, ThreadId, TurnItemBody,
};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};

use super::e2e_board::{add_gateway, gateway};
use super::e2e_delegate::{MODEL, Stopping, command, local_auth};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const TURN: Duration = Duration::from_secs(240);

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Process::new("git")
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

fn satellite(root: &Path, name: &str, commander: std::net::SocketAddr) -> Stopping {
    let mut process = Process::new(FTLL);
    process
        .args(["satellite", "--port", "0", "--name", name, "--commander"])
        .arg(commander.to_string())
        .arg("--data-dir")
        .arg(root.join(name))
        .env(
            "RUST_LOG",
            "warn,ftll_satellite::transfer=info,ftll_opencode::session_transfer=info",
        )
        .env(KEYCHAIN.0, KEYCHAIN.1);
    let (child, _) = spawn(process, LISTENING, name).expect("the satellite starts");
    Stopping(child)
}

/// Sends `text` to `thread` and waits for the turn's end on subscription `watch`: its outcome and
/// the last reply.
async fn turn(client: &mut Client, watch: &RequestId, thread: &ThreadId, text: &str) -> (RunOutcome, String) {
    let reply = command(
        client,
        Command::MessageSend {
            thread: thread.clone(),
            text: text.into(),
            attachments: Vec::new(),
            delivery: Default::default(),
        },
    )
    .await;
    assert!(matches!(reply, Reply::MessageSent { .. }), "{reply:?}");
    let mut said = String::new();
    loop {
        let (id, item) = client.next_stream_within(TURN).await;
        if id != *watch {
            continue;
        }
        match item {
            StreamItem::Event(EventRecord {
                event:
                    Event::ItemUpserted {
                        item:
                            ftll_protocol::TurnItem {
                                body: TurnItemBody::AssistantMessage { text, .. },
                                ..
                            },
                    },
                ..
            }) => said = text,
            StreamItem::Event(EventRecord {
                event: Event::RunFinished { outcome, .. },
                ..
            }) => return (outcome, said),
            _ => {}
        }
    }
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn a_moved_thread_remembers_its_conversation_on_the_other_machine() {
    let explicit = std::env::var("FTLL_E2E_MODEL").ok();
    let gateway = if explicit.is_none() { gateway() } else { None };
    let root = tempfile::tempdir().unwrap();
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.path().join("commander"))
        .env("RUST_LOG", "warn,ftll_commander::transfer=info")
        .env(KEYCHAIN.0, KEYCHAIN.1);
    let (commander, addr) = spawn(commander, COMMANDER_LISTENING, "ftll commander").unwrap();
    let _commander = Stopping(commander);
    let _one = satellite(root.path(), "sat-1", addr);
    let _two = satellite(root.path(), "sat-2", addr);
    let auth = local_auth(&root.path().join("commander"));
    let mut client = Client::connect_as(addr, Some(auth.clone())).await;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let Ok(Reply::Machines { machines }) = client
            .command(Command::Machine(ftll_protocol::machine::Command::List))
            .await
        else {
            panic!("machines")
        };
        if machines
            .iter()
            .filter(|m| m.status == MachineStatus::Online)
            .count()
            == 2
        {
            break;
        }
        assert!(Instant::now() < deadline, "both satellites register");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let model = match (&explicit, &gateway) {
        (Some(model), _) => model.clone(),
        (None, Some(gateway)) => {
            add_gateway(addr, &root.path().join("commander"), &mut client, gateway).await
        }
        (None, None) => MODEL.to_owned(),
    };

    // One repository, a clone on each machine.
    let upstream = root.path().join("upstream.git");
    git(
        root.path(),
        &["init", "-q", "--bare", "-b", "main", upstream.to_str().unwrap()],
    );
    let seed = root.path().join("seed");
    std::fs::create_dir_all(&seed).unwrap();
    git(&seed, &["init", "-q", "-b", "main"]);
    std::fs::write(seed.join("README.md"), "# app\n").unwrap();
    git(&seed, &["add", "-A"]);
    git(&seed, &["commit", "-q", "-m", "first"]);
    git(&seed, &["push", "-q", upstream.to_str().unwrap(), "main"]);
    let clone = |name: &str| -> PathBuf {
        let dir = root.path().join(name);
        git(
            root.path(),
            &["clone", "-q", upstream.to_str().unwrap(), dir.to_str().unwrap()],
        );
        dir.canonicalize().unwrap()
    };
    let (on_one, on_two) = (clone("app-1"), clone("app-2"));
    let Reply::Project { project } = command(
        &mut client,
        Command::Placement(placement::Command::ProjectAdd {
            path: on_one.to_str().unwrap().into(),
            machine: Some("sat-1".into()),
            project: None,
        }),
    )
    .await
    else {
        panic!("a project")
    };
    command(
        &mut client,
        Command::Placement(placement::Command::ProjectAdd {
            path: on_two.to_str().unwrap().into(),
            machine: Some("sat-2".into()),
            project: Some(project.id.clone()),
        }),
    )
    .await;
    let Reply::Thread { thread } = command(
        &mut client,
        Command::Placement(placement::Command::ThreadCreate {
            project: project.id.clone(),
            title: Some("Remember the code word".into()),
            model: Some(model.clone()),
            workspace: WorkspaceChoice::NewWorktree { base: None },
            on: Place::Machine {
                machine: "sat-1".into(),
            },
        }),
    )
    .await
    else {
        panic!("a thread")
    };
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

    let (outcome, said) = turn(
        &mut client,
        &watch,
        &thread.id,
        "Remember this for later: the code word is HARBOR-7731. Don't use any tools; just reply with OK.",
    )
    .await;
    println!("sat-1 ({model}): {outcome:?}: {said:?}");
    assert_eq!(outcome, RunOutcome::Completed, "{said}");

    // An unpushed commit and an uncommitted edit in its worktree.
    let old_tree = PathBuf::from(&thread.workspace.as_ref().unwrap().path);
    std::fs::write(old_tree.join("outbox.rs"), "fn deliver() {}\n").unwrap();
    git(&old_tree, &["add", "outbox.rs"]);
    git(&old_tree, &["commit", "-q", "-m", "Add the outbox"]);
    std::fs::write(old_tree.join("README.md"), "# app\n\nhalf done\n").unwrap();

    let started = Instant::now();
    let Reply::Transfer(transfer::Reply::Moving { transfer: moving }) = command(
        &mut client,
        Command::Transfer(transfer::Command::Move {
            thread: thread.id.clone(),
            to: "sat-2".into(),
            interrupt: false,
        }),
    )
    .await
    else {
        panic!("the move")
    };
    // The fleet on a client of its own, so the thread's items wait for the reads below.
    let mut watcher = Client::connect_as(addr, Some(auth)).await;
    assert_eq!(
        watcher.request(Request::SubscribeFleet).await,
        Ok(Reply::Subscribed)
    );
    let done: Move = loop {
        if let (_, StreamItem::Fleet(fleet)) = watcher.next_stream_within(TURN).await
            && let Some(found) = fleet
                .move_of(&thread.id)
                .filter(|m| m.id == moving.id && m.step.is_over())
        {
            break found.clone();
        }
    };
    println!(
        "move {}: {:?} in {} ms, session {:?}, note {:?}, error {:?}",
        done.id,
        done.step,
        started.elapsed().as_millis(),
        done.carried,
        done.note,
        done.error
    );
    assert_eq!(done.step, Step::Done);
    drop(watcher);

    // The subscriber follows it to sat-2, with its work in a new worktree.
    let snapshot = loop {
        let (id, item) = client.next_stream_within(TURN).await;
        if id == watch
            && let StreamItem::Thread(snapshot) = item
            && snapshot
                .thread
                .machine
                .as_ref()
                .is_some_and(|m| m.as_str() == "sat-2")
        {
            break snapshot;
        }
    };
    // OpenCode kept the messages' ids: the thread's rewind points still name them.
    println!("session from {:?}", snapshot.session_from);
    if done.carried == Some(transfer::Carried::Session) {
        assert_eq!(
            snapshot.session_from, None,
            "the imported session kept its message ids"
        );
    }
    let new_tree = PathBuf::from(&snapshot.thread.workspace.as_ref().unwrap().path);
    println!(
        "sat-2 worktree {}: {}",
        new_tree.display(),
        git(&new_tree, &["status", "--short", "--branch"]).trim()
    );
    assert!(git(&new_tree, &["log", "--format=%s"]).contains("Add the outbox"));
    assert_eq!(
        std::fs::read_to_string(new_tree.join("README.md")).unwrap(),
        "# app\n\nhalf done\n"
    );
    assert!(!old_tree.exists(), "sat-1's worktree is gone");

    let (outcome, said) = turn(
        &mut client,
        &watch,
        &thread.id,
        "What was the code word I told you earlier? Reply with just the code word.",
    )
    .await;
    println!("sat-2 ({model}): {outcome:?}: {said:?}");
    assert_eq!(outcome, RunOutcome::Completed);
    assert!(
        said.contains("HARBOR-7731"),
        "the agent on sat-2 remembered: {said:?}"
    );
    println!("move: ok");
}
