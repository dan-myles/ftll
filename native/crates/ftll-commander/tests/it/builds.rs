//! Builds (F2), in this process: a commander and three satellites on the scripted backend. `sat-1`
//! holds a thread's dirty checkout; `sat-2` and `sat-3` are build hosts with different labels.
//! The thread's agent calls `ftll_build` through sat-1's real uplink, as OpenCode's would:
//!
//! - its first build asks the user, who allows it for the thread;
//! - the build runs on the host its labels pick, with the checkout's uncommitted and untracked
//!   files, its log readable while and after it runs, and its artifact copied back into the
//!   checkout; the next build finds the first's ignored outputs in its slot;
//! - two builds for a one-slot host queue, and cancelling the running one lets the next run;
//! - a cancel whose stop never reached the host still stops the build there.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ftll_commander::Commander;
use ftll_protocol::fleet;
use ftll_protocol::placement::{self, Place};
use ftll_protocol::settings::{self, Level};
use ftll_protocol::tool::{self, ToolCall};
use ftll_protocol::{Command, Reply, Request, RequestId, Thread};
use ftll_testkit::{Client, Daemon};
use serde_json::{Value, json};

use crate::routing::{HEARTBEAT, commander, local, online, prepared};

const WAIT: Duration = Duration::from_secs(120);
/// A label no machine has, for a build that must stay queued. Not `gpu`: a satellite on a
/// machine with a GPU detects that one (Baku, B1), so it would be placed after all.
const NO_HOST: &str = "no-host-has-this";

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

async fn set(app: &mut Client, key: &str, machine: &str, value: Value) {
    let set = app
        .request(Request::Command(Command::Settings(settings::Command::Set {
            key: key.into(),
            level: Level::Machine {
                machine: machine.into(),
            },
            value: Some(value),
            expect: None,
        })))
        .await;
    assert!(set.is_ok(), "{set:?}");
}

