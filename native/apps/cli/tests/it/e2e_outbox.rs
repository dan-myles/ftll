//! The decision queue end to end (`docs/COMMANDER.md` §7.2, H4 evidence).
//!
//! - [`the_app_answers_a_swarm_question_by_its_recommended_option`]: the real `ftll-desktop`
//!   (`--realtime --script`) against a commander and a scripted satellite in this process. The
//!   swarm's PM calls `ftll_project_hub notify_user`; the app opens the Inbox, picks the
//!   recommended option on the question's card and submits; the PM gets the `outbox_answered`
//!   inbox event, and the app shows the swarm's page. `scripts/e2e/outbox-ui.sh` runs it.
//! - [`a_real_pm_notifies_the_user_and_hears_the_answer`]: `ftll commander` and `ftll satellite`
//!   with `opencode serve` on `opencode/big-pickle` (or `FTLL_E2E_MODEL`): the PM is told to call
//!   `notify_user`; the notice reaches the queue; answered there, the PM is woken with it.
//!   `scripts/e2e/outbox.sh` runs it; on a spent free tier it says "skipped: free tier limit".

#![cfg(unix)]

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command as Process, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::hub::{self, Settings};
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::queue::{self, Answer, Queue};
use ftll_protocol::{Command, Reply, Request, RequestId, RunOutcome, StreamItem, ThreadId, placement};
use ftll_testkit::Client;

use super::e2e_delegate::{Finished, MODEL, Stopping, command, finished, free_tier_spent, local_auth};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const WAIT: Duration = Duration::from_secs(60);

async fn next_queue(client: &mut Client, id: &RequestId) -> Queue {
    loop {
        let (subscription, item) = client.next_stream_within(WAIT).await;
        if &subscription == id
            && let StreamItem::Queue(queue) = item
        {
            return *queue;
        }
    }
}

async fn next_hubs(client: &mut Client, id: &RequestId) -> hub::Hubs {
    loop {
        let (subscription, item) = client.next_stream_within(WAIT).await;
        if &subscription == id
            && let StreamItem::Hub(hubs) = item
        {
            return *hubs;
        }
    }
}

/// Adds `folder` as a project on `machine` and turns its swarm on (waking at once); returns the
/// project's id and its PM thread.
async fn swarm(
    client: &mut Client,
    folder: &Path,
    machine: &str,
    model: Option<String>,
) -> (String, ThreadId) {
    std::fs::create_dir_all(folder).unwrap();
    let Reply::Project { project } = command(
        client,
        Command::Placement(placement::Command::ProjectAdd {
            path: folder.canonicalize().unwrap().to_str().unwrap().into(),
            machine: Some(machine.into()),
            project: None,
        }),
    )
    .await
    else {
        panic!("a project")
    };
    let follow = RequestId("e2e-hubs".into());
    assert_eq!(
        client.request_as(follow.clone(), Request::SubscribeHub).await,
        Ok(Reply::Subscribed)
    );
    for change in [
        hub::Command::Enable {
            project: project.id.clone(),
            goal: Some("Ship the login page".into()),
            machine: None,
        },
        hub::Command::Configure {
            project: project.id.clone(),
            settings: Settings {
                coalesce_ms: Some(0),
                model,
                ..Settings::default()
            },
        },
    ] {
        assert_eq!(command(client, Command::Hub(change)).await, Reply::Accepted);
    }
    loop {
        let hubs = next_hubs(client, &follow).await;
        if let Some(pm) = hubs.get(&project.id).and_then(|h| h.pm.clone()) {
            return (project.id.to_string(), pm);
        }
    }
}

