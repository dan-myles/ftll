//! A swarm bootstrapped and at work, for real (H11 evidence): `ftll commander` and one
//! `ftll satellite --commander` with its own `opencode serve`, on a project that is a git
//! repository. A thread of the project calls `ftll_project_hub` `bootstrap_project` with a goal and
//! one Board task; the swarm comes up, its orchestrator wakes on the bootstrap, delegates the task
//! to a worker under its charter, and the worker finishing lands on the swarm's overview (its
//! agents, the day's finished runs, spend by role) as the app's `subscribe_hub` reads it. Follow
//! the seeded task itself through review or landing, without a person changing its status.
//!
//! The model: `FTLL_E2E_MODEL`, else the user's gateway through BYOK (as `e2e_board`), else
//! `opencode/big-pickle`. Ignored by default: `scripts/e2e/bootstrap.sh`, or
//! `cargo test -p ftll-cli --test it e2e_bootstrap:: -- --ignored --nocapture`.

#![cfg(unix)]

use std::process::Command as Process;
use std::time::{Duration, Instant};

use ftll_protocol::hub::board::{BoardView, TaskStatus};
use ftll_protocol::hub::{HubState, Hubs, UsageRole};
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, Reply, Request, RequestId, RunOutcome, StreamItem};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};

use super::e2e_board::{add_gateway, gateway};
use super::e2e_delegate::{Finished, MODEL, Stopping, command, finished, free_tier_spent, local_auth};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
/// How long the orchestrator gets to delegate the task and its worker to finish it.
const WORK: Duration = Duration::from_secs(600);