/// Calls `ftll_build` as `thread`'s agent on `sat`, under request `request`.
async fn build(sat: &Daemon, thread: &Thread, request: &str, arguments: Value) -> (Value, bool) {
    let call = ToolCall {
        request: RequestId(request.into()),
        caller: thread.id.clone(),
        run: None,
        tool: "build".into(),
        arguments,
        upload: None,
        checkout: None,
    };
    let result = ftll_satellite::mcp::forward(&sat.uplink, call, WAIT, WAIT).await;
    let value = serde_json::from_str(&result.text).unwrap_or(Value::String(result.text.clone()));
    (value, result.error)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_builds_its_dirty_tree_on_a_host_and_gets_logs_artifacts_and_a_queue() {
    let root = tempfile::tempdir().unwrap();
    let (commander, addr, _serve) = commander(&root.path().join("commander"), None).await;
    let mut sats = Vec::new();
    for name in ["sat-1", "sat-2", "sat-3"] {
        let mut daemon = Daemon::start(&prepared(root.path(), name)).await;
        daemon.dial_commander(name, local(&commander, addr), HEARTBEAT);
        online(&commander, name).await;
        sats.push(daemon);
    }
    let mut app = Client::connect_as(addr, Some(commander.trust().local_credential())).await;
    set(&mut app, fleet::BUILD, "sat-2", json!(true)).await;
    set(&mut app, fleet::LABELS, "sat-2", json!("fast")).await;
    set(&mut app, fleet::BUILD, "sat-3", json!(true)).await;
    set(&mut app, fleet::LABELS, "sat-3", json!("slow")).await;

    // The checkout on sat-1: committed, plus an unstaged edit, an untracked file and an ignored one.
    let repo = prepared(root.path(), "app").canonicalize().unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join(".gitignore"), "target/\n").unwrap();
    std::fs::write(repo.join("a.txt"), "committed\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "one"]);
    std::fs::write(repo.join("a.txt"), "edited\n").unwrap();
    std::fs::write(repo.join("new.txt"), "untracked\n").unwrap();
    let project = match app
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: repo.to_str().unwrap().into(),
            machine: Some("sat-1".into()),
            project: None,
        }))
        .await
    {
        Ok(Reply::Project { project }) => project,
        other => panic!("{other:?}"),
    };
    let thread = match app
        .command(Command::Placement(placement::Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: None,
            workspace: Default::default(),
            on: Place::Machine {
                machine: "sat-1".into(),
            },
        }))
        .await
    {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("{other:?}"),
    };
    let one = &sats[0];

    let (hosts, error) = build(one, &thread, "c-hosts", json!({"action": "hosts"})).await;
    assert!(!error, "{hosts}");
    let names: Vec<&str> = hosts["hosts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["host"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["sat-2", "sat-3"], "{hosts}");

    // The first build asks the user; they allow builds for this thread.
    let command = "cat a.txt new.txt; if test -f target/mark; then echo CACHE-HIT; else echo CACHE-MISS; fi; \
                   mkdir -p target && echo made > target/mark && echo artifact > out.bin";
    let first = {
        let thread = thread.clone();
        let one_uplink = one.uplink.clone();
        tokio::spawn(async move {
            let call = ToolCall {
                request: RequestId("c-run-1".into()),
                caller: thread.id.clone(),
                run: None,
                tool: "build".into(),
                arguments: json!({"action": "run", "command": command, "labels": ["fast"], "artifacts": ["out.bin"], "wait": 100}),
                upload: None,
                checkout: None,
            };
            ftll_satellite::mcp::forward(&one_uplink, call, WAIT, WAIT).await
        })
    };
    let mut asked = commander.queue_signal().subscribe();
    let question = tokio::time::timeout(WAIT, async {
        loop {
            asked.borrow_and_update();
            match app.command(Command::Tool(tool::Command::Questions)).await {
                Ok(Reply::Questions { questions }) if !questions.is_empty() => break questions[0].clone(),
                Ok(Reply::Questions { .. }) => {
                    let _ = asked.changed().await;
                }
                other => panic!("{other:?}"),
            }
        }
    })
    .await
    .expect("the build's approval was asked");
    assert!(
        question.text.contains("Run a build on a host with fast"),
        "{}",
        question.text
    );
    let answered = app
        .command(Command::Tool(tool::Command::Answer {
            question: question.id.clone(),
            answer: "Always for this thread".into(),
        }))
        .await;
    assert!(answered.is_ok(), "{answered:?}");
    let first = first.await.unwrap();
    assert!(!first.error, "{}", first.text);
    let first: Value = serde_json::from_str(&first.text).unwrap();
    assert_eq!(first["state"], "succeeded", "{first:#}");
    assert_eq!(first["host"], "sat-2");
    assert_eq!(first["dirty"], true);
    let tail = first["log_tail"].as_str().unwrap();
    assert!(
        tail.contains("edited") && tail.contains("untracked") && tail.contains("CACHE-MISS"),
        "{tail}"
    );
    let id = first["build"].as_str().unwrap().to_owned();

    // Its log from the start, and its artifact back in the checkout.
    let (log, error) = build(
        one,
        &thread,
        "c-logs",
        json!({"action": "logs", "build": id, "after": 0}),
    )
    .await;
    assert!(
        !error && log["text"].as_str().unwrap().contains("[ftll] $ cat a.txt"),
        "{log}"
    );
    assert_eq!(log["more"], false);
    let (fetched, error) = build(
        one,
        &thread,
        "c-art",
        json!({"action": "artifacts", "build": id, "into": "fetched"}),
    )
    .await;
    assert!(!error, "{fetched}");
    assert_eq!(
        std::fs::read_to_string(repo.join("fetched/out.bin")).unwrap(),
        "artifact\n"
    );

    // The second build asks no one and finds the first's ignored outputs.
    let (second, error) = build(
        one,
        &thread,
        "c-run-2",
        json!({"action": "run", "command": command, "labels": ["fast"], "wait": 100}),
    )
    .await;
    assert!(!error, "{second}");
    assert!(
        second["log_tail"].as_str().unwrap().contains("CACHE-HIT"),
        "{second:#}"
    );

    // sat-3 has one slot: the second slow build queues behind the first until it is cancelled.
    let (long, _) = build(
        one,
        &thread,
        "c-long",
        json!({"action": "run", "command": "echo started; sleep 600", "labels": ["slow"]}),
    )
    .await;
    let long = long["build"].as_str().unwrap().to_owned();
    let (next, _) = build(
        one,
        &thread,
        "c-next",
        json!({"action": "run", "command": "echo next", "labels": ["slow"]}),
    )
    .await;
    let next = next["build"].as_str().unwrap().to_owned();
    let running = wait_state(&commander, &long, "running").await;
    assert_eq!(running.host.as_ref().map(|h| h.as_str()), Some("sat-3"));
    // The long build holds the slot: the next one is still queued now that the long one runs.
    assert_eq!(state(&commander, &next).await.state, fleet::BuildState::Queued);
    // A resend of a run joins the first build.
    let (again, _) = build(
        one,
        &thread,
        "c-next",
        json!({"action": "run", "command": "echo next", "labels": ["slow"]}),
    )
    .await;
    assert_eq!(again["build"], next.as_str());
    let (cancelled, error) = build(
        one,
        &thread,
        "c-cancel",
        json!({"action": "cancel", "build": long}),
    )
    .await;
    assert!(!error, "{cancelled}");
    let (done, _) = build(
        one,
        &thread,
        "c-wait",
        json!({"action": "status", "build": next, "wait": 100}),
    )
    .await;
    assert_eq!(done["state"], "succeeded", "{done:#}");
    assert_eq!(state(&commander, &long).await.state, fleet::BuildState::Cancelled);
    let (list, _) = build(one, &thread, "c-list", json!({"action": "list"})).await;
    assert_eq!(list["builds"].as_array().unwrap().len(), 4, "{list}");
    assert_eq!(list["open"], 0);

    // A cancel whose stop never reached the host (an overloaded or relinking one): the build's
    // driver sees it cancelling and stops it on the host itself, rather than letting it run on.
    let (lost, _) = build(
        one,
        &thread,
        "c-lost-1",
        json!({"action": "run", "command": "sleep 600", "labels": ["slow"]}),
    )
    .await;
    let lost = lost["build"].as_str().unwrap().to_owned();
    wait_state(&commander, &lost, "running").await;
    ftll_commander::build::cancel_without_stop(&commander, &lost)
        .await
        .unwrap();
    wait_state(&commander, &lost, "cancelled").await;

    // Archiving the thread cancels its builds, running and queued; deleting another thread
    // cancels its queued one.
    let (running, _) = build(
        one,
        &thread,
        "c-arch-1",
        json!({"action": "run", "command": "sleep 600", "labels": ["slow"]}),
    )
    .await;
    let running = running["build"].as_str().unwrap().to_owned();
    let (waiting, _) = build(
        one,
        &thread,
        "c-arch-2",
        json!({"action": "run", "command": "true", "labels": [NO_HOST]}),
    )
    .await;
    let waiting = waiting["build"].as_str().unwrap().to_owned();
    wait_state(&commander, &running, "running").await;
    let archived = app
        .command(Command::ThreadShelve {
            thread: thread.id.clone(),
            shelf: ftll_protocol::sidebar::Shelf::Archived,
        })
        .await;
    assert!(archived.is_ok(), "{archived:?}");
    wait_state(&commander, &running, "cancelled").await;
    wait_state(&commander, &waiting, "cancelled").await;

    let other = match app
        .command(Command::Placement(placement::Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: None,
            workspace: Default::default(),
            on: Place::Machine {
                machine: "sat-1".into(),
            },
        }))
        .await
    {
        Ok(Reply::Thread { thread }) => thread,
        other => panic!("{other:?}"),
    };
    let full = app
        .command(Command::ThreadRuntimeModeSet {
            thread: other.id.clone(),
            mode: ftll_protocol::RuntimeMode::FullAccess,
        })
        .await;
    assert!(full.is_ok(), "{full:?}");
    let (orphan, error) = build(
        one,
        &other,
        "c-del-1",
        json!({"action": "run", "command": "true", "labels": [NO_HOST]}),
    )
    .await;
    assert!(!error, "{orphan}");
    let orphan = orphan["build"].as_str().unwrap().to_owned();
    let deleted = app
        .command(Command::ThreadDelete {
            thread: other.id.clone(),
        })
        .await;
    assert!(deleted.is_ok(), "{deleted:?}");
    wait_state(&commander, &orphan, "cancelled").await;
}

async fn state(commander: &Arc<Commander>, id: &str) -> fleet::Build {
    let id = id.to_owned();
    commander
        .read(move |core| ftll_commander::build::shown(core, 100))
        .await
        .unwrap()
        .into_iter()
        .find(|b| b.id == id)
        .unwrap()
}

/// Waits on the builds' signal until build `id` is in `wanted`.
async fn wait_state(commander: &Arc<Commander>, id: &str, wanted: &str) -> fleet::Build {
    let mut changes = commander.builds().changes();
    tokio::time::timeout(WAIT, async {
        loop {
            changes.borrow_and_update();
            let build = state(commander, id).await;
            if serde_json::to_value(build.state).unwrap() == wanted {
                return build;
            }
            let _ = changes.changed().await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{id} never reached {wanted}"))
}
