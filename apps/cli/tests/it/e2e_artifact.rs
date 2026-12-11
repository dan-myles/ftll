//! A swarm's artifacts on a real fleet (H5 evidence, `docs/COMMANDER.md` §7.2): an `ftll
//! commander` and an `ftll satellite --commander` with its own `opencode serve`, the
//! coordinator's gateway added once on the commander (BYOK, K1), and a thread of a project whose
//! swarm is on, on the gateway's model. The agent publishes a Markdown artifact with
//! `ftll_project_artifact` (inline), then writes a file in its checkout and publishes it as the
//! same slug by `path` (the satellite uploads it): version 2, and version 1 still readable.
//!
//! Needs `opencode` 2.x on `PATH` and `~/.ftll-coord/secrets/e2e-gateway.env`, so it's ignored by
//! default: `cargo test -p ftll-cli --test it e2e_artifact -- --ignored --nocapture`.

#![cfg(unix)]

use std::process::{Command as Process, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::hub::artifact as wire;
use ftll_protocol::hub::{self, Settings};
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, ProjectId, Reply, RunOutcome, credential};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};

use super::e2e_delegate::{Finished, command, finished};
use crate::e2e_two_satellites::accounts::{Stopping, gateway, local_auth, log_file};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const MODEL_WAIT: Duration = Duration::from_secs(300);
const FIRST: &str = "FTLL artifact e2e: version one.";
const SECOND: &str = "FTLL artifact e2e: version two, uploaded from the checkout.";

