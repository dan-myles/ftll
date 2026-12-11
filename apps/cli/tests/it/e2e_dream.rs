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

#![cfg(unix)]

use std::process::Command as Process;
use std::time::{Duration, Instant};

use ftll_protocol::hub::dream::{self as dream_wire, Config, RunState};
use ftll_protocol::hub::memory as wire;
use ftll_protocol::hub::{self, Settings};
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement;
use ftll_protocol::{Command, Reply};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};

use super::e2e_board::{add_gateway, gateway};
use super::e2e_delegate::{MODEL, Stopping, command, local_auth};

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

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn a_dream_over_a_small_journal_revises_a_fact() {
    let explicit = std::env::var("FTLL_E2E_MODEL").ok();
    let gateway = if explicit.is_none() { gateway() } else { None };
    let root = tempfile::tempdir().unwrap();
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.path().join("commander"))
        .env("RUST_LOG", "warn,ftll_commander::hub::dream=info")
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
    let model = match (&explicit, &gateway) {
        (Some(model), _) => model.clone(),
        (None, Some(gateway)) => {
            add_gateway(addr, &root.path().join("commander"), &mut client, gateway).await
        }
        (None, None) => MODEL.to_owned(),
    };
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

    let Reply::Dream(dream_wire::Reply::Started { run, .. }) = command(
        &mut client,
        Command::Dream(dream_wire::Command::Start {
            project: project.id.clone(),
        }),
    )
    .await
    else {
        panic!("a dream")
    };
    println!(
        "commander {addr}: project {} dream {run} started on {model}",
        project.id
    );
    let started = Instant::now();
    let deadline = started + Duration::from_secs(10 * 60);
    let ended = loop {
        let Reply::Dream(dream_wire::Reply::Runs { runs, .. }) = command(
            &mut client,
            Command::Dream(dream_wire::Command::List {
                project: project.id.clone(),
            }),
        )
        .await
        else {
            panic!("the dreams")
        };
        let found = runs.into_iter().find(|r| r.id == run).expect("the run");
        if !found.state.live() {
            break found;
        }
        assert!(Instant::now() < deadline, "the dream never ended: {found:?}");
        tokio::time::sleep(Duration::from_secs(1)).await;
    };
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
