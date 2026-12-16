//! Named swarms (captains) end to end (`docs/COMMANDER.md` §7.2, H7 evidence).
//!
//! - [`the_app_creates_a_named_swarm_from_its_projects_menu`]: the real `ftll-desktop`
//!   (`--realtime --script`) against a commander and a scripted satellite in this process. From
//!   the project's menu, New swarm, a name typed, its agents put on sat-1, Create: the commander
//!   has the swarm with those settings, its chat is made on sat-1, and the app shows its page.
//!   `scripts/e2e/captain-ui.sh` runs it.
//! - [`a_real_named_swarm_starts_a_thread_and_reports_what_it_said`]: `ftll commander` and one
//!   `ftll satellite --commander` with its own `opencode serve`. A named swarm is told to start one
//!   thread with the brief "Reply with exactly: pong", wait for it and report; the thread says
//!   `pong` and the swarm reports it. Then the sessions are read back from `opencode serve`: the
//!   swarm's carries the planner profile (edits and the shell denied), its thread's carries
//!   `CREW.md`. The model is the user's gateway through BYOK when
//!   `~/.ftll-coord/secrets/e2e-gateway.env` is there (key on stdin, never printed or stored),
//!   else `FTLL_E2E_MODEL` or `opencode/big-pickle`. `scripts/e2e/captain.sh` runs it.

#![cfg(unix)]

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command as Process, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::captain::{self as wire, CaptainId, RunsOn};
use ftll_protocol::hub::project::PLANNER_LINE;
use ftll_protocol::hub::{Hubs, Settings};
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::{Command, Reply, Request, RequestId, RunOutcome, StreamItem, ThreadId, placement};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};
use serde_json::Value;

use super::e2e_delegate::{Finished, MODEL, Stopping, command, finished, free_tier_spent, local_auth};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const WAIT: Duration = Duration::from_secs(60);
const CREW_RULE: &str = "Answer in as few words as the brief asks for.";

async fn next_hubs(client: &mut Client, id: &RequestId) -> Hubs {
    loop {
        let (subscription, item) = client.next_stream_within(WAIT).await;
        if &subscription == id
            && let StreamItem::Hub(hubs) = item
        {
            return *hubs;
        }
    }
}

