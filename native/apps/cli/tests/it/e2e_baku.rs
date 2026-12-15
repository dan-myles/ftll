//! 3D for real (B1, `docs/FLEET.md` §9): an `ftll commander` and an `ftll satellite` with its own
//! `opencode serve`, the satellite installing the pinned Baku by itself into its throwaway data
//! folder (`FTLL_INSTALL_TOOLS=1`; the user's home is never touched), the coordinator's gateway
//! added on the commander (BYOK), and a thread of a project whose hub is on.
//!
//! An agent on the gateway is asked to "model a low-poly lighthouse on a rock" with `ftll_3d`.
//! Meanwhile this test watches the thread's scene as the 3D tab does, on a `Stage` lane through
//! the commander. It passes when:
//!
//! 1. Baku installs and the machine reads `baku` and the `3d` capability as available.
//! 2. At least five frames of distinct takes arrive live while the model is built.
//! 3. The `.blend` and the finished render come back as the thread's artifacts.
//!
//! Needs `opencode` 2.x on `PATH`, network access for Baku's release, and
//! `~/.ftll-coord/secrets/e2e-gateway.env`, so it's ignored by default:
//! `cargo test -p ftll-cli --test it e2e_baku -- --ignored --nocapture`. Frames are kept in
//! `FTLL_E2E_KEEP` when it names a folder.

#![cfg(unix)]

use std::collections::BTreeSet;
use std::process::{Command as Process, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::hub::artifact as wire;
use ftll_protocol::hub::{self, Settings};
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Place};
use ftll_protocol::scene::Down;
use ftll_protocol::{
    ApprovalDecision, Command, Event, ItemStatus, Reply, Request, StreamItem, ThreadId, TurnItemBody,
    credential,
};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};

use super::e2e_delegate::command;
use crate::e2e_two_satellites::accounts::{Stopping, gateway, local_auth, log_file};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
/// Baku's install (a 195 MB download) and the satellite's first look.
const INSTALL_WAIT: Duration = Duration::from_secs(600);
/// The model building the lighthouse, a step a call.
const MODEL_WAIT: Duration = Duration::from_secs(1200);

const BRIEF: &str = "Model a low-poly lighthouse on a rock with the ftll_3d tool. \
Start a scene with action `open`. Build it one part at a time, one `run` per part: the rock, the \
tower, its stripes, the lamp room, the roof, then the sea around it, at least five runs in all, \
with simple coloured materials (a Principled BSDF's Base Color). Then `render` it once with preset \
eevee_fast, and `close` the scene with path `lighthouse.blend`. Reply with one line saying what \
you built.";

/// Removes a folder when dropped, panics included.
struct RemoveDir(std::path::PathBuf);

impl Drop for RemoveDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scopeguard_dir(dir: std::path::PathBuf) -> RemoveDir {
    RemoveDir(dir)
}

/// Follows `thread` until a run ends, approving each request once as a person would.
async fn follow(addr: std::net::SocketAddr, auth: &str, thread: &ThreadId) -> String {
    let mut watcher = Client::connect_as(addr, Some(auth.to_owned())).await;
    watcher
        .request(Request::SubscribeThread {
            thread: thread.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    let deadline = Instant::now() + MODEL_WAIT;
    let mut said = String::new();
    let mut started = false;
    let mut approved = BTreeSet::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "the lighthouse turn never finished");
        let mut approvals = Vec::new();
        match watcher.next_item_within(left).await {
            StreamItem::Thread(snapshot) => {
                for item in &snapshot.items {
                    if let TurnItemBody::ApprovalRequest { approval, .. } = &item.body
                        && item.status == ItemStatus::Running
                    {
                        approvals.push(approval.clone());
                    }
                }
                started |= !snapshot.runs.is_empty();
                if started && snapshot.runs.iter().all(|run| run.ended_at.is_some()) {
                    return said;
                }
            }
            StreamItem::Event(record) => match record.event {
                Event::RunStarted { .. } => started = true,
                Event::ItemUpserted { item } => match item.body {
                    TurnItemBody::AssistantMessage { text, .. } => said = text,
                    TurnItemBody::Tool { name, .. } => println!("  tool: {name}"),
                    TurnItemBody::ApprovalRequest { approval, .. } if item.status == ItemStatus::Running => {
                        approvals.push(approval)
                    }
                    _ => {}
                },
                Event::ItemTextAppended { text, .. } => said.push_str(&text),
                Event::RunFinished { outcome, .. } if started => {
                    println!("  run finished: {outcome:?}");
                    return said;
                }
                _ => {}
            },
            _ => {}
        }
        for approval in approvals {
            if approved.insert(approval.clone()) {
                let reply = command(
                    &mut watcher,
                    Command::ApprovalRespond {
                        thread: thread.clone(),
                        approval,
                        decision: ApprovalDecision::Once,
                    },
                )
                .await;
                assert_eq!(reply, Reply::Accepted);
            }
        }
    }
}