/// `slug`'s version `version` (the newest when `None`), once it exists.
async fn read(
    client: &mut Client,
    project: &ProjectId,
    slug: &str,
    version: Option<u64>,
) -> Option<wire::Reply> {
    match client
        .command(Command::Artifact(wire::Command::Read {
            project: project.clone(),
            slug: slug.into(),
            version,
        }))
        .await
    {
        Ok(Reply::Artifact(reply)) => Some(reply),
        _ => None,
    }
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH and the e2e gateway"]
async fn an_agent_on_the_gateway_publishes_an_artifact_and_a_second_version() {
    let Some(endpoint) = gateway() else {
        println!("no gateway file: the gateway run is owed");
        return;
    };
    println!("endpoint: the coordinator's gateway, model {}", endpoint.model);
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.join("commander"))
        .env("RUST_LOG", "info")
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .stderr(log_file(&root, "commander"));
    let (commander, addr) = spawn(commander, COMMANDER_LISTENING, "ftll commander").unwrap();
    let _commander = Stopping(commander);
    let mut satellite = Process::new(FTLL);
    satellite
        .args(["satellite", "--port", "0", "--name", "sat-a", "--commander"])
        .arg(addr.to_string())
        .arg("--data-dir")
        .arg(root.join("sat-a"))
        .env("RUST_LOG", "info")
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .stderr(log_file(&root, "sat-a"));
    let (satellite, _) = spawn(satellite, LISTENING, "sat-a").expect("the satellite starts");
    let _satellite = Stopping(satellite);
    let auth = local_auth(&root.join("commander"));
    let mut client = Client::connect_as(addr, Some(auth.clone())).await;
    let deadline = Instant::now() + Duration::from_secs(90);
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

    // The gateway, once, on the commander, its key on stdin.
    let mut add = Process::new(FTLL)
        .args(["accounts", "--port", &addr.port().to_string(), "--data-dir"])
        .arg(root.join("commander"))
        .args([
            "add-endpoint",
            "E2E gateway",
            "--base-url",
            &endpoint.base_url,
            "--models",
            &endpoint.model,
        ])
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        add.stdin
            .take()
            .unwrap()
            .write_all(endpoint.key.as_bytes())
            .unwrap();
    }
    assert!(
        add.wait_with_output().unwrap().status.success(),
        "ftll accounts add-endpoint failed"
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let Ok(Reply::Account(credential::Reply::Accounts { accounts })) =
            client.command(Command::Account(credential::Command::List)).await
        else {
            panic!("accounts")
        };
        if accounts.iter().all(|a| {
            !a.machines.is_empty()
                && a.machines
                    .iter()
                    .all(|m| m.applied == credential::Applied::Applied)
        }) {
            break;
        }
        assert!(Instant::now() < deadline, "the satellite never took the account");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let model = format!("e2e-gateway/{}", endpoint.model);

    let folder = root.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let Reply::Project { project } = command(
        &mut client,
        Command::Placement(placement::Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
            machine: Some("sat-a".into()),
            project: None,
        }),
    )
    .await
    else {
        panic!("a project")
    };
    let enable = Command::Hub(hub::Command::Enable {
        project: project.id.clone(),
        goal: Some("Publish what the user asks for as artifacts.".into()),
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
            title: Some("Artifact e2e".into()),
            model: Some(model.clone()),
            workspace: Default::default(),
            on: Place::Machine {
                machine: "sat-a".into(),
            },
        }),
    )
    .await
    else {
        panic!("a thread")
    };
    println!(
        "commander {addr}: project {} swarm on; thread {} on sat-a",
        project.id, thread.id
    );

    // Version 1, inline.
    let first = format!(
        "Call the tool `ftll_project_artifact` with action `publish`, slug `e2e-plan`, title `E2E plan`, kind \
         `markdown` and content exactly `# E2E plan\n\n{FIRST}\n`. Then reply with exactly: done"
    );
    command(
        &mut client,
        Command::MessageSend {
            thread: thread.id.clone(),
            text: first,
            attachments: Vec::new(),
            delivery: Default::default(),
        },
    )
    .await;
    let started = Instant::now();
    let Finished { outcome, said, .. } = finished(addr, &auth, &thread.id).await;
    println!(
        "turn 1: {outcome:?} after {} ms, said {said:?}",
        started.elapsed().as_millis()
    );
    assert_eq!(outcome, RunOutcome::Completed);
    let Some(wire::Reply::Artifact { version, text, .. }) =
        read(&mut client, &project.id, "e2e-plan", None).await
    else {
        panic!("the agent published e2e-plan")
    };
    println!("e2e-plan version {}: {:?}", version.version, text);
    assert_eq!(version.version, 1);
    assert!(text.as_deref().unwrap_or_default().contains(FIRST));

    // Version 2, from a file in its checkout, by upload.
    let second = format!(
        "Write a file `notes/plan.md` in your working directory with exactly these two lines:\n# E2E plan\n{SECOND}\n\
         Then call `ftll_project_artifact` with action `publish`, slug `e2e-plan`, kind `markdown`, path \
         `notes/plan.md` and note `from the file`. Then reply with exactly: done"
    );
    command(
        &mut client,
        Command::MessageSend {
            thread: thread.id.clone(),
            text: second,
            attachments: Vec::new(),
            delivery: Default::default(),
        },
    )
    .await;
    let started = Instant::now();
    // The run is followed (and its requests approved, as a person would) while version 2 is
    // waited for: the turn may not have started when the follower first looks.
    let published = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let follow = {
        let (auth, thread, published) = (auth.clone(), thread.id.clone(), published.clone());
        tokio::spawn(async move {
            loop {
                let done = finished(addr, &auth, &thread).await;
                if published.load(std::sync::atomic::Ordering::SeqCst) {
                    return done;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        })
    };
    let deadline = Instant::now() + MODEL_WAIT;
    let newest = loop {
        if let Some(wire::Reply::Artifact { version, text, .. }) =
            read(&mut client, &project.id, "e2e-plan", None).await
            && version.version >= 2
        {
            published.store(true, std::sync::atomic::Ordering::SeqCst);
            break (version, text);
        }
        assert!(Instant::now() < deadline, "version 2 never came");
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    let Finished { outcome, said, .. } = follow.await.unwrap();
    println!(
        "turn 2: {outcome:?} after {} ms, said {said:?}",
        started.elapsed().as_millis()
    );
    println!(
        "e2e-plan version {} ({} bytes, note {:?}, from {:?}): {:?}",
        newest.0.version, newest.0.size, newest.0.note, newest.0.machine, newest.1
    );
    assert_eq!(newest.0.version, 2);
    assert!(newest.1.as_deref().unwrap_or_default().contains(SECOND));
    let Some(wire::Reply::Artifact { text, .. }) = read(&mut client, &project.id, "e2e-plan", Some(1)).await
    else {
        panic!("version 1")
    };
    assert!(
        text.as_deref().unwrap_or_default().contains(FIRST),
        "version 1 stays readable"
    );
    let Ok(Reply::Artifact(wire::Reply::History { versions, .. })) = client
        .command(Command::Artifact(wire::Command::History {
            project: project.id.clone(),
            slug: "e2e-plan".into(),
        }))
        .await
    else {
        panic!("a history")
    };
    println!(
        "history: {:?}",
        versions
            .iter()
            .map(|v| (v.version, v.actor, v.note.clone(), v.thread.clone()))
            .collect::<Vec<_>>()
    );
    assert!(versions.iter().all(|v| v.thread.as_ref() == Some(&thread.id)));
    println!("artifacts: ok");
}