pub(super) async fn online(client: &mut Client) {
    let deadline = Instant::now() + WAIT;
    loop {
        let Ok(Reply::Machines { machines }) = client.command(Command::Machine(machine::Command::List)).await
        else {
            panic!("machines")
        };
        if machines.iter().any(|m| m.status == MachineStatus::Online) {
            return;
        }
        assert!(Instant::now() < deadline, "the satellite registers");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

pub(super) async fn project(client: &mut Client, folder: &Path) -> ftll_protocol::Project {
    std::fs::create_dir_all(folder).unwrap();
    let Reply::Project { project } = command(
        client,
        Command::Placement(placement::Command::ProjectAdd {
            path: folder.canonicalize().unwrap().to_str().unwrap().into(),
            machine: Some("sat-1".into()),
            project: None,
        }),
    )
    .await
    else {
        panic!("a project")
    };
    project
}

#[test]
#[ignore = "needs ftll-desktop built beside ftll; run scripts/e2e/captain-ui.sh"]
fn the_app_creates_a_named_swarm_from_its_projects_menu() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let desktop = Path::new(FTLL).with_file_name("ftll-desktop");
    assert!(
        desktop.is_file(),
        "build ftll-desktop first: {}",
        desktop.display()
    );
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (commander, addr, _daemon, mut client, project) = runtime.block_on(async {
        let commander = ftll_commander::Commander::open_with(&root.join("commander"), "hq", None)
            .await
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn({
            let commander = commander.clone();
            async move {
                let _ = commander.serve(listener).await;
            }
        });
        std::fs::create_dir_all(root.join("sat-1")).unwrap();
        let mut daemon = ftll_testkit::Daemon::start(&root.join("sat-1")).await;
        let auth = commander.trust().local_credential();
        daemon.dial_commander(
            "sat-1",
            ftll_satellite::uplink::Target {
                addr: addr.to_string(),
                pin: None,
                auth: Some(auth.clone()),
                iroh: None,
            },
            Duration::from_millis(50),
        );
        let mut client = Client::connect_as(addr, Some(auth)).await;
        online(&mut client).await;
        let project = project(&mut client, &root.join("app")).await;
        (commander, addr, daemon, client, project)
    });
    let id = project.id.clone();
    let script = serde_json::json!([
        {"t": 0.5, "key": format!("project-menu-{id}"), "wait_s": 30},
        {"t": 1.0, "key": "menu-project-named", "wait_s": 10},
        {"t": 1.5, "key": "named-swarm-name", "wait_s": 10},
        {"t": 1.7, "paste": "Triage"},
        {"t": 2.0, "key": "named-swarm-runs-sat-1", "wait_s": 10},
        {"t": 2.5, "key": "named-swarm-create", "wait_s": 10},
        {"t": 2.6, "type": "mark", "name": "created"},
        {"t": 3.0, "type": "move", "key": "named-agents", "wait_s": 30},
        {"t": 6.0, "type": "mark", "name": "end"}
    ]);
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("script.json"), script.to_string()).unwrap();
    let mut app = Process::new(&desktop)
        .args(["--realtime", "--script"])
        .arg(out.join("script.json"))
        .arg("--tree")
        .arg(out.join("tree.json"))
        .arg("--snap")
        .arg(out.join("final.png"))
        .args(["--size", "1440x900", "--at", "mark:end"])
        .env("FTLL_PORT", addr.port().to_string())
        .env("FTLL_DATA_DIR", root)
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(app.stdout.take().unwrap()).lines();
    let mut until_mark = |name: &str| loop {
        let line = lines.next().expect("the app exited early").unwrap();
        if line.starts_with(&format!("rune-mark {name} ")) {
            println!("{line}");
            return;
        }
    };
    until_mark("created");
    until_mark("end");
    let status = app.wait().unwrap();
    assert!(status.success(), "ftll-desktop exited with {status}");

    // The commander has it, as the sheet said, with its chat on sat-1.
    let hubs = runtime.block_on(async {
        let follow = RequestId("e2e-captains".into());
        assert_eq!(
            client.request_as(follow.clone(), Request::SubscribeHub).await,
            Ok(Reply::Subscribed)
        );
        loop {
            let hubs = next_hubs(&mut client, &follow).await;
            if hubs.captains.iter().any(|c| c.thread.is_some()) {
                break hubs;
            }
        }
    });
    let made = &hubs.captains[0];
    println!(
        "named swarm {} \"{}\": chat {:?} on {:?}, agents on {:?}",
        made.id, made.name, made.thread, made.machine, made.runs_on
    );
    assert_eq!(made.name, "Triage");
    assert_eq!(made.project, project.id);
    assert_eq!(
        made.runs_on,
        RunsOn::Machines {
            machines: vec!["sat-1".into()]
        }
    );
    assert_eq!(made.machine.as_ref().map(|m| m.as_str()), Some("sat-1"));
    let tree = std::fs::read_to_string(out.join("tree.json")).unwrap();
    assert!(tree.contains("named-agents"), "its page is on screen");
    println!("final snapshot: {}", out.join("final.png").display());
    if let Ok(keep) = std::env::var("FTLL_KEEP_UI_RUN") {
        std::fs::create_dir_all(&keep).unwrap();
        for file in ["final.png", "tree.json"] {
            std::fs::copy(out.join(file), Path::new(&keep).join(file)).unwrap();
        }
    }
    drop(commander);
}

