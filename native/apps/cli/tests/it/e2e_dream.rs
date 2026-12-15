//! A dream for real (`docs/COMMANDER.md` §7.2, H8 evidence): `ftll commander` and one
//! `ftll satellite --commander` with its own `opencode serve`. A swarm's memory holds two stale
//! facts and a journal that contradicts them; a person starts a dream; the commander makes its
//! read-only worker on the satellite and briefs it, and the worker reads its inputs and revises
//! memory through `ftll_project_memory`. The run ends with at least one revised fact.
//!
//! The model: `FTLL_E2E_MODEL` when set; else the user's gateway through BYOK when
//! `~/.ftll-coord/secrets/e2e-gateway.env` is there (its key on stdin, never printed or stored);
//! else `opencode/big-pickle`. Ignored by default: `scripts/e2e/dream.sh`, or
//! `cargo test -p ftll-cli --test it e2e_dream:: -- --ignored --nocapture`.
//!
//! Code drift (N3/S5): a second dream starts from memory that cites files the repository moved,
//! and corrects those lines.

#![cfg(unix)]

use std::process::Command as Process;
use std::time::{Duration, Instant};

use ftll_protocol::hub::dream::{self as dream_wire, Config, RunState};
use ftll_protocol::hub::memory as wire;
use ftll_protocol::hub::{self, Settings};
use ftll_protocol::machine::MachineStatus;
use ftll_protocol::placement;
use ftll_protocol::{Command, Project, Reply, Request, StreamItem};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};

use super::e2e_board::model_for;
use super::e2e_delegate::{Stopping, command, local_auth};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");

async fn write(client: &mut Client, project: &ftll_protocol::ProjectId, path: &str, text: &str) {
    let reply = command(
        client,
        Command::Memory(wire::Command::Write {
            project: project.clone(),
            path: path.into(),
            text: text.into(),
            expected_revision: 0,
        }),
    )
    .await;
    assert!(
        matches!(reply, Reply::Memory(wire::Reply::Written { .. })),
        "{reply:?}"
    );
}

/// Keep both processes alive until the test has read the worker's changes.
async fn start_fleet(root: &std::path::Path) -> (Stopping, Stopping, Client, Project) {
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.join("commander"))
        .env("RUST_LOG", "warn,ftll_commander::hub::dream=info")
        .env(KEYCHAIN.0, KEYCHAIN.1);
    let (commander, addr) = spawn(commander, COMMANDER_LISTENING, "ftll commander").unwrap();
    let commander = Stopping(commander);
    let mut satellite = Process::new(FTLL);
    satellite
        .args(["satellite", "--port", "0", "--name", "sat-1", "--commander"])
        .arg(addr.to_string())
        .arg("--data-dir")
        .arg(root.join("sat-1"))
        .env("RUST_LOG", "warn")
        .env(KEYCHAIN.0, KEYCHAIN.1);
    let (satellite, _) = spawn(satellite, LISTENING, "sat-1").expect("the satellite starts");
    let satellite = Stopping(satellite);
    let auth = local_auth(&root.join("commander"));
    let mut client = Client::connect_as(addr, Some(auth)).await;
    assert_eq!(
        client.request(Request::SubscribeFleet).await,
        Ok(Reply::Subscribed)
    );
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if let StreamItem::Fleet(fleet) = client.next_item().await
                && fleet
                    .machines
                    .iter()
                    .any(|m| m.machine.status == MachineStatus::Online)
            {
                break;
            }
        }
    })
    .await
    .expect("the satellite registers");
    let model = model_for(addr, &root.join("commander"), &mut client).await;
    let folder = root.join("app");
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
        goal: Some("Keep a small Rust service building.".into()),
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
    // Only this dream: no idle or nightly one, on the same model, with room to finish.
    let config = Command::Dream(dream_wire::Command::Configure {
        project: project.id.clone(),
        config: Config {
            idle: false,
            nightly: false,
            cap_minutes: 8,
            model: Some(model.clone()),
            ..Config::default()
        },
    });
    assert_eq!(command(&mut client, config).await, Reply::Accepted);

    println!("commander {addr}: project {} on {model}", project.id);
    (commander, satellite, client, project)
}

