//! Automations for real (`docs/COMMANDER.md` §7.2, H6 evidence): `ftll commander` and one
//! `ftll satellite --commander` with its own `opencode serve`. An interval automation (every
//! minute, the shortest) starts a thread from its template on the satellite; that thread, told
//! "Reply with exactly: pong", answers `pong`. The automation is then paused, and fires no more.
//!
//! Runs on `FTLL_E2E_MODEL`, else the user's gateway through BYOK (`e2e_board::model_for`), else
//! `opencode/big-pickle`; when OpenCode's free tier is spent it says "skipped: free tier limit" instead of failing. Ignored by default:
//! `scripts/e2e/automation.sh`, or
//! `cargo test -p ftll-cli --test it e2e_automation:: -- --ignored --nocapture`.

#![cfg(unix)]

use std::process::Command as Process;
use std::time::{Duration, Instant};

use ftll_protocol::automation::{
    self as auto, Action, Automations, Draft, FireState, Schedule, Template, Trigger,
};
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement;
use ftll_protocol::{Command, Reply, Request, RequestId, RunOutcome, StreamItem};
use ftll_testkit::Client;
use ftll_testkit::fleet::{COMMANDER_LISTENING, KEYCHAIN, LISTENING, spawn};

use super::e2e_delegate::{Finished, Stopping, command, finished, free_tier_spent, local_auth};

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");

/// The next automations `id` sends.
async fn next_all(client: &mut Client, id: &RequestId) -> Automations {
    loop {
        let (subscription, item) = client.next_stream_within(Duration::from_secs(120)).await;
        if &subscription == id
            && let StreamItem::Automations(all) = item
        {
            return *all;
        }
    }
}

#[tokio::test]
#[ignore = "needs opencode 2.x on PATH, and network access for a hosted model"]
async fn an_interval_automation_starts_a_thread_that_answers() {
    let root = tempfile::tempdir().unwrap();
    let mut commander = Process::new(FTLL);
    commander
        .args(["commander", "--port", "0", "--name", "commander", "--data-dir"])
        .arg(root.path().join("commander"))
        .env("RUST_LOG", "warn,ftll_commander::scheduler=info")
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
    // S5: the user's gateway through BYOK when its file is there.
    let model = super::e2e_board::model_for(addr, &root.path().join("commander"), &mut client).await;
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
    let follow = RequestId("automations".into());
    assert_eq!(
        client
            .request_as(follow.clone(), Request::SubscribeAutomations)
            .await,
        Ok(Reply::Subscribed)
    );
    let Reply::Automation(auto::Reply::Created { automation, .. }) = command(
        &mut client,
        Command::Automation(auto::Command::Create {
            project: project.id.clone(),
            draft: Draft {
                name: "Ping".into(),
                trigger: Trigger::Schedule {
                    schedule: Schedule::Interval { every_ms: 60_000 },
                },
                action: Action::StartThread {
                    template: Template {
                        title: Some("Ping".into()),
                        brief: "Reply with exactly: pong".into(),
                        model: Some(model.clone()),
                        machine: Some("sat-1".into()),
                        captain: None,
                    },
                },
            },
        }),
    )
    .await
    else {
        panic!("an automation")
    };
    let created = Instant::now();
    let made = loop {
        let all = next_all(&mut client, &follow).await;
        // The first snapshot can be from before the create.
        let Some(a) = all.get(&automation) else { continue };
        if let Some(fire) = a.fires.iter().find(|f| f.thread.is_some()) {
            println!(
                "commander {addr}: automation {automation} ({}) fired after {}s: {} ({:?}), next {:?}",
                a.words,
                created.elapsed().as_secs(),
                fire.reason,
                fire.state,
                a.next
            );
            break fire.thread.clone().unwrap();
        }
    };
    let started = Instant::now();
    let Finished { outcome, said, .. } = finished(addr, &auth, &made).await;
    println!(
        "thread {made}: run.finished {outcome:?} after {}ms, said {said:?}",
        started.elapsed().as_millis()
    );
    // Paused, it keeps its place and fires nothing more.
    command(
        &mut client,
        Command::Automation(auto::Command::Pause {
            automation: automation.clone(),
        }),
    )
    .await;
    if free_tier_spent(&outcome) {
        println!("skipped: free tier limit ({outcome:?})");
        return;
    }
    assert_eq!(outcome, RunOutcome::Completed);
    assert_eq!(said.trim().trim_end_matches('.').to_lowercase(), "pong");
    // The stream may still carry what came before the pause (its fire settling): read on until
    // it shows the pause, with every fire done.
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let all = next_all(&mut client, &follow).await;
        let a = all.get(&automation).unwrap();
        if a.paused && a.fires.iter().all(|f| f.state == FireState::Done) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "never paused with every fire done: {a:?}"
        );
    }
    println!("automation: ok");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs ftll-desktop and OpenCode"]
async fn the_desktop_previews_and_saves_a_schedule() {
    use serde_json::json;
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path().canonicalize().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut app) = super::e2e_composer::start(&data).await;
    let Reply::Project { project } = command(
        &mut app,
        Command::ProjectAdd {
            path: folder.path().canonicalize().unwrap().to_str().unwrap().into(),
        },
    )
    .await
    else {
        panic!("project")
    };
    let script = json!([
        {"t":0.1,"type":"move","key":format!("project-header-{}",project.id),"wait_s":60},
        {"t":0.2,"type":"key","cmd":true,"name":"k"},
        {"t":0.3,"focus_key":"palette-query","wait_s":60},
        {"t":0.4,"type":"type","text":"New automation","every":0.003},
        {"t":0.6,"key":"palette-action-automations.new","wait_s":60},
        {"t":0.7,"focus_key":"automation-name","wait_s":60},
        {"t":0.8,"type":"type","text":"Check release","every":0.003},
        {"t":1.0,"key":"automation-unit-minutes","wait_s":60},
        {"t":1.1,"focus_key":"automation-brief","wait_s":60},
        {"t":1.2,"type":"type","text":"Check the release notes","every":0.003},
        {"t":1.4,"type":"move","key":"automation-next-2","wait_s":60},
        {"t":1.5,"type":"mark","name":"before"},
        {"t":1.55,"type":"wheel","key":"automations-body","dy":-3000,"precise":true},
        {"t":1.6,"key":"automation-save","wait_s":60},
        {"t":1.7,"type":"move","key":"automations-list","wait_s":60},
        {"t":1.9,"type":"mark","name":"after"}
    ]);
    let (editor, list) = super::e2e_composer::run_desktop(&data, up.1, script).await;
    let follow = app.id();
    app.request_as(follow.clone(), Request::SubscribeAutomations)
        .await
        .unwrap();
    let all = next_all(&mut app, &follow).await;
    assert_eq!(all.automations.len(), 1);
    let saved = &all.automations[0];
    assert_eq!(saved.project, project.id);
    assert_eq!(saved.name, "Check release");
    assert_eq!(
        saved.trigger,
        Trigger::Schedule {
            schedule: Schedule::Interval { every_ms: 60_000 }
        }
    );
    assert!(
        matches!(&saved.action, Action::StartThread {template} if template.brief == "Check the release notes")
    );
    assert!(saved.next_at.is_some());
    assert!(
        editor
            .iter()
            .any(|e| e["key"] == "automation-words" && e["text"] == saved.words)
    );
    assert!(
        list.iter()
            .any(|e| e["key"] == format!("automation-{}", saved.id))
    );
    println!(
        "The editor previewed {} with three dates and saved one matching schedule on the commander.",
        saved.words
    );
}
