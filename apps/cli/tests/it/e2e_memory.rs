//! A swarm's memory for real (`docs/COMMANDER.md` §7.2, H2 evidence): `ftll commander` and one
//! `ftll satellite --commander` with its own `opencode serve`. With the project's swarm on, a
//! thread of it is told to append one exact line to `facts/test.md` with `ftll_project_memory`;
//! afterwards the commander's current revision of that file has the line, and so does the file in
//! the commander's memory folder.
//!
//! Runs on `FTLL_E2E_MODEL`, else the user's gateway through BYOK (`e2e_board::model_for`), else
//! `opencode/big-pickle`; when OpenCode's free tier is spent it says "skipped: free tier limit" instead of failing. Ignored by default:
//! `scripts/e2e/memory.sh`, or `cargo test -p ftll-cli --test it e2e_memory:: -- --ignored
//! --nocapture`.

#![cfg(unix)]

use std::process::Command as Process;
use std::time::{Duration, Instant};

use ftll_protocol::hub::memory as wire;
use ftll_protocol::hub::{self, Settings};
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, Reply, RunOutcome};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};

use super::e2e_delegate::{Finished, Stopping, command, finished, free_tier_spent, local_auth};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const LINE: &str = "FTLL memory e2e: the build runs with cargo, and the tests with cargo test.";

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn an_agent_appends_one_exact_line_to_a_memory_fact() {
    let root = tempfile::tempdir().unwrap();
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.path().join("commander"))
        .env("RUST_LOG", "warn,ftll_commander::tools=info")
        .env(KEYCHAIN.0, KEYCHAIN.1);
    let (commander, addr) = spawn(commander, COMMANDER_LISTENING, "ftll commander").unwrap();
    let _commander = Stopping(commander);
    let mut satellite = Process::new(FTLL);
    satellite
        .args(["satellite", "--port", "0", "--name", "sat-1", "--commander"])
        .arg(addr.to_string())
        .arg("--data-dir")
        .arg(root.path().join("sat-1"))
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
    let enable = Command::Hub(hub::Command::Enable {
        project: project.id.clone(),
        goal: Some("Remember what the user asks you to remember.".into()),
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
    let Reply::Thread { thread } = command(
        &mut client,
        Command::Placement(placement::Command::ThreadCreate {
            project: project.id.clone(),
            title: Some("Memory e2e".into()),
            model: Some(model.clone()),
            workspace: Default::default(),
            on: Place::Machine {
                machine: "sat-1".into(),
            },
        }),
    )
    .await
    else {
        panic!("a thread")
    };
    println!(
        "commander {addr}: project {} swarm on; thread {} on sat-1; model {model}",
        project.id, thread.id
    );

    let prompt = format!(
        "Call the tool `ftll_project_memory` with action `append`, path `facts/test.md` and text exactly \
         `{LINE}`. Then reply with exactly: done"
    );
    command(
        &mut client,
        Command::MessageSend {
            thread: thread.id.clone(),
            text: prompt,
            attachments: Vec::new(),
            delivery: Default::default(),
        },
    )
    .await;
    let started = Instant::now();
    let Finished { outcome, said, .. } = finished(addr, &auth, &thread.id).await;
    println!(
        "agent: run.finished {outcome:?} after {}ms, said {said:?}",
        started.elapsed().as_millis()
    );
    if free_tier_spent(&outcome) {
        println!("skipped: free tier limit ({outcome:?})");
        return;
    }
    assert_eq!(outcome, RunOutcome::Completed);

    let read = Command::Memory(wire::Command::Read {
        project: project.id.clone(),
        path: "facts/test.md".into(),
        revision: None,
    });
    let Reply::Memory(wire::Reply::File { revision, text, .. }) = command(&mut client, read).await else {
        panic!("a memory file")
    };
    println!("facts/test.md at revision {revision}:\n{text}");
    assert!(revision >= 1, "the agent wrote it");
    assert!(text.lines().any(|line| line.trim() == LINE), "{text:?}");
    let history = Command::Memory(wire::Command::History {
        project: project.id.clone(),
        path: "facts/test.md".into(),
    });
    let Reply::Memory(wire::Reply::History { revisions, .. }) = command(&mut client, history).await else {
        panic!("a history")
    };
    println!(
        "history: {:?}",
        revisions
            .iter()
            .map(|r| (r.revision, r.actor, r.note.clone(), r.thread.clone()))
            .collect::<Vec<_>>()
    );
    assert_eq!(revisions[0].thread.as_ref(), Some(&thread.id));
    // The disk follows the committed revision.
    let on_disk = std::fs::read_dir(root.path().join("commander/projects"))
        .unwrap()
        .flatten()
        .map(|dir| dir.path().join("memory/facts/test.md"))
        .find(|path| path.exists())
        .expect("the file in the commander's memory folder");
    assert_eq!(std::fs::read_to_string(&on_disk).unwrap(), text);
    println!("{}: same text", on_disk.display());
    println!("memory: ok");
}