/// Watches `thread`'s scene as the 3D tab does, from before it exists until `stop` says so,
/// keeping each take's newest frame. Answers the takes framed, in the order they arrived.
async fn watch(
    addr: std::net::SocketAddr,
    auth: String,
    thread: ThreadId,
    stop: tokio::sync::watch::Receiver<bool>,
    keep: Option<std::path::PathBuf>,
) -> Vec<(u32, Duration)> {
    let began = Instant::now();
    let mut framed: Vec<(u32, Duration)> = Vec::new();
    let mut client = Client::connect_as(addr, Some(auth)).await;
    loop {
        if *stop.borrow() {
            return framed;
        }
        let ticket = match client
            .request(Request::SceneWatch {
                thread: thread.clone(),
            })
            .await
        {
            Ok(Reply::Fleet(ftll_protocol::fleet::Reply::Watching { ticket })) => ticket,
            // No scene yet: the agent hasn't opened one. Ask again shortly.
            _ => {
                let mut stop = stop.clone();
                let _ = tokio::time::timeout(Duration::from_millis(500), stop.changed()).await;
                continue;
            }
        };
        println!("  watching the scene ({} ms in)", began.elapsed().as_millis());
        let lane = client.link().accept_lane(&ticket).await.unwrap();
        let (_up, mut down) = lane.split();
        let mut buffer = Vec::new();
        let mut stop = stop.clone();
        loop {
            tokio::select! {
                chunk = down.recv() => match chunk {
                    Ok(Some(bytes)) => {
                        buffer.extend(bytes);
                        while let Some(message) = Down::take(&mut buffer).unwrap() {
                            match message {
                                Down::Frame(head, png) => {
                                    println!(
                                        "  frame of take {} at {} ms: {} bytes, rendered in {} ms",
                                        head.take,
                                        began.elapsed().as_millis(),
                                        png.len(),
                                        head.render_ms
                                    );
                                    assert_eq!(&png[1..4], b"PNG");
                                    if let Some(keep) = &keep {
                                        std::fs::write(keep.join(format!("take-{:02}.png", head.take)), &png).unwrap();
                                    }
                                    framed.push((head.take, began.elapsed()));
                                }
                                Down::Stage(stage) => {
                                    if let Some(take) = stage.takes.last() {
                                        println!("  take {}: {} ({})", take.n, take.summary, take.tool);
                                    }
                                }
                            }
                        }
                    }
                    // The agent closed the scene: the lane ends with it.
                    Ok(None) | Err(_) => return framed,
                },
                _ = stop.changed() => return framed,
            }
        }
    }
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, Baku's release and the e2e gateway"]
async fn an_agent_models_a_lighthouse_and_the_3d_tab_watches_it_built() {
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
        .args(["satellite", "--port", "0", "--name", "studio", "--commander"])
        .arg(addr.to_string())
        .arg("--data-dir")
        .arg(root.join("studio"))
        .env("RUST_LOG", "info,ftll_satellite::baku=debug")
        .env(KEYCHAIN.0, KEYCHAIN.1)
        // This throwaway satellite installs Baku by itself, into its own data folder.
        .env("FTLL_INSTALL_TOOLS", "1")
        .env_remove("FTLL_BAKU_BIN")
        .stderr(log_file(&root, "studio"));
    let (satellite, _) = spawn(satellite, LISTENING, "studio").expect("the satellite starts");
    let _satellite = Stopping(satellite);
    // Baku's runtime, which a deep temporary data folder puts in /tmp: gone with the test.
    let runtime = ftll_satellite::baku::Home::new(&root.join("studio")).runtime();
    let _runtime = scopeguard_dir(runtime);
    let auth = local_auth(&root.join("commander"));
    let mut client = Client::connect_as(addr, Some(auth.clone())).await;

    // 1. Baku installs by itself, and the machine says so.
    let started = Instant::now();
    loop {
        let Ok(Reply::Machines { machines }) = client.command(Command::Machine(machine::Command::List)).await
        else {
            panic!("machines")
        };
        if machines.iter().any(|m| m.status == MachineStatus::Online) {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(90),
            "the satellite registers"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let installed = loop {
        let fleet = client.request(Request::SubscribeFleet).await;
        assert!(fleet.is_ok(), "the fleet: {fleet:?}");
        let fleet = loop {
            if let StreamItem::Fleet(fleet) = client.next_item_within(Duration::from_secs(30)).await {
                break fleet;
            }
        };
        let host = fleet
            .machines
            .iter()
            .find(|m| m.machine.name == "studio")
            .and_then(|m| m.host.clone())
            .unwrap_or_default();
        let cap = |key: &str| host.capabilities.iter().find(|c| c.key == key).cloned();
        match (cap("3d"), cap("baku")) {
            (Some(three_d), Some(baku)) if three_d.state == ftll_protocol::fleet::CapState::Available => {
                break baku.version.unwrap_or_default();
            }
            (_, Some(baku)) if baku.state == ftll_protocol::fleet::CapState::Failed => {
                panic!("Baku didn't install: {:?}", baku.reason)
            }
            (_, baku) => {
                assert!(started.elapsed() < INSTALL_WAIT, "Baku never installed: {baku:?}");
            }
        }
        client = Client::connect_as(addr, Some(auth.clone())).await;
        tokio::time::sleep(Duration::from_secs(2)).await;
    };
    println!(
        "PASS 1: Baku {installed} installed itself in {} s; 3D is available on studio",
        started.elapsed().as_secs()
    );
    let tools = root.join("studio").join("tools");
    assert!(
        tools.join("bin").join("ba").exists(),
        "Baku went into the data folder"
    );

    // The gateway on the commander, its key on stdin.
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
    let deadline = Instant::now() + Duration::from_secs(60);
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
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let model = format!("e2e-gateway/{}", endpoint.model);

    // A project whose hub is on (artifacts live there), and a thread on studio.
    let folder = root.join("lighthouse");
    std::fs::create_dir_all(&folder).unwrap();
    let Reply::Project { project } = command(
        &mut client,
        Command::Placement(placement::Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
            machine: Some("studio".into()),
            project: None,
        }),
    )
    .await
    else {
        panic!("a project")
    };
    let enable = Command::Hub(hub::Command::Enable {
        project: project.id.clone(),
        goal: Some("Build what the user asks for.".into()),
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
            title: Some("Lighthouse".into()),
            model: Some(model.clone()),
            workspace: Default::default(),
            on: Place::Machine {
                machine: "studio".into(),
            },
        }),
    )
    .await
    else {
        panic!("a thread")
    };
    println!("thread {} on studio, model {model}", thread.id);

    // 2. The 3D tab watches while the agent builds.
    let keep = std::env::var_os("FTLL_E2E_KEEP").map(std::path::PathBuf::from);
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let watcher = tokio::spawn(watch(addr, auth.clone(), thread.id.clone(), stopped, keep));
    command(
        &mut client,
        Command::MessageSend {
            thread: thread.id.clone(),
            text: BRIEF.into(),
            attachments: Vec::new(),
            delivery: Default::default(),
        },
    )
    .await;
    let turn = Instant::now();
    let said = follow(addr, &auth, &thread.id).await;
    println!(
        "the turn took {} s; the agent said: {said}",
        turn.elapsed().as_secs()
    );
    let _ = stop.send(true);
    let framed = watcher.await.unwrap();
    let takes: BTreeSet<u32> = framed.iter().map(|(take, _)| *take).collect();
    println!(
        "frames: {}, of {} distinct takes: {takes:?}",
        framed.len(),
        takes.len()
    );
    assert!(
        takes.len() >= 5,
        "at least five takes framed live while the model was built: {framed:?}"
    );
    println!(
        "PASS 2: {} frames of {} takes arrived live",
        framed.len(),
        takes.len()
    );

    // 3. The .blend and the render are the thread's artifacts.
    assert!(
        folder.join("lighthouse.blend").is_file(),
        "the .blend is in the checkout"
    );
    assert!(
        folder.join("lighthouse.png").is_file(),
        "the render is in the checkout"
    );
    let Ok(Reply::Artifact(wire::Reply::Listing { artifacts, .. })) = client
        .command(Command::Artifact(wire::Command::List {
            project: project.id.clone(),
            archived: false,
        }))
        .await
    else {
        panic!("the project's artifacts")
    };
    let slugs: Vec<&str> = artifacts.iter().map(|a| a.slug.as_str()).collect();
    println!("artifacts: {slugs:?}");
    let model_slug = slugs
        .iter()
        .find(|s| s.starts_with("3d-") && !s.ends_with("-render"));
    let render_slug = slugs
        .iter()
        .find(|s| s.starts_with("3d-") && s.ends_with("-render"));
    assert!(
        model_slug.is_some() && render_slug.is_some(),
        "the .blend and the render: {slugs:?}"
    );
    println!(
        "PASS 3: the .blend ({}) and the render ({}) are the thread's artifacts",
        model_slug.unwrap(),
        render_slug.unwrap()
    );
}
