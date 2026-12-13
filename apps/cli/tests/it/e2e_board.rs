//! The Board for real (`docs/COMMANDER.md` §7.2, H3 evidence): `ftll commander` and one
//! `ftll satellite --commander` with its own `opencode serve`. A person puts a task on the
//! project's Board; a worker thread on `opencode/big-pickle` is told to claim it with
//! `ftll_project_board` and send it to review on a branch and commit; the app, following
//! `subscribe_board`, sees the task in review with that branch and head, and its lease gone.
//!
//! The model: `FTLL_E2E_MODEL` when set; else the user's gateway (BYOK, K1) when
//! `~/.ftll-coord/secrets/e2e-gateway.env` is there, added on the commander with
//! `ftll accounts add-endpoint` and its key on stdin, never printed or stored; else
//! `opencode/big-pickle`, which says "skipped: free tier limit" instead of failing when OpenCode's
//! free tier is spent. `FTLL_E2E_BIG_PICKLE=1` skips the gateway. Ignored by default:
//! `scripts/e2e/board.sh`, or `cargo test -p ftll-cli --test it e2e_board:: -- --ignored --nocapture`.

#![cfg(unix)]

use std::process::{Command as Process, Stdio};
use std::time::{Duration, Instant};

use ftll_protocol::hub::board::{self, BoardPage, BoardView, TaskStatus};
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, Reply, Request, RequestId, RunOutcome, StreamItem};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};

use super::e2e_delegate::{Finished, MODEL, Stopping, command, finished, free_tier_spent, local_auth};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const PROMPT: &str = "Use the tool `ftll_project_board`. First call it with action `claim_task` and task `#1`. \
Then call it with action `complete_task`, task `#1`, branch `feat/hello` and head `abc1234`. Then reply with \
exactly: done";

/// The user's gateway: its base URL, model and key (from its key command). Nothing of it is
/// printed.
pub(super) fn gateway() -> Option<(String, String, String)> {
    if std::env::var_os("FTLL_E2E_BIG_PICKLE").is_some() {
        return None;
    }
    let file =
        std::path::PathBuf::from(std::env::var_os("HOME")?).join(".ftll-coord/secrets/e2e-gateway.env");
    let text = std::fs::read_to_string(file).ok()?;
    let mut values = std::collections::BTreeMap::new();
    for line in text.lines().filter(|l| !l.trim_start().starts_with('#')) {
        if let Some((name, value)) = line.trim().trim_start_matches("export ").split_once('=') {
            values.insert(
                name.trim().to_owned(),
                value.trim().trim_matches('"').trim_matches('\'').to_owned(),
            );
        }
    }
    let output = Process::new("sh")
        .args(["-c", values.get("API_KEY_CMD")?])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let key = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    if !output.status.success() || key.is_empty() {
        return None;
    }
    Some((
        values.get("BASE_URL")?.trim_end_matches('/').to_owned(),
        values.get("MODEL")?.clone(),
        key,
    ))
}

/// The user's gateway as a BYOK endpoint on the commander at `addr` (its key on stdin), once
/// every machine took it: the model to run on, `e2e-gateway/<model>`.
pub(super) async fn add_gateway(
    addr: std::net::SocketAddr,
    commander_dir: &std::path::Path,
    client: &mut Client,
    endpoint: &(String, String, String),
) -> String {
    add_named_gateway(addr, commander_dir, client, endpoint, "E2E gateway").await
}

pub(super) async fn add_named_gateway(
    addr: std::net::SocketAddr,
    commander_dir: &std::path::Path,
    client: &mut Client,
    (base_url, model, key): &(String, String, String),
    name: &str,
) -> String {
    let mut add = Process::new(FTLL)
        .args(["accounts", "--port", &addr.port().to_string(), "--data-dir"])
        .arg(commander_dir)
        .args(["add-endpoint", name, "--base-url", base_url, "--models", model])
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
    let wanted = format!("{}/{model}", ftll_protocol::credential::provider_id(name));
    // The satellite takes the account before the thread uses it.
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
        assert!(Instant::now() < deadline, "the satellite never took the endpoint");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!("model: the user's gateway through BYOK ({wanted})");
    wanted
}

