//! Batches end to end (`docs/COMMANDER.md` §7.2, H10 evidence).
//!
//! [`a_real_batch_runs_four_agents_that_each_reply_with_their_key`]: `ftll commander` and one
//! `ftll satellite --commander` with its own `opencode serve`. A named swarm launches a batch of
//! four items, "Reply with exactly: {key}"; each agent replies with its own key, the batch
//! settles once, and its collected report holds all four answers. The model is the user's
//! gateway through BYOK when `~/.ftll-coord/secrets/e2e-gateway.env` is there (key on stdin,
//! never printed or stored), else `FTLL_E2E_MODEL` or `opencode/big-pickle`.
//! [`a_real_webhook_launches_a_batch_from_its_body`]: the same fleet; an automation's webhook is
//! called with three keys in its body and launches a batch of them for a named swarm, which
//! settles once with each agent replying with its key.
//! `scripts/e2e/swarm.sh` runs both.

#![cfg(unix)]

use std::time::{Duration, Instant};

use ftll_protocol::captain::{self as named, CaptainId, RunsOn};
use ftll_protocol::hub::{Hubs, Settings};
use ftll_protocol::swarm::{self as wire, Batch, Collect, ItemSpec, ItemState, Owner, Placement, Retry};
use ftll_protocol::{Command, Reply, Request, RequestId, StreamItem};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};

use super::e2e_captain::{add_gateway, online, project, wrapper};
use super::e2e_delegate::{MODEL, Stopping, command, local_auth};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
/// A real model answering four short asks: generous, so only a hang reaches it.
const SETTLES: Duration = Duration::from_secs(300);
const KEYS: [&str; 4] = ["alpha", "bravo", "charlie", "delta"];