#[test]
#[ignore = "needs ftll-desktop built beside ftll; run scripts/e2e/outbox-ui.sh"]
fn the_app_answers_a_swarm_question_by_its_recommended_option() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let desktop = Path::new(FTLL).with_file_name("ftll-desktop");
    assert!(
        desktop.is_file(),
        "build ftll-desktop first: {}",
        desktop.display()
    );
    let runtime = tokio::runtime::Runtime::new().unwrap();
    // A commander and a scripted satellite in this process: its agents' tool calls reach the
    // commander as OpenCode's would.
    let (commander, addr, daemon, mut client) = runtime.block_on(async {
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
        let deadline = Instant::now() + WAIT;
        loop {
            let Reply::Machines { machines } =
                command(&mut client, Command::Machine(machine::Command::List)).await
            else {
                panic!("machines")
            };
            if machines.iter().any(|m| m.status == MachineStatus::Online) {
                break;
            }
            assert!(Instant::now() < deadline, "sat-1 registers");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        (commander, addr, daemon, client)
    });
    let (project, pm, key) = runtime.block_on(async {
        let (project, pm) = swarm(&mut client, &root.join("app"), "sat-1", None).await;
        let follow = RequestId("e2e-queue".into());
        assert_eq!(
            client.request_as(follow.clone(), Request::SubscribeQueue).await,
            Ok(Reply::Subscribed)
        );
        let arguments = serde_json::json!({
            "action": "notify_user", "title": "Deploy the login page now?",
            "options": ["Deploy now", "Wait for review"], "recommended": 0,
            "decision_card": {
                "context":"The staging build passed.", "why_human":"You approve releases.",
                "links":[{"kind":"source","label":"Staging build"}],
                "options":[{"label":"Deploy now","consequence":"Publish today."},
                    {"label":"Wait for review","consequence":"Leave the current release live."}]
            }
        });
        command(
            &mut client,
            Command::MessageSend {
                thread: pm.clone(),
                text: format!("tool project_hub {arguments}"),
                attachments: Vec::new(),
                delivery: Default::default(),
            },
        )
        .await;
        let key = loop {
            let queue = next_queue(&mut client, &follow).await;
            if let Some(entry) = queue.entries.iter().find(|e| e.key.starts_with("notice:")) {
                break entry.key.clone();
            }
        };
        (project, pm, key)
    });
    println!("the swarm's question waits as {key}");

    // The app's part: the Inbox, the question's row, its recommended option, Submit; then the
    // swarm's page.
    let script = serde_json::json!([
        {"t": 0.5, "key": "rail-inbox", "wait_s": 30},
        {"t": 1.0, "key": format!("queue-{key}"), "wait_s": 20},
        {"t": 1.5, "key": format!("option-{key}-0-0"), "wait_s": 10},
        {"t": 2.0, "key": format!("submit-{key}"), "wait_s": 10},
        {"t": 2.1, "type": "mark", "name": "answered"},
        {"t": 4.0, "key": "rail-threads", "wait_s": 10},
        {"t": 4.5, "key": format!("orchestrator-{project}"), "wait_s": 20},
        {"t": 9.0, "type": "mark", "name": "end"}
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
        .env(ftll_testkit::fleet::KEYCHAIN.0, ftll_testkit::fleet::KEYCHAIN.1)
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
    until_mark("answered");
    until_mark("end");
    let status = app.wait().unwrap();
    assert!(status.success(), "ftll-desktop exited with {status}");

    // The notice was answered with the recommended option, and the PM heard of it once.
    let notices =
        runtime.block_on(commander.read(|core| ftll_commander::hub::outbox::notices(core).unwrap()));
    assert_eq!(notices[0].answer.as_deref(), Some("Deploy now"));
    let wakes: Vec<String> = daemon
        .backend
        .sent
        .lock()
        .unwrap()
        .iter()
        .filter(|text| text.starts_with("<ftll-wake") && text.contains("outbox_answered"))
        .cloned()
        .collect();
    assert_eq!(wakes.len(), 1, "{wakes:?}");
    println!("the PM's inbox event:\n{}", wakes[0]);
    assert!(wakes[0].contains("Deploy now"));
    let tree = std::fs::read_to_string(out.join("tree.json")).unwrap();
    assert!(tree.contains("hub-overview"), "the swarm's page is on screen");
    println!("final snapshot: {}", out.join("final.png").display());
    if let Ok(keep) = std::env::var("FTLL_KEEP_UI_RUN") {
        std::fs::create_dir_all(&keep).unwrap();
        for file in ["final.png", "tree.json"] {
            std::fs::copy(out.join(file), Path::new(&keep).join(file)).unwrap();
        }
    }
    let _ = pm;
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn a_real_pm_notifies_the_user_and_hears_the_answer() {
    let model = std::env::var("FTLL_E2E_MODEL").unwrap_or_else(|_| MODEL.into());
    let root = tempfile::tempdir().unwrap();
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.path().join("commander"))
        .env(
            "RUST_LOG",
            "warn,ftll_commander::hub=info,ftll_commander::queue=info",
        );
    let (commander, addr) = ftll_testkit::fleet::spawn(
        commander,
        ftll_testkit::fleet::COMMANDER_LISTENING,
        "ftll commander",
    )
    .unwrap();
    let _commander = Stopping(commander);
    let mut satellite = Process::new(FTLL);
    satellite
        .args(["satellite", "--port", "0", "--name", "sat-1", "--commander"])
        .arg(addr.to_string())
        .arg("--data-dir")
        .arg(root.path().join("sat-1"))
        .env("RUST_LOG", "warn");
    let (satellite, _) = ftll_testkit::fleet::spawn(satellite, ftll_testkit::fleet::LISTENING, "sat-1")
        .expect("the satellite");
    let _satellite = Stopping(satellite);
    let auth = local_auth(&root.path().join("commander"));
    let mut client = Client::connect_as(addr, Some(auth.clone())).await;
    let deadline = Instant::now() + WAIT;
    loop {
        let Reply::Machines { machines } =
            command(&mut client, Command::Machine(machine::Command::List)).await
        else {
            panic!("machines")
        };
        if machines.iter().any(|m| m.status == MachineStatus::Online) {
            break;
        }
        assert!(Instant::now() < deadline, "the satellite registers");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let (_, pm) = swarm(
        &mut client,
        &root.path().join("app"),
        "sat-1",
        Some(model.clone()),
    )
    .await;
    println!("commander {addr}: swarm PM {pm} on sat-1; model {model}");
    let follow = RequestId("queue".into());
    assert_eq!(
        client.request_as(follow.clone(), Request::SubscribeQueue).await,
        Ok(Reply::Subscribed)
    );
    command(
        &mut client,
        Command::MessageSend {
            thread: pm.clone(),
            text: "Call the ftll_project_hub tool once with action \"notify_user\", level \"attention\", \
                   title \"Ship the login page today?\", options [\"Ship today\", \"Wait a day\"] and \
                   recommended 0. Include a complete decision_card with consequences and a source link. Then reply with exactly: sent"
                .into(),
            attachments: Vec::new(),
            delivery: Default::default(),
        },
    )
    .await;
    let Finished { outcome, said, .. } = finished(addr, &auth, &pm).await;
    println!("PM: run.finished {outcome:?}, said {said:?}");
    if free_tier_spent(&outcome) {
        println!("skipped: free tier limit ({outcome:?})");
        return;
    }
    assert_eq!(outcome, RunOutcome::Completed);
    let entry = loop {
        let queue = next_queue(&mut client, &follow).await;
        if let Some(entry) = queue.entries.into_iter().find(|e| e.key.starts_with("notice:")) {
            break entry;
        }
    };
    println!(
        "queue: {} \"{}\" options {:?} recommended {:?}",
        entry.key, entry.title, entry.options, entry.recommended
    );
    let pick = entry.options[entry.recommended.unwrap_or(0) as usize].clone();
    let answer = Command::Queue(queue::Command::Answer {
        entry: entry.key.clone(),
        answer: Answer::Text { text: pick.clone() },
    });
    assert_eq!(command(&mut client, answer).await, Reply::Accepted);
    // The answer wakes the PM: a wake carrying the inbox event reaches it.
    let hubs_id = RequestId("hubs-after".into());
    assert_eq!(
        client.request_as(hubs_id.clone(), Request::SubscribeHub).await,
        Ok(Reply::Subscribed)
    );
    let wake = loop {
        let hubs = next_hubs(&mut client, &hubs_id).await;
        let found = hubs.hubs[0].wakes.iter().find(|w| {
            w.summaries.iter().any(|s| s.contains("answered") && s.contains(&pick))
                // Taken by the PM; its turn may go on to ask for approvals nobody here answers.
                && w.state != hub::WakeState::Sending
        });
        if let Some(wake) = found {
            break wake.clone();
        }
    };
    println!("the PM was woken: {:?} {:?}", wake.state, wake.summaries);
    println!("outbox: ok");
}
