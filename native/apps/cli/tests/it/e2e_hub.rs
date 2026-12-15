//! A project's swarm for real (`docs/COMMANDER.md` §7.2, H1 evidence): `ftll commander` and one
//! `ftll satellite --commander` with its own `opencode serve`. Turning the project's hub on makes
//! the orchestrator (PM) thread on the satellite; told "Reply with exactly: ack", it answers `ack`.
//! Then the PM's OpenCode session is read back from `opencode serve` itself: it carries the hub's
//! instruction entry (`ftll-project`), with the goal and the planner line, under the cap.
//!
//! The satellite starts OpenCode through a wrapper that writes down the port and password FTLL
//! gives it, so the test can ask OpenCode directly. Runs on `FTLL_E2E_MODEL`, else the user's
//! gateway through BYOK (`e2e_board::model_for`), else `opencode/big-pickle`; when OpenCode's free
//! tier is spent it says "skipped: free tier limit" instead of failing. Ignored by default: `scripts/e2e/hub.sh`, or
//! `cargo test -p ftll-cli --test it e2e_hub:: -- --ignored --nocapture`.

#![cfg(unix)]

use std::path::Path;
use std::process::Command as Process;
use std::time::{Duration, Instant};

use ftll_protocol::hub::project::{CONTEXT_CAP, PLANNER_LINE};
use ftll_protocol::hub::{self, Settings};
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement;
use ftll_protocol::{Command, Reply, Request, RequestId, RunOutcome, StreamItem, ThreadId};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};
use serde_json::Value;

use super::e2e_delegate::{Finished, Stopping, command, finished, free_tier_spent, local_auth};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const GOAL: &str = "Answer the user's questions in as few words as they ask for.";

/// A wrapper around `opencode` that appends its password and arguments to `record` first.
fn wrapper(dir: &Path, record: &Path) -> std::path::PathBuf {
    let path = dir.join("opencode-recorded");
    let script = format!(
        "#!/bin/sh\necho \"$OPENCODE_PASSWORD $*\" >> '{}'\nexec opencode \"$@\"\n",
        record.display()
    );
    std::fs::write(&path, script).unwrap();
    let _ = Process::new("chmod").arg("+x").arg(&path).status();
    path
}

/// The port and password of the `opencode serve` the wrapper started.
fn served(record: &Path) -> (u16, String) {
    let text = std::fs::read_to_string(record).expect("the satellite started opencode");
    let line = text
        .lines()
        .find(|line| line.contains(" serve"))
        .expect("an `opencode serve` line");
    let mut words = line.split_whitespace();
    let password = words.next().unwrap().to_owned();
    let words: Vec<&str> = words.collect();
    let port = words
        .iter()
        .position(|w| *w == "--port")
        .and_then(|at| words.get(at + 1))
        .and_then(|port| port.parse().ok())
        .expect("a --port");
    (port, password)
}