async fn next_hubs(client: &mut Client, id: &RequestId) -> Hubs {
    loop {
        let (subscription, item) = client.next_stream_within(SETTLES).await;
        if &subscription == id
            && let StreamItem::Hub(hubs) = item
        {
            return *hubs;
        }
    }
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn a_real_batch_runs_four_agents_that_each_reply_with_their_key() {
    let explicit = std::env::var("FTLL_E2E_MODEL").ok();
    let gateway = if explicit.is_none() {
        super::e2e_board::gateway()
    } else {
        None
    };
    let root = tempfile::tempdir().unwrap();
    let mut commander = std::process::Command::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.path().join("commander"))
        .env("RUST_LOG", "warn")
        .env(KEYCHAIN.0, KEYCHAIN.1);
    let (commander, addr) = spawn(commander, COMMANDER_LISTENING, "ftll commander").unwrap();
    let _commander = Stopping(commander);
    let record = root.path().join("opencode-serve.txt");
    let binary = wrapper(root.path(), &record);
    let mut satellite = std::process::Command::new(FTLL);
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
    let follow = RequestId("batches".into());
    assert_eq!(
        client.request_as(follow.clone(), Request::SubscribeHub).await,
        Ok(Reply::Subscribed)
    );
    let swarm = CaptainId("keys".into());
    let create = Command::Captain(named::Command::Create {
        repositories: Vec::new(),
        captain: swarm.clone(),
        project: project.id.clone(),
        name: "Keys".into(),
        settings: Box::new(Settings {
            goal: Some("Check that a batch's agents answer.".into()),
            model: Some(model.clone()),
            ..Settings::default()
        }),
        runs_on: RunsOn::Any,
    });
    assert_eq!(command(&mut client, create).await, Reply::Accepted);
    let launch = wire::Launch {
        batch: "keys-4".into(),
        project: project.id.clone(),
        owner: Owner::Named {
            captain: swarm.clone(),
        },
        title: "Reply with your key".into(),
        brief: "Reply with exactly: {key}".into(),
        items: KEYS
            .iter()
            .map(|key| ItemSpec {
                project: None,
                key: (*key).into(),
                input: None,
                brief: None,
            })
            .collect(),
        models: vec![model.clone()],
        placement: Placement::Any,
        max_parallel: 4,
        retry: Retry::default(),
        collect: Collect::Report,
        stages: Vec::new(),
        worktree: false,
    };
    let started = Instant::now();
    assert_eq!(
        command(
            &mut client,
            Command::Swarm(wire::Command::Launch(Box::new(launch)))
        )
        .await,
        Reply::Accepted
    );
    println!("commander {addr}: batch keys-4 of named swarm {swarm}, 4 items on {model}");
    let batch: Batch = loop {
        let hubs = next_hubs(&mut client, &follow).await;
        if let Some(found) = hubs.batches.iter().find(|b| b.id.as_str() == "keys-4") {
            let at_work = found.items.iter().filter(|i| i.state.at_work()).count();
            assert!(at_work <= 4, "{at_work} at work");
            if found.settled() {
                break found.clone();
            }
        }
        assert!(started.elapsed() < SETTLES, "the batch never settled");
    };
    println!(
        "batch settled after {}ms: {}",
        started.elapsed().as_millis(),
        batch.rollup().words()
    );
    for item in &batch.items {
        println!(
            "  {} · {:?} on {:?}, try {}: {:?}{}",
            item.key,
            item.state,
            item.machine.as_ref().map(|m| m.as_str()),
            item.attempt,
            item.answer,
            item.note.as_ref().map(|n| format!(" ({n})")).unwrap_or_default()
        );
    }
    if model == MODEL
        && batch
            .items
            .iter()
            .any(|i| i.note.as_deref().is_some_and(|n| n.contains("limit")))
    {
        println!("skipped: free tier limit");
        return;
    }
    for item in &batch.items {
        assert_eq!(item.state, ItemState::Done, "{item:?}");
        let said = item.answer.clone().unwrap_or_default();
        assert_eq!(
            said.trim().trim_end_matches('.').to_lowercase(),
            item.key,
            "{} replied with its own key",
            item.key
        );
    }
    let Reply::Swarm(wire::Reply::Report { text, .. }) = command(
        &mut client,
        Command::Swarm(wire::Command::Report {
            batch: "keys-4".into(),
        }),
    )
    .await
    else {
        panic!("a report");
    };
    println!("the collected report:\n{text}");
    for key in KEYS {
        assert!(text.contains(&format!("## {key} ")), "{key} in the report");
        assert!(
            text.lines()
                .any(|line| line.trim().trim_end_matches('.').eq_ignore_ascii_case(key)),
            "{key}'s answer in the report"
        );
    }
    // The swarm heard once, and its threads are its agents.
    let hubs = next_hubs(&mut client, &follow).await;
    let named = hubs.captain(&swarm).unwrap();
    println!(
        "named swarm {}: {} agents; inbox and wakes: {:?}",
        named.name,
        named.crew.len(),
        named
            .pending
            .iter()
            .map(|e| e.summary.clone())
            .chain(named.wakes.iter().flat_map(|w| w.summaries.clone()))
            .collect::<Vec<_>>()
    );
    println!("swarm: ok");
}

/// The fleet both e2e tests run on: a commander, one satellite with its own `opencode serve`, the
/// model, a project, and a client following `subscribe_hub`.
struct Real {
    _root: tempfile::TempDir,
    commander: ftll_testkit::fleet::Fleet,
    _satellite: Stopping,
    addr: std::net::SocketAddr,
    client: Client,
    model: String,
    project: ftll_protocol::Project,
}

async fn real() -> Real {
    let explicit = std::env::var("FTLL_E2E_MODEL").ok();
    let gateway = if explicit.is_none() {
        super::e2e_board::gateway()
    } else {
        None
    };
    let root = tempfile::tempdir().unwrap();
    let commander = ftll_testkit::fleet::Fleet::with_commander(FTLL, root.path()).unwrap();
    let addr = commander.commander().addr;
    let record = root.path().join("opencode-serve.txt");
    let binary = wrapper(root.path(), &record);
    let mut satellite = std::process::Command::new(FTLL);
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
    let auth = local_auth(&root.path().join("commander"));
    let mut client = Client::connect_as(addr, Some(auth)).await;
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
    Real {
        _root: root,
        commander,
        _satellite: Stopping(satellite),
        addr,
        client,
        model,
        project,
    }
}