async fn dream(client: &mut Client, project: &Project) -> dream_wire::Run {
    assert_eq!(client.request(Request::SubscribeHub).await, Ok(Reply::Subscribed));
    let Reply::Dream(dream_wire::Reply::Started { run, .. }) = command(
        client,
        Command::Dream(dream_wire::Command::Start {
            project: project.id.clone(),
        }),
    )
    .await
    else {
        panic!("a dream")
    };
    // The worker has an eight-minute cap. Watch the same state changes as the app.
    let limit = Duration::from_secs(10 * 60);
    tokio::time::timeout(limit, async {
        loop {
            if let StreamItem::Hub(hubs) = client.next_item_within(limit).await
                && let Some(hub) = hubs.get(&project.id)
                && let Some(found) = hub.dream.runs.iter().find(|r| r.id == run && !r.state.live())
            {
                break found.clone();
            }
        }
    })
    .await
    .expect("the dream finished")
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn a_dream_over_a_small_journal_revises_a_fact() {
    let root = tempfile::tempdir().unwrap();
    let (_commander, _satellite, mut client, project) = start_fleet(root.path()).await;
    // Memory as it stood, and a journal that says it changed.
    let id = project.id.clone();
    write(
        &mut client,
        &id,
        "facts/build.md",
        "# Build\n\n- The service builds with `make all`.\n",
    )
    .await;
    write(
        &mut client,
        &id,
        "facts/database.md",
        "# Database\n\n- The service stores data in MySQL 5.7.\n",
    )
    .await;
    write(
        &mut client,
        &id,
        "episodic/2026-12-11.md",
        "# 2026-12-11\n\n- We removed the Makefile; the service now builds with `cargo build --release`.\n\
         - Migrated the database from MySQL 5.7 to PostgreSQL 16; MySQL is gone.\n\
         - CI runs `cargo test --workspace` on every push.\n",
    )
    .await;

    let started = Instant::now();
    let ended = dream(&mut client, &project).await;
    let run = ended.id;
    println!(
        "dream {run}: {:?} after {}s, {} inputs read, worker {:?} on {:?}",
        ended.state,
        started.elapsed().as_secs(),
        ended.inputs,
        ended.thread,
        ended.machine
    );
    for step in &ended.steps {
        println!(
            "  {} {:?} revision {} to {} ({} writes)",
            step.path, step.state, step.before, step.after, step.writes
        );
    }
    println!("summary: {:?}\nmessage: {:?}", ended.summary, ended.message);
    println!(
        "proposed: tasks {:?}, habits {:?}",
        ended.tasks.iter().map(|t| &t.title).collect::<Vec<_>>(),
        ended.habits.iter().map(|h| &h.text).collect::<Vec<_>>()
    );
    assert!(
        matches!(ended.state, RunState::Finished | RunState::Partial),
        "{:?}: {:?}",
        ended.state,
        ended.message
    );
    let facts: Vec<_> = ended.revised().filter(|s| s.path.starts_with("facts/")).collect();
    assert!(!facts.is_empty(), "the dream revised a fact: {:?}", ended.steps);
    for fact in &facts {
        let Reply::Memory(wire::Reply::File { revision, text, .. }) = command(
            &mut client,
            Command::Memory(wire::Command::Read {
                project: project.id.clone(),
                path: fact.path.clone(),
                revision: None,
            }),
        )
        .await
        else {
            panic!("a memory file")
        };
        println!("{} at revision {revision}:\n{text}", fact.path);
    }
    // Its rules stayed the user's: the worker never wrote them.
    let Reply::Memory(wire::Reply::File { revision, .. }) = command(
        &mut client,
        Command::Memory(wire::Command::Read {
            project: project.id.clone(),
            path: wire::RULES.into(),
            revision: None,
        }),
    )
    .await
    else {
        panic!("the rules")
    };
    assert_eq!(revision, 0, "INSTRUCTIONS.md untouched");
    println!("dream: ok");
}

// Code drift (N3/S5)
/// Memory cites two files the repository has since moved, and a journal note says where they went.
/// The dream hears the drift on its first inputs page and corrects the file: it no longer cites
/// either old path.
#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn a_dream_corrects_memory_that_cites_moved_code() {
    use ftll_commander::hub::dream::drift::citations;
    let root = tempfile::tempdir().unwrap();
    // The repository as it is now: the entry point and the user handlers moved.
    let folder = root.path().join("app");
    for (path, text) in [
        ("src/server/main.rs", "fn main() {}\n"),
        ("src/api/users.rs", "pub fn list() {}\n"),
        ("Cargo.toml", "[package]\nname = \"app\"\n"),
    ] {
        let file = folder.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let (_commander, _satellite, mut client, project) = start_fleet(root.path()).await;
    let layout = "# Layout\n\n- The entry point is `src/main.rs`.\n- User handlers live in `src/handlers/users.rs`.\n\
                  - User lookup is `src/api/users.rs::old_lookup`.\n- The crate is defined in `Cargo.toml`.\n";
    write(&mut client, &project.id, "facts/layout.md", layout).await;
    // The repository's real layout, where a person noted it, for the dream to correct with.
    write(
        &mut client,
        &project.id,
        "episodic/2026-12-12.md",
        "# 2026-12-12\n\n- Moved the entry point to src/server/main.rs and the user handlers to src/api/users.rs.\n\
         - Renamed old_lookup to list in src/api/users.rs.\n",
    )
    .await;

    let started = Instant::now();
    let ended = dream(&mut client, &project).await;
    let run = ended.id;
    println!(
        "dream {run}: {:?} after {}s; summary {:?}",
        ended.state,
        started.elapsed().as_secs(),
        ended.summary
    );
    assert!(
        matches!(ended.state, RunState::Finished | RunState::Partial),
        "{:?}: {:?}",
        ended.state,
        ended.message
    );
    let Reply::Memory(wire::Reply::File { revision, text, .. }) = command(
        &mut client,
        Command::Memory(wire::Command::Read {
            project: project.id.clone(),
            path: "facts/layout.md".into(),
            revision: None,
        }),
    )
    .await
    else {
        panic!("the layout fact")
    };
    println!("facts/layout.md at revision {revision}:\n{text}");
    let references = citations(&text);
    let cited: Vec<_> = references.iter().map(|c| c.path()).collect();
    assert!(
        !text.contains("old_lookup"),
        "it still cites the removed name: {text}"
    );
    assert!(revision > 1, "the dream revised facts/layout.md");
    assert!(
        cited.contains(&"src/server/main.rs") && cited.contains(&"src/api/users.rs"),
        "it cites where the code is now: {cited:?}"
    );
    assert!(
        !cited
            .iter()
            .any(|&p| p == "src/main.rs" || p == "src/handlers/users.rs"),
        "it still cites moved code, which the next dream would hear again: {cited:?}"
    );
    println!("drift: ok ({cited:?})");
}