pub(super) fn git(folder: &std::path::Path, args: &[&str]) {
    let status = Process::new("git")
        .args(args)
        .current_dir(folder)
        .env("GIT_AUTHOR_NAME", "e2e")
        .env("GIT_AUTHOR_EMAIL", "e2e@localhost")
        .env("GIT_COMMITTER_NAME", "e2e")
        .env("GIT_COMMITTER_EMAIL", "e2e@localhost")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

/// The next hubs `id` sends, waiting up to `limit`: an orchestrator thinking changes nothing for
/// minutes.
async fn next_hubs(client: &mut Client, id: &RequestId, limit: Duration) -> Hubs {
    loop {
        let (subscription, item) = client.next_stream_within(limit).await;
        if &subscription == id
            && let StreamItem::Hub(hubs) = item
        {
            return *hubs;
        }
    }
}

/// Allows, once, every approval the swarm's threads ask for while the test runs, as a person in
/// the Inbox would: they ask before each tool, `ftll_thread` and `ftll_project_board` included.
fn approver(addr: std::net::SocketAddr, auth: String) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut client = Client::connect_as(addr, Some(auth)).await;
        let follow = RequestId("queue".into());
        assert_eq!(
            client.request_as(follow.clone(), Request::SubscribeQueue).await,
            Ok(Reply::Subscribed)
        );
        let mut done = std::collections::HashSet::new();
        loop {
            let (subscription, item) = client.next_stream_within(WORK).await;
            let StreamItem::Queue(queue) = item else { continue };
            if subscription != follow {
                continue;
            }
            for entry in &queue.entries {
                let (Some(thread), Some(item)) = (&entry.thread, &entry.item) else {
                    continue;
                };
                if let ftll_protocol::TurnItemBody::ApprovalRequest { approval, action, .. } = &item.body
                    && done.insert(approval.clone())
                {
                    println!("  {thread}: approving {approval} ({action})");
                    let _ = client
                        .command(Command::ApprovalRespond {
                            thread: thread.clone(),
                            approval: approval.clone(),
                            decision: ftll_protocol::ApprovalDecision::Once,
                        })
                        .await;
                }
            }
        }
    })
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn a_bootstrapped_swarm_delegates_its_board_task_and_the_result_lands_on_its_overview() {
    let explicit = std::env::var("FTLL_E2E_MODEL").ok();
    let gateway = if explicit.is_none() { gateway() } else { None };
    let root = tempfile::tempdir().unwrap();
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.path().join("commander"))
        .env("RUST_LOG", "warn,ftll_commander::hub=info")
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
    // A git repository, so the worker can have its own worktree.
    let folder = root.path().join("app");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("README.md"), "# app\n").unwrap();
    git(&folder, &["init", "-q", "-b", "main"]);
    git(&folder, &["add", "."]);
    git(&folder, &["commit", "-q", "-m", "start"]);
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
    println!("commander {addr}: project {} on sat-1; model {model}", project.id);
    let follow = RequestId("hubs".into());
    assert_eq!(
        client.request_as(follow.clone(), Request::SubscribeHub).await,
        Ok(Reply::Subscribed)
    );

    // A thread of the project sets its swarm up in one call.
    let Reply::Thread { thread } = command(
        &mut client,
        Command::Placement(placement::Command::ThreadCreate {
            project: project.id.clone(),
            title: Some("Set up the swarm".into()),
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
    let payload = serde_json::json!({
        "action": "bootstrap_project",
        "goal": "Keep a hello.txt in the repository.",
        "memory": "The repository is a scratch project for an end-to-end test.",
        "tasks": [{ "title": "Create hello.txt containing the word hello, and commit it", "priority": 1 }],
        "model": model,
        "implementation_model": model,
        "dedupe": "e2e-bootstrap"
    });
    let ask = format!(
        "Call the tool `ftll_project_hub` once, with exactly these arguments: {payload}. Then reply with exactly: done"
    );
    command(
        &mut client,
        Command::MessageSend {
            thread: thread.id.clone(),
            text: ask,
            attachments: Vec::new(),
            delivery: Default::default(),
        },
    )
    .await;
    let Finished { outcome, said, .. } = finished(addr, &auth, &thread.id).await;
    println!("bootstrap thread: {outcome:?}, said {said:?}");
    if free_tier_spent(&outcome) {
        println!("skipped: free tier limit ({outcome:?})");
        return;
    }
    assert_eq!(outcome, RunOutcome::Completed);

    // The swarm comes up, delegates, and its worker's finish lands on the overview.
    let approving = approver(addr, auth.clone());
    let started = Instant::now();
    let mut seen_on = false;
    let mut last = String::new();
    let done = loop {
        let left = WORK.saturating_sub(started.elapsed());
        assert!(
            !left.is_zero(),
            "the swarm must finish its task and report tokens for both the orchestrator and worker"
        );
        let hubs = next_hubs(&mut client, &follow, left).await;
        let Some(hub) = hubs.get(&project.id) else {
            continue;
        };
        // Each step as it happens: the orchestrator, its wakes and its agents.
        let step = format!(
            "{:?}, orchestrator {:?} turn {}, wakes {:?}, agents {:?}",
            hub.state,
            hub.pm.as_ref().map(|pm| pm.to_string()),
            hub.turns,
            hub.wakes.iter().map(|w| (w.events, w.state)).collect::<Vec<_>>(),
            hub.workers
                .iter()
                .map(|w| (w.title.clone(), w.status))
                .collect::<Vec<_>>(),
        );
        if step != last {
            println!("  {}s: {step}", started.elapsed().as_secs());
            last = step;
        }
        if !seen_on && hub.enabled {
            seen_on = true;
            println!(
                "swarm on after bootstrap: goal {:?}, orchestrator {:?}, model {:?}",
                hub.settings.goal, hub.pm, hub.settings.model
            );
        }
        let finished = hub.metrics.finished_day > 0 && !hub.workers.is_empty();
        let counted = [UsageRole::Orchestrator, UsageRole::Worker].iter().all(|role| {
            hub.metrics
                .usage
                .iter()
                .any(|u| u.role == Some(*role) && u.runs > 0 && u.input > 0 && u.output > 0)
        });
        if finished && counted && hub.state != HubState::Starting {
            break hub.clone();
        }
    };
    println!(
        "overview after {}s: state {:?}; agents {:?}; today: {} wakes, {} finished, {} failed; Board: {} open, {} done",
        started.elapsed().as_secs(),
        done.state,
        done.workers
            .iter()
            .map(|w| format!("{} ({:?}, {})", w.title, w.status, w.thread))
            .collect::<Vec<_>>(),
        done.metrics.wakes_day,
        done.metrics.finished_day,
        done.metrics.failed_day,
        done.metrics.tasks_open,
        done.metrics.tasks_done,
    );
    for usage in &done.metrics.usage {
        println!(
            "spend: {:?} {} runs, {} in, {} out, ${:.4}",
            usage.role, usage.runs, usage.input, usage.output, usage.cost
        );
    }
    assert_eq!(
        done.settings.goal.as_deref(),
        Some("Keep a hello.txt in the repository.")
    );
    assert!(
        done.wakes.iter().any(|w| !w.summaries.is_empty()),
        "the bootstrap woke it"
    );
    // The overview counts InReview as open. A worker can hand off its branch before
    // the orchestrator wakes to review and land it. Watch task #1, not aggregate counts.
    let mut board = Client::connect_as(addr, Some(auth)).await;
    let watch = RequestId("bootstrap-board".into());
    let mut view = BoardView::tasks(project.id.clone(), 20);
    view.open = Some(1);
    assert_eq!(
        board
            .request_as(watch.clone(), Request::SubscribeBoard { view })
            .await,
        Ok(Reply::Subscribed)
    );
    let finished_at = Instant::now();
    let mut status = None;
    let _ = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let (id, item) = board.next_stream_within(WORK).await;
            if id == watch
                && let StreamItem::Board(page) = item
                && let Some(task) = page.tasks.iter().find(|t| t.seq == 1)
            {
                status = Some(task.status);
                println!(
                    "Board #1 after worker +{:?}: {:?}, review {:?}",
                    finished_at.elapsed(),
                    task.status,
                    task.review
                );
                if task.status == TaskStatus::Done {
                    break;
                }
            }
        }
    })
    .await;
    approving.abort();
    assert!(
        matches!(status, Some(TaskStatus::Done | TaskStatus::InReview)),
        "Board #1 must reach review or land after the worker finishes, got {status:?}"
    );
    println!("bootstrap: ok");
}