/// A wrapper around `opencode` that appends its password and arguments to `record` first.
pub(super) fn wrapper(dir: &Path, record: &Path) -> std::path::PathBuf {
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

/// Adds the user's gateway on the commander, key on stdin, and waits until the satellite took it.
pub(super) async fn add_gateway(
    client: &mut Client,
    addr: std::net::SocketAddr,
    data: &Path,
    gateway: (String, String, String),
) -> String {
    let (base_url, model, key) = gateway;
    let mut add = Process::new(FTLL)
        .args(["accounts", "--port", &addr.port().to_string(), "--data-dir"])
        .arg(data)
        .args([
            "add-endpoint",
            "E2E gateway",
            "--base-url",
            &base_url,
            "--models",
            &model,
        ])
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        add.stdin.take().unwrap().write_all(key.as_bytes()).unwrap();
    }
    let output = add.wait_with_output().unwrap();
    assert!(output.status.success(), "ftll accounts add-endpoint failed");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let Ok(Reply::Account(ftll_protocol::credential::Reply::Accounts { accounts })) = client
            .command(Command::Account(ftll_protocol::credential::Command::List))
            .await
        else {
            panic!("accounts")
        };
        if !accounts.is_empty()
            && accounts.iter().all(|a| {
                a.machines
                    .iter()
                    .all(|m| m.applied == ftll_protocol::credential::Applied::Applied)
            })
        {
            break;
        }
        assert!(Instant::now() < deadline, "the satellite never took the endpoint");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    format!("e2e-gateway/{model}")
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn a_real_named_swarm_starts_a_thread_and_reports_what_it_said() {
    let explicit = std::env::var("FTLL_E2E_MODEL").ok();
    let gateway = if explicit.is_none() {
        super::e2e_board::gateway()
    } else {
        None
    };
    let root = tempfile::tempdir().unwrap();
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.path().join("commander"))
        .env("RUST_LOG", "warn")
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
    online(&mut client).await;
    let model = match (&explicit, gateway) {
        (Some(model), _) => model.clone(),
        (None, Some(gateway)) => {
            let model = add_gateway(&mut client, addr, &root.path().join("commander"), gateway).await;
            println!("model: the user's gateway through BYOK ({model})");
            model
        }
        (None, None) => MODEL.to_owned(),
    };
    let project = project(&mut client, &root.path().join("app")).await;
    let follow = RequestId("captains".into());
    assert_eq!(
        client.request_as(follow.clone(), Request::SubscribeHub).await,
        Ok(Reply::Subscribed)
    );
    let id = CaptainId("pong-check".into());
    let create = Command::Captain(wire::Command::Create {
        repositories: Vec::new(),
        captain: id.clone(),
        project: project.id.clone(),
        name: "Pong check".into(),
        settings: Box::new(Settings {
            goal: Some("Check that agents answer.".into()),
            model: Some(model.clone()),
            ..Settings::default()
        }),
        runs_on: RunsOn::Machines {
            machines: vec!["sat-1".into()],
        },
    });
    assert_eq!(command(&mut client, create).await, Reply::Accepted);
    let write = Command::Captain(wire::Command::DriveWrite {
        captain: id.clone(),
        path: "CREW.md".into(),
        text: CREW_RULE.into(),
        expected_revision: 0,
    });
    assert!(matches!(
        command(&mut client, write).await,
        Reply::Captain(wire::Reply::Written { revision: 1, .. })
    ));
    let lead: ThreadId = loop {
        let hubs = next_hubs(&mut client, &follow).await;
        if let Some(thread) = hubs.captain(&id).and_then(|c| c.thread.clone()) {
            break thread;
        }
    };
    println!("commander {addr}: named swarm {id}, its chat {lead} on sat-1, model {model}");
    command(
        &mut client,
        Command::MessageSend {
            thread: lead.clone(),
            text: "Use the tool ftll_thread: call it with action `launch` and brief `Reply with exactly: pong`. \
                   Then call ftll_thread with action `wait` and that thread's id. Then reply with exactly the word \
                   that thread said, and nothing else."
                .into(),
            attachments: Vec::new(),
            delivery: Default::default(),
        },
    )
    .await;
    let started = Instant::now();
    let Finished { outcome, said, .. } = finished(addr, &auth, &lead).await;
    println!(
        "named swarm: run.finished {outcome:?} after {}ms, said {said:?}",
        started.elapsed().as_millis()
    );
    if free_tier_spent(&outcome) {
        println!("skipped: free tier limit ({outcome:?})");
        return;
    }
    assert_eq!(outcome, RunOutcome::Completed);
    let crew = loop {
        let hubs = next_hubs(&mut client, &follow).await;
        if let Some(captain) = hubs.captain(&id).filter(|c| !c.crew.is_empty()) {
            break captain.crew.clone();
        }
    };
    assert_eq!(crew.len(), 1, "{crew:?}");
    let thread = crew[0].thread.clone();
    let Finished {
        outcome: its_outcome,
        said: it_said,
        ..
    } = finished(addr, &auth, &thread).await;
    println!(
        "its thread {thread} \"{}\" on {:?}: {its_outcome:?}, said {it_said:?}",
        crew[0].title, crew[0].machine
    );
    assert_eq!(crew[0].machine.as_ref().map(|m| m.as_str()), Some("sat-1"));
    assert_eq!(it_said.trim().trim_end_matches('.').to_lowercase(), "pong");
    assert!(
        said.to_lowercase().contains("pong"),
        "the swarm reports it: {said:?}"
    );

    // The sessions, read back from opencode serve itself.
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
    let (mut planner, mut crew_entry) = (None, None);
    for session in &ids {
        let entries: Value = get(format!(
            "/api/experimental/session/{session}/instructions/entries"
        ))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
        let Some(entry) = entries["data"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|e| e["key"] == "ftll-project")
            .and_then(|e| e["value"].as_str())
            .map(str::to_owned)
        else {
            continue;
        };
        if entry.contains(PLANNER_LINE) {
            planner = Some(session.clone());
        } else if entry.contains(CREW_RULE) {
            crew_entry = Some(entry);
        }
    }
    let crew_entry = crew_entry.expect("its thread's session carries CREW.md");
    println!("its thread's instruction entry:\n{crew_entry}");
    let planner = planner.expect("the swarm's session carries the planner line");
    let info: Value = get(format!("/api/session/{planner}"))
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
        "the swarm's session rules deny shell: {}, edit: {}",
        denied("shell"),
        denied("edit")
    );
    assert!(denied("shell") && denied("edit"), "{rules}");
    println!("captain: ok");
}