/// The next hubs `id` sends.
async fn next_hubs(client: &mut Client, id: &RequestId) -> hub::Hubs {
    loop {
        let (subscription, item) = client.next_stream_within(Duration::from_secs(60)).await;
        if &subscription == id
            && let StreamItem::Hub(hubs) = item
        {
            return *hubs;
        }
    }
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn a_swarms_orchestrator_answers_and_carries_its_hub_context() {
    let root = tempfile::tempdir().unwrap();
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.path().join("commander"))
        .env("RUST_LOG", "warn,ftll_commander::hub=info")
        .env(KEYCHAIN.0, KEYCHAIN.1);
    let (commander, addr) = spawn(commander, COMMANDER_LISTENING, "ftll commander").unwrap();
    let _commander = Stopping(commander);
    let record = root.path().join("opencode-serve.txt");
    let binary = wrapper(root.path(), &record);
    let mut satellite = Process::new(FTLL);
    satellite
        .args(["satellite", "--port", "0", "--name", "sat-1", "--commander"])
        .arg(addr.to_string())
        .arg("--data-dir")
        .arg(root.path().join("sat-1"))
        .arg("--opencode-bin")
        .arg(&binary)
        .env("RUST_LOG", "warn")
        .env(KEYCHAIN.0, KEYCHAIN.1);
    let (satellite, _) = spawn(satellite, LISTENING, "sat-1").expect("the satellite starts");
    let _satellite = Stopping(satellite);
    let auth = local_auth(&root.path().join("commander"));
    let mut client = Client::connect_as(addr, Some(auth.clone())).await;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let Ok(Reply::Machines { machines }) = client.command(Command::Machine(machine::Command::List)).await
        else {
            panic!("machines")
        };
        if machines.iter().any(|m| m.status == MachineStatus::Online) {
            break;
        }
        assert!(Instant::now() < deadline, "the satellite registers");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // S5: the user's gateway through BYOK when its file is there.
    let model = super::e2e_board::model_for(addr, &root.path().join("commander"), &mut client).await;
    let folder = root.path().join("app");
    std::fs::create_dir_all(&folder).unwrap();
    let Reply::Project { project } = command(
        &mut client,
        Command::Placement(placement::Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
            machine: Some("sat-1".into()),
            project: None,
        }),
    )
    .await
    else {
        panic!("a project")
    };
    println!("commander {addr}: project {} on sat-1; model {model}", project.id);

    let follow = RequestId("hubs".into());
    assert_eq!(
        client.request_as(follow.clone(), Request::SubscribeHub).await,
        Ok(Reply::Subscribed)
    );
    let enable = Command::Hub(hub::Command::Enable {
        project: project.id.clone(),
        goal: Some(GOAL.into()),
        machine: None,
    });
    assert_eq!(command(&mut client, enable).await, Reply::Accepted);
    let configure = Command::Hub(hub::Command::Configure {
        project: project.id.clone(),
        settings: Settings {
            model: Some(model.clone()),
            ..Settings::default()
        },
    });
    assert_eq!(command(&mut client, configure).await, Reply::Accepted);
    let pm: ThreadId = loop {
        let hubs = next_hubs(&mut client, &follow).await;
        if let Some(pm) = hubs.get(&project.id).and_then(|hub| hub.pm.clone()) {
            let machine = hubs.get(&project.id).and_then(|hub| hub.machine.clone());
            println!("swarm on: orchestrator thread {pm} on {machine:?}");
            break pm;
        }
    };

    command(
        &mut client,
        Command::MessageSend {
            thread: pm.clone(),
            text: "Reply with exactly: ack".into(),
            attachments: Vec::new(),
            delivery: Default::default(),
        },
    )
    .await;
    let started = Instant::now();
    let Finished { outcome, said, .. } = finished(addr, &auth, &pm).await;
    println!(
        "orchestrator: run.finished {outcome:?} after {}ms, said {said:?}",
        started.elapsed().as_millis()
    );
    if free_tier_spent(&outcome) {
        println!("skipped: free tier limit ({outcome:?})");
        return;
    }
    assert_eq!(outcome, RunOutcome::Completed);
    assert_eq!(said.trim().trim_end_matches('.').to_lowercase(), "ack");

    // The PM's session, read back from opencode serve itself.
    let (port, password) = served(&record);
    let http = reqwest::Client::new();
    let get = |path: String| {
        http.get(format!("http://127.0.0.1:{port}{path}"))
            .basic_auth("opencode", Some(password.clone()))
            .send()
    };
    let sessions: Value = get("/api/session".into()).await.unwrap().json().await.unwrap();
    let ids: Vec<String> = sessions["data"]
        .as_array()
        .or_else(|| sessions.as_array())
        .into_iter()
        .flatten()
        .filter_map(|s| s["id"].as_str().map(str::to_owned))
        .collect();
    let mut found = None;
    for id in &ids {
        let entries: Value = get(format!("/api/experimental/session/{id}/instructions/entries"))
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if let Some(entry) = entries["data"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|e| e["key"] == "ftll-project")
        {
            found = Some((id.clone(), entry["value"].as_str().unwrap_or_default().to_owned()));
        }
    }
    let (session, entry) = found.expect("the orchestrator's session carries the hub's entry");
    println!(
        "opencode session {session} instruction entry ftll-project ({} chars):\n{entry}",
        entry.chars().count()
    );
    assert!(entry.contains(&format!("Goal: {GOAL}")));
    assert!(entry.contains(PLANNER_LINE));
    assert!(entry.chars().count() <= CONTEXT_CAP);
    // The planner profile (`ftll-captain`): the session's own rules deny edits and the shell.
    let info: Value = get(format!("/api/session/{session}"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let rules = info.pointer("/data/permissions").cloned().unwrap_or(Value::Null);
    let denied = |action: &str| {
        rules
            .as_array()
            .into_iter()
            .flatten()
            .any(|rule| rule["action"] == action && rule["effect"] == "deny")
    };
    println!(
        "session rules deny shell: {}, edit: {}",
        denied("shell"),
        denied("edit")
    );
    assert!(denied("shell") && denied("edit"), "{rules}");
    println!("hub: ok");
}