#[tokio::test]
#[ignore = "needs opencode and the e2e gateway"]
async fn two_real_named_swarms_find_read_and_message_each_other() {
    use super::e2e_delegate::finished;
    use ftll_protocol::RunOutcome;
    let mut fleet = real().await;
    let auth = local_auth(&fleet._root.path().join("commander"));
    let client = &mut fleet.client;
    let follow = RequestId("peer-chats".into());
    assert_eq!(
        client.request_as(follow.clone(), Request::SubscribeHub).await,
        Ok(Reply::Subscribed)
    );
    let leads = [CaptainId("planning".into()), CaptainId("checking".into())];
    for captain in &leads {
        let create = Command::Captain(named::Command::Create {
            repositories: Vec::new(),
            captain: captain.clone(),
            project: fleet.project.id.clone(),
            name: captain.as_str().to_owned(),
            settings: Box::new(Settings {
                model: Some(fleet.model.clone()),
                ..Settings::default()
            }),
            runs_on: RunsOn::Any,
        });
        assert_eq!(command(client, create).await, Reply::Accepted);
    }
    let (sender, receiver) = tokio::time::timeout(SETTLES, async {
        loop {
            let hubs = next_hubs(client, &follow).await;
            let lead = |id| hubs.captain(id).and_then(|c| c.thread.clone());
            if let (Some(one), Some(two)) = (lead(&leads[0]), lead(&leads[1])) {
                break (one, two);
            }
        }
    })
    .await
    .expect("both orchestrators started");
    command(
        client,
        Command::MessageSend {
            thread: sender.clone(),
            text: "Call ftll_swarm with action peers. Use the checking swarm's thread with ftll_thread \
                   action send and text 'Reply with the numerical answer to 27 + 19. Use no tools.' \
                   Then use ftll_thread wait and read on that thread. Reply with its answer alone. \
                   Do not start any threads or use other tools."
                .into(),
            attachments: Vec::new(),
            delivery: Default::default(),
        },
    )
    .await;
    let (one, two) = tokio::join!(
        finished(fleet.addr, &auth, &sender),
        finished(fleet.addr, &auth, &receiver),
    );
    for reply in [one, two] {
        assert_eq!(reply.outcome, RunOutcome::Completed);
        assert!(reply.said.contains("46"), "expected the peer's answer");
    }
    println!("Both orchestrators reported the same answer through their existing threads.");
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn a_real_webhook_launches_a_batch_from_its_body() {
    use ftll_protocol::automation::{self as auto, Action, BatchAction, Draft, Trigger};

    // Every field bound: the processes stop when their handles drop.
    let Real {
        _root,
        commander: _commander,
        _satellite,
        addr,
        mut client,
        model,
        project,
    } = real().await;
    let follow = RequestId("batches".into());
    assert_eq!(
        client.request_as(follow.clone(), Request::SubscribeHub).await,
        Ok(Reply::Subscribed)
    );
    let swarm = CaptainId("hooks".into());
    let create = Command::Captain(named::Command::Create {
        repositories: Vec::new(),
        captain: swarm.clone(),
        project: project.id.clone(),
        name: "Hooks".into(),
        settings: Box::new(Settings {
            model: Some(model.clone()),
            ..Settings::default()
        }),
        runs_on: RunsOn::Any,
    });
    assert_eq!(command(&mut client, create).await, Reply::Accepted);
    let Reply::Automation(auto::Reply::Created { automation, secret }) = command(
        &mut client,
        Command::Automation(auto::Command::Create {
            project: project.id.clone(),
            draft: Draft {
                name: "Keys arrived".into(),
                trigger: Trigger::Webhook,
                action: Action::LaunchSwarm(Box::new(BatchAction {
                    brief: "Reply with exactly: {key}".into(),
                    captain: Some(swarm.clone()),
                    items_from: Some("/keys".into()),
                    models: vec![model.clone()],
                    ..BatchAction::default()
                })),
            },
        }),
    )
    .await
    else {
        panic!("an automation");
    };
    let secret = secret.expect("a webhook's secret");
    let started = Instant::now();
    let fired = reqwest::Client::new()
        .post(format!("http://{addr}/hooks/{automation}"))
        .header("authorization", format!("Bearer {secret}"))
        .header("idempotency-key", "e2e-1")
        .body(r#"{"keys": ["echo", "foxtrot", "golf"]}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(fired.status(), reqwest::StatusCode::ACCEPTED);
    let key = fired.json::<serde_json::Value>().await.unwrap()["fire"]
        .as_str()
        .unwrap()
        .to_owned();
    let batch = ftll_commander::scheduler::fire::batch_of(&key);
    println!("commander {addr}: webhook fire {key} launches batch {batch} on {model}");
    let settled: Batch = loop {
        let hubs = next_hubs(&mut client, &follow).await;
        if let Some(found) = hubs.batches.iter().find(|b| b.id == batch && b.settled()) {
            break found.clone();
        }
        assert!(started.elapsed() < SETTLES, "the batch never settled");
    };
    println!(
        "batch settled after {}ms: {}",
        started.elapsed().as_millis(),
        settled.rollup().words()
    );
    for item in &settled.items {
        println!("  {} · {:?}: {:?}", item.key, item.state, item.answer);
        assert_eq!(item.state, ItemState::Done, "{item:?}");
        let said = item.answer.clone().unwrap_or_default();
        assert_eq!(said.trim().trim_end_matches('.').to_lowercase(), item.key);
    }
    assert_eq!(
        settled.owner,
        Owner::Named {
            captain: swarm.clone()
        }
    );
    println!("webhook batch: ok");
}

/// The composer's comparison launch. The gateway exposes one model, so reuse it
/// in both slots here. The Runtime test checks that the picker sends distinct IDs.
#[tokio::test]
#[ignore = "needs opencode 2.x on PATH and network access for a hosted model"]
async fn a_comparison_runs_the_same_prompt_in_two_separate_worktrees() {
    use ftll_protocol::hub;
    let mut fleet = real().await;
    let repo = fleet._root.path().join("app");
    super::e2e_bootstrap::git(&repo, &["init", "-b", "main"]);
    super::e2e_bootstrap::git(&repo, &["commit", "--allow-empty", "-m", "Initial"]);
    let client = &mut fleet.client;
    let follow = client.id();
    client
        .request_as(follow.clone(), Request::SubscribeHub)
        .await
        .unwrap();
    let project = fleet.project.id;
    for change in [
        hub::Command::Enable {
            project: project.clone(),
            goal: None,
            machine: None,
        },
        hub::Command::Configure {
            project: project.clone(),
            settings: Settings {
                model: Some(fleet.model.clone()),
                ..Settings::default()
            },
        },
    ] {
        assert_eq!(command(client, Command::Hub(change)).await, Reply::Accepted);
    }
    let launch = wire::Launch {
        batch: "compare".into(),
        project,
        owner: Owner::Project,
        title: "Compare replies".into(),
        brief: "{input}".into(),
        items: vec![ItemSpec {
            project: None,
            key: "Compare".into(),
            input: Some("Reply with exactly COMPARED. No tools.".into()),
            brief: None,
        }],
        models: vec![fleet.model.clone(), fleet.model],
        placement: Placement::Any,
        max_parallel: 2,
        retry: Retry {
            attempts: 1,
            ..Retry::default()
        },
        collect: Collect::Report,
        stages: Vec::new(),
        worktree: true,
    };
    assert_eq!(
        command(client, Command::Swarm(wire::Command::Launch(Box::new(launch)))).await,
        Reply::Accepted
    );
    let batch = tokio::time::timeout(SETTLES, async {
        loop {
            let hubs = next_hubs(client, &follow).await;
            if let Some(found) = hubs
                .batches
                .into_iter()
                .find(|b| b.id.as_str() == "compare" && b.settled())
            {
                break found;
            }
        }
    })
    .await
    .expect("the comparison settles");
    assert_eq!(batch.items.len(), 2);
    assert!(batch.report);
    let mut paths = std::collections::HashSet::new();
    for item in batch.items {
        assert_eq!(item.state, ItemState::Done, "{item:?}");
        assert!(
            item.answer.as_deref().is_some_and(|a| a.contains("COMPARED")),
            "{item:?}"
        );
        let state = super::e2e_composer::snapshot(client, &item.thread.unwrap()).await;
        let workspace = state.thread.workspace.expect("the model's checkout");
        assert!(workspace.worktree && paths.insert(workspace.path));
    }
    println!("comparison collected both replies in distinct worktrees");
}

#[tokio::test]
#[ignore = "needs the e2e gateway and OpenCode"]
async fn a_real_batch_reviews_one_result_and_reports_both_answers() {
    let mut fleet = real().await;
    let follow = RequestId("reviews".into());
    let client = &mut fleet.client;
    assert_eq!(
        client.request_as(follow.clone(), Request::SubscribeHub).await,
        Ok(Reply::Subscribed)
    );
    let captain = CaptainId("check".into());
    let create = Command::Captain(named::Command::Create {
        repositories: Vec::new(),
        captain: captain.clone(),
        project: fleet.project.id.clone(),
        name: "Check".into(),
        settings: Box::new(Settings {
            model: Some(fleet.model.clone()),
            ..Settings::default()
        }),
        runs_on: RunsOn::Any,
    });
    assert_eq!(command(client, create).await, Reply::Accepted);
    let launch = wire::Launch {
        batch: "review-test".into(),
        project: fleet.project.id.clone(),
        owner: Owner::Named { captain },
        title: "Check a sum".into(),
        brief: "Calculate 15 + 27. Reply with the number alone without using any tools.".into(),
        items: vec![ItemSpec {
            project: None,
            key: "sum".into(),
            input: None,
            brief: None,
        }],
        models: vec![fleet.model.clone()],
        placement: Placement::Any,
        max_parallel: 1,
        retry: Retry::default(),
        collect: Collect::Review,
        stages: vec!["Double the previous answer. Reply with the number alone, without tools.".into()],
        worktree: false,
    };
    let id = launch.batch.clone();
    assert_eq!(
        command(client, Command::Swarm(wire::Command::Launch(Box::new(launch)))).await,
        Reply::Accepted
    );
    // Wait for the first result and its durable successor, then crash the commander.
    // The fleet holds its listener so the same satellite can reconnect on that port.
    let first = tokio::time::timeout(SETTLES, async {
        loop {
            let hubs = next_hubs(client, &follow).await;
            if let Some(batch) = hubs.batches.iter().find(|b| b.id == id && b.items.len() >= 2) {
                assert_eq!(batch.items[0].state, ItemState::Done);
                assert!(!batch.settled());
                break batch.items[0].thread.clone().unwrap();
            }
        }
    })
    .await
    .expect("first step finished");
    fleet.commander.kill_commander().unwrap();
    fleet.commander.restart_commander().unwrap();
    *client = fleet.commander.commander().client().await;
    online(client).await;
    assert_eq!(
        client.request_as(follow.clone(), Request::SubscribeHub).await,
        Ok(Reply::Subscribed)
    );
    let batch = tokio::time::timeout(SETTLES, async {
        loop {
            let hubs = next_hubs(client, &follow).await;
            if let Some(batch) = hubs.batches.into_iter().find(|b| b.id == id && b.settled()) {
                break batch;
            }
        }
    })
    .await
    .expect("batch settled");
    assert_eq!(batch.items.len(), 3);
    assert_eq!(batch.items[0].thread.as_ref(), Some(&first));
    assert!(
        batch
            .items
            .iter()
            .all(|i| i.state == ItemState::Done && i.answer.as_deref().is_some_and(|a| !a.is_empty()))
    );
    assert_ne!(batch.items[0].thread, batch.items[1].thread);
    assert_ne!(batch.items[1].thread, batch.items[2].thread);
    assert!(batch.items[1].answer.as_ref().unwrap().contains("84"));
    let Reply::Swarm(wire::Reply::Report { text, .. }) =
        command(client, Command::Swarm(wire::Command::Report { batch: id })).await
    else {
        panic!("a report")
    };
    assert!(text.contains("42") && text.contains("## Review #1"));
    println!(
        "After a commander restart, the worker, next step and reviewer reached the report in separate threads."
    );
}
