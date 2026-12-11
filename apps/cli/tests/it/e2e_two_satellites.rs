//! Two real satellites behind one commander (`docs/COMMANDER.md` §7.2, C4b evidence d): an
//! `ftll commander`, and two `ftll satellite --commander` processes each with its own
//! `opencode serve`, on the free model `opencode/big-pickle`. Through the commander only: a
//! project and a thread on each satellite, the same prompt to both, and each reply streams back.
//!
//! Needs `opencode` 2.x on `PATH` and network access, so it's ignored by default:
//! `scripts/e2e/two-satellites.sh`, or
//! `cargo test -p ftll-cli --test it e2e_two_satellites:: -- --ignored --nocapture`.

#![cfg(unix)]

use std::path::Path;
use std::process::{Child, Command as Process};
use std::time::{Duration, Instant};

use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, Event, MachineId, Reply, Request, RunOutcome, StreamItem, ThreadId};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, LISTENING, spawn};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const MODEL: &str = "opencode/big-pickle";
const PROMPT: &str = "Reply with exactly: pong";
const MODEL_WAIT: Duration = Duration::from_secs(180);

/// OpenCode's free models answer this once the day's free usage is spent.
fn free_tier_spent(outcome: &RunOutcome) -> bool {
    matches!(outcome, RunOutcome::Failed { message } if message.contains("Free usage limit") || message.contains("FreeUsageLimit"))
}

/// A child process, stopped with SIGTERM (so a satellite stops its `opencode serve`) when dropped.
struct Stopping(Child);

impl Drop for Stopping {
    fn drop(&mut self) {
        if let Ok(None) = self.0.try_wait() {
            let _ = Process::new("kill")
                .args(["-TERM", &self.0.id().to_string()])
                .status();
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                if let Ok(Some(_)) = self.0.try_wait() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn satellite(root: &Path, name: &str, commander: std::net::SocketAddr) -> Stopping {
    let mut command = Process::new(FTLL);
    command
        .args(["satellite", "--port", "0", "--name", name, "--commander"])
        .arg(commander.to_string())
        .arg("--data-dir")
        .arg(root.join(name))
        .env("RUST_LOG", "warn");
    let (child, _) = spawn(command, LISTENING, name).expect("the satellite starts");
    Stopping(child)
}

/// `Hello.auth` for an app on this machine: the commander's local token in `dir`.
fn local_auth(dir: &Path) -> String {
    let path = dir.join(ftll_link::pairing::LOCAL_TOKEN);
    let token = ftll_link::pairing::read_local_token(&path)
        .unwrap()
        .unwrap_or_else(|| panic!("no local token at {}", path.display()));
    ftll_protocol::machine::Credential::Local(token).to_auth()
}

/// Commands can wait on OpenCode starting up; retry the ones refused meanwhile.
async fn command(client: &mut Client, command: Command) -> Reply {
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        match client.command(command.clone()).await {
            Ok(reply) => return reply,
            Err(error) if Instant::now() < deadline => {
                println!("  retrying {command:?}: {error}");
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Err(error) => panic!("{command:?} failed: {error}"),
        }
    }
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH and network access"]
async fn two_satellites_answer_through_one_commander() {
    let root = tempfile::tempdir().unwrap();
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.path().join("commander"))
        .env("RUST_LOG", "warn");
    let (commander, addr) = spawn(commander, COMMANDER_LISTENING, "ftll commander").unwrap();
    let _commander = Stopping(commander);
    let _a = satellite(root.path(), "sat-a", addr);
    let _b = satellite(root.path(), "sat-b", addr);

    let mut client = Client::connect_as(addr, Some(local_auth(&root.path().join("commander")))).await;
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let Ok(Reply::Machines { machines }) = client.command(Command::Machine(machine::Command::List)).await
        else {
            panic!("machines")
        };
        let online = machines
            .iter()
            .filter(|m| m.status == MachineStatus::Online)
            .count();
        if online == 2 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "both satellites register: {machines:?}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!("commander {addr}: sat-a and sat-b online");

    let mut threads: Vec<(String, ThreadId)> = Vec::new();
    for name in ["sat-a", "sat-b"] {
        let folder = root.path().join(format!("{name}-project"));
        std::fs::create_dir_all(&folder).unwrap();
        let Reply::Project { project } = command(
            &mut client,
            Command::Placement(placement::Command::ProjectAdd {
                path: folder.to_str().unwrap().into(),
                machine: Some(name.into()),
                project: None,
            }),
        )
        .await
        else {
            panic!("a project")
        };
        let Reply::Thread { thread } = command(
            &mut client,
            Command::Placement(placement::Command::ThreadCreate {
                project: project.id.clone(),
                title: None,
                model: Some(MODEL.into()),
                workspace: Default::default(),
                on: Place::Machine { machine: name.into() },
            }),
        )
        .await
        else {
            panic!("a thread")
        };
        assert_eq!(thread.machine.as_ref().map(MachineId::as_str), Some(name));
        println!("{name}: thread {} in project {}", thread.id, project.id);
        threads.push((name.to_owned(), thread.id));
    }

    for (name, thread) in &threads {
        let mut watcher = Client::connect_as(addr, Some(local_auth(&root.path().join("commander")))).await;
        watcher
            .request(Request::SubscribeThread {
                thread: thread.clone(),
                after: None,
                log: None,
            })
            .await
            .unwrap();
        let first = loop {
            match watcher.next_item_within(MODEL_WAIT).await {
                StreamItem::Thread(snapshot) => break snapshot,
                _ => continue,
            }
        };
        assert_eq!(
            first.thread.machine.as_ref().map(MachineId::as_str),
            Some(name.as_str())
        );
        command(
            &mut client,
            Command::MessageSend {
                thread: thread.clone(),
                text: PROMPT.into(),
                attachments: Default::default(),
                delivery: Default::default(),
            },
        )
        .await;
        let started = Instant::now();
        let mut streamed = String::new();
        let mut deltas = 0;
        let outcome = loop {
            let StreamItem::Event(record) = watcher.next_item_within(MODEL_WAIT).await else {
                continue;
            };
            match record.event {
                Event::ItemTextAppended { text, .. } => {
                    deltas += 1;
                    streamed.push_str(&text);
                }
                Event::RunFinished { outcome, .. } => break outcome,
                _ => {}
            }
        };
        println!(
            "{name}: run.finished {outcome:?} after {}ms, {deltas} deltas, streamed {streamed:?}",
            started.elapsed().as_millis()
        );
        if free_tier_spent(&outcome) {
            println!("skipped: free tier limit ({outcome:?})");
            return;
        }
        assert_eq!(outcome, RunOutcome::Completed);
        assert!(streamed.to_lowercase().contains("pong"), "streamed {streamed:?}");
    }
}

// Loadouts (unit C6) on a real fleet.
#[path = "e2e_two_satellites/loadouts.rs"]
mod loadouts;
// BYOK (K1) on a real fleet.
#[path = "e2e_two_satellites/accounts.rs"]
pub(crate) mod accounts;
// Thread extras (U4): `/clear` and forks on a real model.
#[path = "e2e_two_satellites/extras.rs"]
mod extras;