/// The model an e2e run on the commander at `addr` uses (S5): `FTLL_E2E_MODEL` when set; else
/// the user's gateway, added there as a BYOK endpoint; else `opencode/big-pickle`.
pub(super) async fn model_for(
    addr: std::net::SocketAddr,
    commander_dir: &std::path::Path,
    client: &mut Client,
) -> String {
    if let Ok(model) = std::env::var("FTLL_E2E_MODEL") {
        return model;
    }
    match gateway() {
        Some(gateway) => add_gateway(addr, commander_dir, client, &gateway).await,
        None => {
            println!("model: {MODEL} (no gateway file, or FTLL_E2E_BIG_PICKLE)");
            MODEL.to_owned()
        }
    }
}

async fn next_page(client: &mut Client, id: &RequestId) -> BoardPage {
    loop {
        let (subscription, item) = client.next_stream_within(Duration::from_secs(60)).await;
        if &subscription == id
            && let StreamItem::Board(page) = item
        {
            return *page;
        }
    }
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn a_worker_claims_a_task_with_project_board_and_sends_it_to_review() {
    let explicit = std::env::var("FTLL_E2E_MODEL").ok();
    let gateway = if explicit.is_none() { gateway() } else { None };
    let root = tempfile::tempdir().unwrap();
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.path().join("commander"))
        .env("RUST_LOG", "warn")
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
    // The model, and with the gateway, its endpoint added once on the commander, key on stdin.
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
    let follow = RequestId("board".into());
    assert_eq!(
        client
            .request_as(
                follow.clone(),
                Request::SubscribeBoard {
                    view: BoardView::tasks(project.id.clone(), 20),
                },
            )
            .await,
        Ok(Reply::Subscribed)
    );
    let create = Command::Board(board::Command::TaskCreate {
        project: project.id.clone(),
        title: "Say hello".into(),
        body: "Add a hello line to the README.".into(),
        priority: Some(1),
        labels: vec!["docs".into()],
        depends_on: Vec::new(),
        artifacts: Vec::new(),
    });
    assert_eq!(command(&mut client, create).await, Reply::Accepted);
    let Reply::Thread { thread } = command(
        &mut client,
        Command::Placement(placement::Command::ThreadCreate {
            project: project.id.clone(),
            title: Some("Hello worker".into()),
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
        "commander {addr}: project {}, task #1, worker {} on {model}",
        project.id, thread.id
    );
    command(
        &mut client,
        Command::MessageSend {
            thread: thread.id.clone(),
            text: PROMPT.into(),
            attachments: Vec::new(),
            delivery: Default::default(),
        },
    )
    .await;
    let started = Instant::now();
    let Finished { outcome, said, .. } = finished(addr, &auth, &thread.id).await;
    println!(
        "worker: run.finished {outcome:?} after {}ms, said {said:?}",
        started.elapsed().as_millis()
    );
    if free_tier_spent(&outcome) {
        println!("skipped: free tier limit ({outcome:?})");
        return;
    }
    assert_eq!(outcome, RunOutcome::Completed);
    let deadline = Instant::now() + Duration::from_secs(30);
    let task = loop {
        let page = next_page(&mut client, &follow).await;
        if let Some(task) = page
            .tasks
            .iter()
            .find(|t| t.seq == 1 && t.status == TaskStatus::InReview)
        {
            break task.clone();
        }
        assert!(
            Instant::now() < deadline,
            "task #1 never reached review: {page:?}"
        );
    };
    let review = task.review.clone().expect("a review");
    println!(
        "board: #1 {:?}, round {} of {}, branch {:?}, head {:?}, lease {:?}",
        task.status, review.round, review.cap, review.branch, review.head, task.lease
    );
    assert_eq!(review.branch.as_deref(), Some("feat/hello"));
    assert_eq!(review.head.as_deref(), Some("abc1234"));
    assert_eq!(review.round, 1);
    assert!(task.lease.is_none());
    println!("board: ok");
}

/// The user messages `thread` holds now.
async fn told(addr: std::net::SocketAddr, auth: &str, thread: &ftll_protocol::ThreadId) -> Vec<String> {
    let mut watcher = Client::connect_as(addr, Some(auth.to_owned())).await;
    watcher
        .request(Request::SubscribeThread {
            thread: thread.clone(),
            after: None,
            log: None,
        })
        .await
        .unwrap();
    loop {
        if let StreamItem::Thread(snapshot) = watcher.next_item_within(Duration::from_secs(60)).await {
            return snapshot
                .items
                .iter()
                .filter_map(|item| match &item.body {
                    ftll_protocol::TurnItemBody::UserMessage { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect();
        }
    }
}

// Peer notices (N3/S5)
/// Two real workers on the Board: a mention reaches the other as a notice that names the poster
/// and carries hop 1, and the other's agent takes it up. When it answers on the Board naming the
/// first, that notice carries hop 2: the hop travels through real agents.
#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn a_mention_between_real_workers_carries_its_hop() {
    let root = tempfile::tempdir().unwrap();
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.path().join("commander"))
        .env("RUST_LOG", "warn")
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
    let model = model_for(addr, &root.path().join("commander"), &mut client).await;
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
    let mut worker = async |title: &str| {
        let Reply::Thread { thread } = command(
            &mut client,
            Command::Placement(placement::Command::ThreadCreate {
                project: project.id.clone(),
                title: Some(title.into()),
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
        thread
    };
    let pinger = worker("Pinger").await;
    let ponger = worker("Ponger").await;
    println!(
        "commander {addr}: pinger {}, ponger {} on {model}",
        pinger.id, ponger.id
    );
    let prompt = format!(
        "Use the tool `ftll_project_board` once: action `post`, body `Can you confirm the README exists? Answer on the Board.`, \
         and mentions [\"{}\"]. Then reply with exactly: done",
        ponger.id
    );
    command(
        &mut client,
        Command::MessageSend {
            thread: pinger.id.clone(),
            text: prompt,
            attachments: Vec::new(),
            delivery: Default::default(),
        },
    )
    .await;
    let Finished { outcome, .. } = finished(addr, &auth, &pinger.id).await;
    if free_tier_spent(&outcome) {
        println!("skipped: free tier limit ({outcome:?})");
        return;
    }
    assert_eq!(outcome, RunOutcome::Completed);
    // The ponger's agent was told, at hop 1, and took it up in a run of its own.
    let Finished { outcome, said, .. } = finished(addr, &auth, &ponger.id).await;
    println!("ponger: run.finished {outcome:?}, said {said:?}");
    assert_eq!(outcome, RunOutcome::Completed);
    let notices = told(addr, &auth, &ponger.id).await;
    let notice = notices
        .iter()
        .find(|t| t.contains("README exists"))
        .unwrap_or_else(|| panic!("no notice in {notices:?}"));
    assert!(
        notice.contains(&format!(
            "({}) posted this on the Board, not the user.]",
            pinger.id
        )) && notice.contains("Hop 1 of 8.]"),
        "{notice}"
    );
    // If it answered on the Board naming the pinger, that notice is the second hop.
    let back = told(addr, &auth, &pinger.id).await;
    match back
        .iter()
        .find(|t| t.contains(&format!("({}) posted this on the Board", ponger.id)))
    {
        Some(answer) => {
            assert!(answer.contains("Hop 2 of 8.]"), "{answer}");
            println!("board: the ponger answered on the Board; the pinger was told at hop 2");
        }
        None => println!("board: the ponger answered in its thread, not on the Board naming the pinger"),
    }
    println!("board: ok");
}
