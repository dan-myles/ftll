//! Agents' visuals (V1) on a real fleet: an `ftll commander` and an `ftll satellite --commander`
//! with its own `opencode serve`, the coordinator's gateway added once on the commander (BYOK,
//! K1), and a thread on its model asked for a small chart. The agent posts it with `ftll_visual`
//! over the satellite's real `ftll` MCP server; the transcript item is checked, and the commander
//! renders it in both themes as the app would ask.
//!
//! Needs `opencode` 2.x on `PATH` and `~/.ftll-coord/secrets/e2e-gateway.env` (see
//! `e2e_two_satellites::accounts`), so it's ignored by default:
//! `FTLL_E2E_OUT=<dir> cargo test -p ftll-cli --test it e2e_visual -- --ignored --nocapture`.
//! With `FTLL_E2E_OUT`, the renders and the agent's call are written there.

#![cfg(unix)]

use std::process::{Command as Process, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::credential;
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Place};
use ftll_protocol::visual::{self, Source};
use ftll_protocol::{Command, Event, ItemStatus, Reply, Request, RunOutcome, StreamItem, TurnItemBody};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};

use crate::e2e_two_satellites::accounts::{Stopping, gateway, local_auth, log_file};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const MODEL_WAIT: Duration = Duration::from_secs(300);
const PROMPT: &str = "Use the ftll_visual tool (action \"chart\") to show me a bar chart of how long these \
crates take to build: stylo 54 s, ftll-ui 36 s, rune 27 s, iroh 14 s. Then reply with one short sentence.";

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH and the e2e gateway"]
async fn an_agent_on_the_gateway_posts_a_chart_with_ftll_visual() {
    let Some(endpoint) = gateway() else {
        println!("no gateway file: the gateway run is owed (a stand-in can't call tools)");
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
    let output = add.wait_with_output().unwrap();
    assert!(output.status.success(), "ftll accounts add-endpoint failed");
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

    let folder = root.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let Ok(Reply::Project { project }) = client
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
            machine: Some("sat-a".into()),
            project: None,
        }))
        .await
    else {
        panic!("a project")
    };
    let model = format!("e2e-gateway/{}", endpoint.model);
    let Ok(Reply::Thread { thread }) = client
        .command(Command::Placement(placement::Command::ThreadCreate {
            project: project.id.clone(),
            title: None,
            model: Some(model.clone()),
            workspace: Default::default(),
            on: Place::Machine {
                machine: "sat-a".into(),
            },
        }))
        .await
    else {
        panic!("a thread")
    };
    let mut watcher = Client::connect_as(addr, Some(auth)).await;
    watcher
        .request(Request::SubscribeThread {
            thread: thread.id.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: PROMPT.into(),
            attachments: Default::default(),
            delivery: Default::default(),
        })
        .await
        .unwrap();
    let asked = Instant::now();
    let mut posted: Option<(Source, String)> = None;
    let mut tools = Vec::new();
    let outcome = loop {
        let StreamItem::Event(record) = watcher.next_item_within(MODEL_WAIT).await else {
            continue;
        };
        match record.event {
            Event::ItemUpserted { item } => {
                if let TurnItemBody::Tool {
                    name, input, output, ..
                } = &item.body
                    && item.status != ItemStatus::Running
                {
                    tools.push(format!("{name} {:?}", item.status));
                    if let Some(source) = Source::of_tool(name, input) {
                        assert_eq!(item.status, ItemStatus::Completed, "the call failed: {output:?}");
                        posted = Some((source, output.clone().unwrap_or_default()));
                    }
                }
            }
            Event::RunFinished { outcome, .. } => break outcome,
            _ => {}
        }
    };
    println!(
        "sat-a, {model}: run.finished {outcome:?} after {} ms; tool calls {tools:?}",
        asked.elapsed().as_millis()
    );
    assert_eq!(outcome, RunOutcome::Completed);
    let (source, result) = posted.expect("the agent posted a visual with ftll_visual");
    println!("ftll_visual answered the agent: {result}");
    println!("the agent's call: {}", serde_json::to_string(&source).unwrap());
    if let Source::Chart { spec, .. } = &source {
        ftll_chart::Spec::checked(spec).expect("a chart FTLL draws");
    }

    // The commander renders it as the app asks, in both themes.
    let out = std::env::var_os("FTLL_E2E_OUT").map(std::path::PathBuf::from);
    if let Some(out) = &out {
        std::fs::create_dir_all(out).unwrap();
        std::fs::write(
            out.join("e2e-visual.json"),
            serde_json::to_vec_pretty(&source).unwrap(),
        )
        .unwrap();
    }
    for dark in [true, false] {
        let started = Instant::now();
        let reply = client
            .command(Command::Visual(visual::Command::Render {
                retry: false,
                source: source.clone(),
                dark,
                width: 680,
            }))
            .await;
        let Ok(Reply::Visual(visual::Reply::Rendered {
            blob, width, height, ..
        })) = reply
        else {
            panic!("a render, got {reply:?}")
        };
        println!(
            "visual.render {}: {width}x{height} in {} ms",
            if dark { "dark" } else { "light" },
            started.elapsed().as_millis()
        );
        let png = std::fs::read(root.join("commander/blobs").join(blob.as_str())).unwrap();
        assert_eq!(&png[1..4], b"PNG");
        if let Some(out) = &out {
            let name = format!("e2e-visual-{}.png", if dark { "dark" } else { "light" });
            std::fs::write(out.join(name), png).unwrap();
        }
    }
}
