//! `/clear` and forks against a real model (thread extras, U4): an `ftll commander` and one
//! `ftll satellite --commander` with its own `opencode serve`, on the coordinator's gateway added
//! with `ftll accounts add-endpoint` (its key on stdin, never printed). The agent forgets what came
//! before a `/clear`; a fork from before it is refused; a fork from after it remembers what was
//! said there, and links back.
//!
//! Needs `opencode` 2.x on `PATH` and the gateway file (see `accounts.rs`), so it's ignored:
//! `cargo test -p ftll-cli --test it e2e_two_satellites::extras -- --ignored --nocapture`.

#![cfg(unix)]

use std::process::{Command as Process, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, Event, Reply, Request, RunOutcome, StreamItem, ThreadId, TurnItemBody};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};

use super::accounts::{Stopping, gateway, local_auth, log_file};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const MODEL_WAIT: Duration = Duration::from_secs(240);

/// Sends `text` and returns the reply once its run ends.
async fn converse(addr: std::net::SocketAddr, auth: &str, thread: &ThreadId, text: &str) -> String {
    let mut watcher = Client::connect_as(addr, Some(auth.to_owned())).await;
    watcher
        .request(Request::SubscribeThread {
            thread: thread.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    let mut client = Client::connect_as(addr, Some(auth.to_owned())).await;
    client
        .command(Command::MessageSend {
            thread: thread.clone(),
            text: text.into(),
            attachments: Default::default(),
            delivery: Default::default(),
        })
        .await
        .unwrap();
    let mut reply = String::new();
    loop {
        let StreamItem::Event(record) = watcher.next_item_within(MODEL_WAIT).await else {
            continue;
        };
        match record.event {
            Event::ItemUpserted { item } => {
                if let TurnItemBody::AssistantMessage {
                    text,
                    streaming: false,
                } = item.body
                {
                    reply.push_str(&text);
                }
            }
            Event::RunFinished { outcome, .. } => {
                assert_eq!(outcome, RunOutcome::Completed, "the reply to {text:?}");
                return reply;
            }
            _ => {}
        }
    }
}

/// The thread's items as its snapshot gives them.
async fn items(addr: std::net::SocketAddr, auth: &str, thread: &ThreadId) -> Vec<ftll_protocol::TurnItem> {
    let mut reader = Client::connect_as(addr, Some(auth.to_owned())).await;
    reader
        .request(Request::SubscribeThread {
            thread: thread.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    match reader.next_item_within(MODEL_WAIT).await {
        StreamItem::Thread(snapshot) => snapshot.items,
        other => panic!("a snapshot, not {other:?}"),
    }
}

fn reply_saying(items: &[ftll_protocol::TurnItem], word: &str) -> ftll_protocol::TurnItemId {
    items
        .iter()
        .rev()
        .find(|i| {
            matches!(&i.body, TurnItemBody::AssistantMessage { text, .. } if text.to_lowercase().contains(word))
        })
        .or_else(|| {
            items
                .iter()
                .rev()
                .find(|i| matches!(i.body, TurnItemBody::AssistantMessage { .. }))
        })
        .unwrap()
        .id
        .clone()
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH and the coordinator's gateway"]
async fn clear_forgets_and_a_fork_from_after_it_remembers_on_a_real_model() {
    let Some(endpoint) = gateway() else {
        println!("no gateway file: the real-model run is owed");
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
        .args(["satellite", "--port", "0", "--name", "sat", "--commander"])
        .arg(addr.to_string())
        .arg("--data-dir")
        .arg(root.join("sat"))
        .env("RUST_LOG", "info")
        .env(KEYCHAIN.0, KEYCHAIN.1)
        .stderr(log_file(&root, "sat"));
    let (satellite, _) = spawn(satellite, LISTENING, "sat").expect("the satellite starts");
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

    // The gateway, added once on the commander, the key on stdin.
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
        let Ok(Reply::Account(ftll_protocol::credential::Reply::Accounts { accounts })) = client
            .command(Command::Account(ftll_protocol::credential::Command::List))
            .await
        else {
            panic!("accounts")
        };
        if accounts.iter().all(|a| {
            a.machines
                .iter()
                .all(|m| m.applied == ftll_protocol::credential::Applied::Applied)
        }) && !accounts.is_empty()
        {
            break;
        }
        assert!(Instant::now() < deadline, "the satellite takes the account");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let folder = root.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    let Ok(Reply::Project { project }) = client
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
            machine: Some("sat".into()),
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
                machine: "sat".into(),
            },
        }))
        .await
    else {
        panic!("a thread")
    };

    let said = converse(
        addr,
        &auth,
        &thread.id,
        "Remember this code word: PELICAN. Reply with OK and nothing else.",
    )
    .await;
    println!("{model}, before /clear: {said:?}");
    assert_eq!(
        client
            .command(Command::ThreadClear {
                thread: thread.id.clone(),
            })
            .await,
        Ok(Reply::Accepted)
    );
    let forgot = converse(
        addr,
        &auth,
        &thread.id,
        "What code word were you told to remember? If you were told none, reply NONE and nothing else.",
    )
    .await;
    println!("after /clear: {forgot:?}");
    assert!(!forgot.to_lowercase().contains("pelican"), "{forgot:?}");

    // A fork from before the clear is refused; one from after it remembers what was said there.
    let before = items(addr, &auth, &thread.id).await;
    let refused = client
        .command(Command::ThreadFork {
            thread: thread.id.clone(),
            item: Some(reply_saying(&before, "ok")),
        })
        .await
        .unwrap_err();
    println!("a fork from before the clear: {}", refused.message);
    assert!(refused.message.contains("cleared"), "{}", refused.message);
    let heron = converse(
        addr,
        &auth,
        &thread.id,
        "Remember this new code word: HERON. Reply with OK and nothing else.",
    )
    .await;
    println!("after the clear, told HERON: {heron:?}");
    let after = items(addr, &auth, &thread.id).await;
    let Ok(Reply::Thread { thread: fork }) = client
        .command(Command::ThreadFork {
            thread: thread.id.clone(),
            item: Some(reply_saying(&after, "ok")),
        })
        .await
    else {
        panic!("the fork")
    };
    assert_eq!(fork.forked_from.as_ref().map(|o| &o.thread), Some(&thread.id));
    let remembered = converse(
        addr,
        &auth,
        &fork.id,
        "What is the code word you were told to remember? One word, nothing else.",
    )
    .await;
    println!("the fork from after the clear: {remembered:?}");
    assert!(remembered.to_lowercase().contains("heron"), "{remembered:?}");
    assert!(!remembered.to_lowercase().contains("pelican"), "{remembered:?}");

    // A side chat takes the whole current session and sends its question only there.
    let Ok(Reply::Thread { thread: side }) = client
        .command(Command::ThreadSideChat {
            thread: thread.id.clone(),
        })
        .await
    else {
        panic!("side chat")
    };
    assert!(
        side.forked_from
            .as_ref()
            .is_some_and(|o| o.side_chat && o.thread == thread.id)
    );
    let side_answer = converse(
        addr,
        &auth,
        &side.id,
        "Repeat our latest code word. One word only.",
    )
    .await;
    println!("side chat: {side_answer:?}");
    assert!(side_answer.to_lowercase().contains("heron"), "{side_answer:?}");
    assert_eq!(items(addr, &auth, &thread.id).await.len(), after.len());

    // External history belongs to the transcript. Import must never make it a
    // system instruction or a first prompt to the agent.
    let Ok(Reply::Thread { thread: imported }) = client
        .command(Command::ThreadImport {
            repositories: None,
            project: project.id,
            model: Some(model),
            messages: vec![ftll_protocol::transcript::Message {
                role: ftll_protocol::transcript::Role::User,
                text: "Remember the code word STARLING.".into(),
            }],
        })
        .await
    else {
        panic!("import")
    };
    let answer = converse(
        addr,
        &auth,
        &imported.id,
        "What code word was I asking you to remember? Reply NONE if you weren't told one.",
    )
    .await;
    println!("fresh session after import: {answer:?}");
    assert!(!answer.to_lowercase().contains("starling"), "{answer:?}");

    // Moving between projects starts a session with the destination's trust. The
    // previous turns remain visible in FTLL, above the new session boundary.
    let other = root.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let Ok(Reply::Project { project }) = client
        .command(Command::Placement(placement::Command::ProjectAdd {
            path: other.to_str().unwrap().into(),
            machine: Some("sat".into()),
            project: None,
        }))
        .await
    else {
        panic!("destination project")
    };
    let Ok(Reply::Thread { thread: moved }) = client
        .command(Command::ThreadMoveProject {
            model: thread.model.clone(),
            thread: thread.id.clone(),
            project: project.id.clone(),
            machine: thread.machine.clone(),
        })
        .await
    else {
        panic!("move to project")
    };
    assert_ne!(moved.id, thread.id);
    assert_eq!(moved.project, project.id);
    let history = items(addr, &auth, &moved.id).await;
    assert_eq!(history.len(), after.len() + 1);
    let answer = converse(
        addr,
        &auth,
        &moved.id,
        "Without using tools, what was the last code word? Reply NONE if you weren't told one.",
    )
    .await;
    println!("fresh session after moving projects: {answer:?}");
    assert!(!answer.to_lowercase().contains("heron"), "{answer:?}");
}
