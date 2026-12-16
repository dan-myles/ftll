//! Check what survives a commander move or restart, through the CLI and OpenCode.

use std::path::Path;
use std::process::Stdio;

use ftll_protocol::{Command, Reply};
use ftll_testkit::Client;
use tokio::io::AsyncWriteExt;

use super::{FTLL, Up, WAIT, gateway_turn, home_online, local_auth};
use crate::e2e_board::{add_gateway, gateway};
use crate::e2e_composer::snapshot;

fn start(dir: &Path) -> Up {
    Up::start_with(dir, |cmd| {
        cmd.env("FTLL_KEYCHAIN", "file");
    })
    .unwrap()
}

async fn transfer(dir: &Path, file: &Path, export: bool) -> std::process::Output {
    let mut cmd = tokio::process::Command::new(FTLL);
    cmd.arg(if export { "export" } else { "import" })
        .arg(file)
        .arg("--data-dir")
        .arg(dir)
        .env("FTLL_KEYCHAIN", "file");
    if export {
        cmd.arg("--move");
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"temporary test bundle only\n")
        .await
        .unwrap();
    tokio::time::timeout(WAIT, child.wait_with_output())
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs OpenCode and the e2e gateway"]
async fn a_commander_move_keeps_one_working_copy() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let source = root.join("source");
    let commander = source.join("commander");
    let up = start(&source);
    let mut app = Client::connect_as(up.addr, Some(local_auth(&commander))).await;
    home_online(&mut app).await;
    let log = app.welcome.log.clone().unwrap();
    let Reply::Thread { thread } = app.command(Command::ScratchCreate { model: None }).await.unwrap() else {
        panic!("scratch thread")
    };
    app.command(Command::ProjectPin {
        project: thread.project.clone(),
        pinned: true,
    })
    .await
    .unwrap();
    snapshot(&mut app, &thread.id).await;
    let file = root.join("move.ftll");
    let refused = transfer(&commander, &file, true).await;
    assert!(
        !refused.status.success() && String::from_utf8_lossy(&refused.stderr).contains("commander stopped")
    );
    assert!(!file.exists());
    drop(app);
    up.stop();
    let moved = transfer(&commander, &file, true).await;
    assert!(
        moved.status.success(),
        "{}",
        String::from_utf8_lossy(&moved.stderr)
    );
    let refused = tokio::time::timeout(
        WAIT,
        tokio::process::Command::new(FTLL)
            .args([
                "up",
                "--name",
                "home",
                "--port",
                "0",
                "--no-opencode",
                "--data-dir",
            ])
            .arg(&source)
            .env("FTLL_KEYCHAIN", "file")
            .kill_on_drop(true)
            .output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        !refused.status.success() && String::from_utf8_lossy(&refused.stderr).contains("commander was moved")
    );
    let target = root.join("target");
    std::fs::create_dir(&target).unwrap();
    let destination = target.join("commander");
    let imported = transfer(&destination, &file, false).await;
    assert!(
        imported.status.success(),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    // Only commander state travels in the bundle. Reconnect the same home satellite
    // (including its scratch folder and checkout) at its original path.
    std::os::unix::fs::symlink(source.join("satellite"), target.join("satellite")).unwrap();
    let up = start(&target);
    let mut app = Client::connect_as(up.addr, Some(local_auth(&destination))).await;
    home_online(&mut app).await;
    assert_eq!(app.welcome.log.as_ref(), Some(&log));
    let Reply::Projects { projects } = app.command(Command::ProjectList).await.unwrap() else {
        panic!("project list")
    };
    assert!(
        projects
            .iter()
            .any(|p| p.id == thread.project && p.sidebar.pinned)
    );
    assert_eq!(
        snapshot(&mut app, &thread.id).await.thread.project,
        thread.project
    );
    println!(
        "The live move was refused. After the move only the destination started, with the same log and project."
    );
    // Install the gateway only after transfer, so its key never enters the bundle.
    let model = add_gateway(up.addr, &destination, &mut app, &gateway().expect("gateway")).await;
    app.command(Command::ThreadConfigure {
        thread: thread.id.clone(),
        model: Some(model),
        variant: None,
    })
    .await
    .unwrap();
    gateway_turn(&mut app, &thread.id, "Reply with just Juniper.").await;
    up.stop();
}

/// A follow-up belongs to the thread that set it. Another thread's completion cancels
/// only the matching timer. A pause, edit and restart reuse the surviving timer's ID.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs OpenCode and the e2e gateway"]
async fn an_agent_timer_survives_an_edit_and_catches_up_once() {
    use super::{gateway_thread, gateway_tool_turn};
    use crate::e2e_delegate::finished;
    use ftll_protocol::automation::{self as auto, Action, Draft, FireState, Schedule, Trigger};
    use ftll_protocol::{Request, RunOutcome, StreamItem};
    use tokio::time::timeout;

    async fn read(app: &mut Client, ready: impl Fn(&auto::Automations) -> bool) -> auto::Automations {
        timeout(WAIT, async {
            loop {
                if let StreamItem::Automations(state) = app.next_item_within(WAIT).await
                    && ready(&state)
                {
                    return *state;
                }
            }
        })
        .await
        .expect("automation change")
    }
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path().join("home");
    let folder = tempfile::tempdir().unwrap();
    let (up, mut app, owner) = gateway_thread(&data, folder.path()).await;
    let auth = local_auth(&data.join("commander"));
    let Reply::Thread { thread: other } = app
        .command(Command::ThreadCreate {
            project: owner.project.clone(),
            title: Some("Release".into()),
            model: owner.model.clone(),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("second thread")
    };
    let mut watch = Client::connect_as(up.addr, Some(auth.clone())).await;
    watch.request(Request::SubscribeAutomations).await.unwrap();
    let cancel = format!("thread_finished:{}", other.id);
    let first = serde_json::json!({"action":"schedule_timer","note":"Check notes","every_minutes":30});
    let second = serde_json::json!({"action":"schedule_timer","note":"Check release","in_minutes":60,"cancel_on":cancel});
    let ask = format!(
        "Call the tool `ftll_project_hub` exactly twice. Use these exact JSON arguments for the first call: {first}. \
         Use these exact JSON arguments for the second call: {second}. \
         The thread ID is correct. Do not use any other tools. Reply only with scheduled."
    );
    gateway_tool_turn(&mut app, &owner.id, &ask, &["ftll_project_hub"]).await;
    let both = read(&mut watch, |all| all.automations.len() == 2).await;
    assert!(
        both.automations
            .iter()
            .all(|a| a.owner.as_ref() == Some(&owner.id))
    );
    let kept = both.automations.iter().find(|a| a.cancel_on.is_none()).unwrap();
    let id = kept.id.clone();
    assert!(
        both.automations
            .iter()
            .any(|a| a.cancel_on.as_deref() == Some(cancel.as_str()))
    );
    app.command(Command::MessageSend {
        thread: other.id.clone(),
        text: "Reply with just done.".into(),
        attachments: vec![],
        delivery: Default::default(),
    })
    .await
    .unwrap();
    assert_eq!(
        finished(up.addr, &auth, &other.id).await.outcome,
        RunOutcome::Completed
    );
    read(&mut watch, |all| {
        all.automations.len() == 1 && all.get(&id).is_some()
    })
    .await;
    app.command(Command::Automation(auto::Command::Pause {
        automation: id.clone(),
    }))
    .await
    .unwrap();
    read(&mut watch, |all| {
        all.get(&id).is_some_and(|a| a.paused && a.next_at.is_none())
    })
    .await;
    let draft = Draft {
        name: "Edited follow-up".into(),
        trigger: Trigger::Schedule {
            schedule: Schedule::Interval { every_ms: 600_000 },
        },
        action: Action::ContinueThread {
            thread: owner.id.clone(),
            message: "Reply only with Juniper. Do not use tools.".into(),
        },
    };
    app.command(Command::Automation(auto::Command::Update {
        automation: id.clone(),
        draft: draft.clone(),
    }))
    .await
    .unwrap();
    read(&mut watch, |all| {
        all.get(&id)
            .is_some_and(|a| a.paused && a.trigger == draft.trigger && a.name == draft.name)
    })
    .await;
    app.command(Command::Automation(auto::Command::Resume {
        automation: id.clone(),
    }))
    .await
    .unwrap();
    read(&mut watch, |all| {
        all.get(&id)
            .is_some_and(|a| !a.paused && a.next_at.is_some() && a.fires.is_empty())
    })
    .await;
    drop((app, watch));
    up.stop();

    // Backdate just the due slot in the stopped fixture, keeping the persisted
    // action, phase and identity. Three missed intervals collapse to one fire.
    let due = ftll_store::now() - 1_500_000;
    {
        let db = ftll_store::Store::open(&data.join("commander/commander.sqlite"), &[]).unwrap();
        assert_eq!(
            db.conn()
                .execute(
                    "UPDATE automations SET next_at = ?1 WHERE id = ?2",
                    (due, id.as_str())
                )
                .unwrap(),
            1
        );
    }
    let up = start(&data);
    let mut watch = Client::connect_as(up.addr, Some(local_auth(&data.join("commander")))).await;
    watch.request(Request::SubscribeAutomations).await.unwrap();
    let all = read(&mut watch, |all| {
        all.get(&id)
            .is_some_and(|a| a.last().is_some_and(|f| f.state == FireState::Done))
    })
    .await;
    let a = all.get(&id).unwrap();
    assert_eq!(a.fires.len(), 1);
    assert_eq!(a.fires[0].key, format!("{id}/at/{due}"));
    assert!(a.fires[0].reason.contains("missed while the commander was down"));
    assert_eq!(a.fires[0].thread.as_ref(), Some(&owner.id));
    assert_eq!(a.next_at, Some(due + 1_800_000));
    // A fire can settle while its message is still queued on the way to the
    // satellite. Wait for the second run before asking for the latest reply.
    let state = snapshot(&mut watch, &owner.id).await;
    if state.runs.len() == 1 {
        timeout(WAIT, async {
            loop {
                if let StreamItem::Event(record) = watch.next_item_within(WAIT).await
                    && matches!(record.event, ftll_protocol::Event::RunStarted { ref run, .. } if run.thread == owner.id)
                {
                    break;
                }
            }
        }).await.expect("follow-up started");
    }
    let auth = local_auth(&data.join("commander"));
    let turn = finished(up.addr, &auth, &owner.id).await;
    assert_eq!(turn.outcome, RunOutcome::Completed);
    assert!(turn.said.contains("Juniper"));
    let mut observer = Client::connect_as(up.addr, Some(auth)).await;
    let state = snapshot(&mut observer, &owner.id).await;
    assert_eq!(state.runs.len(), 2);
    println!(
        "The gateway agent set two follow-ups. Completing the watched thread cancelled one. The edited timer resumed in place and delivered one turn for three missed slots."
    );
    up.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs OpenCode and the e2e gateway"]
async fn policy_caps_new_threads_and_blocks_old_turns_until_lowered() {
    use ftll_protocol::{ErrorCode, RuntimeMode};

    let temp = tempfile::tempdir().unwrap();
    let data = temp.path().join("home");
    let commander = data.join("commander");
    let up = start(&data);
    let mut app = Client::connect_as(up.addr, Some(local_auth(&commander))).await;
    home_online(&mut app).await;
    let full = Command::DefaultRuntimeModeSet {
        mode: RuntimeMode::FullAccess,
    };
    app.command(full.clone()).await.unwrap();
    let Reply::Thread { thread: old } = app.command(Command::ScratchCreate { model: None }).await.unwrap()
    else {
        panic!("scratch thread")
    };
    assert_eq!(old.runtime_mode, RuntimeMode::FullAccess);
    drop(app);
    up.stop();

    std::fs::write(
        data.join("satellite/test-policy.json"),
        r#"{"schemaVersion":1,"limits":{"maxRuntimeMode":"auto-accept-edits"}}"#,
    )
    .unwrap();
    let up = start(&data);
    let mut app = Client::connect_as(up.addr, Some(local_auth(&commander))).await;
    home_online(&mut app).await;
    let model = add_gateway(up.addr, &commander, &mut app, &gateway().expect("gateway")).await;
    let Reply::Thread { thread: new } = app
        .command(Command::ThreadCreate {
            project: old.project.clone(),
            title: None,
            model: Some(model.clone()),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("new thread")
    };
    assert_eq!(new.runtime_mode, RuntimeMode::AutoAcceptEdits);
    let set = |mode| Command::ThreadRuntimeModeSet {
        thread: old.id.clone(),
        mode,
    };
    for command in [
        full,
        set(RuntimeMode::Auto),
        Command::MessageSend {
            thread: old.id.clone(),
            text: "This must not run.".into(),
            attachments: vec![],
            delivery: Default::default(),
        },
    ] {
        let err = app.command(command).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Forbidden, "{err}");
        assert!(err.message.contains("auto-accept-edits"));
    }
    let before = snapshot(&mut app, &old.id).await;
    assert!(before.items.is_empty());
    assert_eq!(before.thread.runtime_mode, RuntimeMode::FullAccess);
    app.command(set(RuntimeMode::ApprovalRequired)).await.unwrap();
    app.command(Command::ThreadConfigure {
        thread: old.id.clone(),
        model: Some(model),
        variant: None,
    })
    .await
    .unwrap();
    gateway_turn(&mut app, &old.id, "Reply with just Juniper.").await;
    up.stop();
}

/// A real commander with its own vault and a local Web API and Socket Mode peer.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs OpenCode and the e2e gateway. Slack is loopback only"]
async fn a_slack_mention_binds_replies_and_a_home_button_answers_once() {
    use ftll_protocol::{
        Request, StreamItem, config,
        settings::{self, SlackList},
    };
    use serde_json::json;
    let mut slack = ftll_testkit::slack::Slack::start().await;
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut app, thread) = super::gateway_thread_with(data.path(), folder.path(), |cmd| {
        cmd.env("FTLL_TEST_SLACK_ADDR", slack.addr.to_string());
    })
    .await;
    let lead = super::swarm_ui::start_lead(&mut app, &thread).await;
    let auth = local_auth(&data.path().join("commander"));
    let mut pm = Client::connect_as(up.addr, Some(auth.clone())).await;
    snapshot(&mut pm, &lead).await;
    super::gateway_tool_turn(
        &mut pm, &lead,
        r#"Call only ftll_project_hub once with exactly {"action":"notify_user","level":"attention","title":"Review now?","options":["Yes","No"],"recommended":0,"decision_card":{"context":"Review is ready.","links":[{"kind":"source","label":"Review"}],"why_human":"You own the review schedule.","options":[{"label":"Yes","consequence":"Start now."},{"label":"No","consequence":"Wait."}]}}. Reply only with sent."#,
        &["ftll_project_hub"],
    ).await;
    for (name, value) in [("SLACK_APP_TOKEN", "xapp-test"), ("SLACK_BOT_TOKEN", "xoxb-test")] {
        app.command(Command::Config(config::Command::SecretSet {
            name: name.into(),
            value: config::SecretValue(value.into()),
        }))
        .await
        .unwrap();
    }
    let mut values = Vec::new();
    for (list, expected) in [
        (SlackList::Workspace, "Atelier"),
        (SlackList::Channels, "general"),
        (SlackList::Members, "Robin"),
    ] {
        let Reply::Settings(settings::Reply::SlackList { choices, .. }) = app
            .command(Command::Settings(settings::Command::SlackList {
                list,
                cursor: String::new(),
            }))
            .await
            .unwrap()
        else {
            panic!("Slack choices")
        };
        let choice = choices.iter().find(|c| c.name == expected).unwrap();
        values.push((list.key(), json!(choice.id)));
    }
    values.extend([
        ("slack.project", json!(thread.project)),
        ("slack.enabled", json!(true)),
    ]);
    for (key, value) in values {
        app.command(Command::Settings(settings::Command::Set {
            key: key.into(),
            level: settings::Level::Global,
            value: Some(value),
            expect: None,
        }))
        .await
        .unwrap();
    }
    tokio::time::timeout(WAIT, slack.exercise(async || {}))
        .await
        .expect("local Socket Mode");
    let mut peer = Client::connect_as(up.addr, Some(auth)).await;
    peer.request(Request::SubscribeHub).await.unwrap();
    let StreamItem::Hub(hubs) = peer.next_item_within(WAIT).await else {
        panic!("project inbox")
    };
    let hub = hubs.get(&thread.project).unwrap();
    // A mention wakes the lead immediately. An acknowledged event is either
    // pending or already claimed by one wake in this same hub snapshot.
    let claimed = hub
        .wakes
        .iter()
        .filter(|w| w.thread == lead)
        .flat_map(|w| w.summaries.iter().map(String::as_str));
    let messages: Vec<_> = hub
        .pending
        .iter()
        .map(|e| e.summary.as_str())
        .chain(claimed)
        .filter(|s| s.starts_with("Slack thread ") || s.starts_with("The user answered "))
        .collect();
    assert_eq!(messages.len(), 3, "{messages:?}");
    assert!(messages.contains(&"Slack thread 2.0: Check the release"));
    assert!(messages.contains(&"Slack thread 2.0: Also check the notes"));
    assert!(messages.contains(&r#"The user answered "Review now?": Yes"#));
    println!("Local Slack delivered one mention, one bound reply and one Home answer to the project lead.");
    up.stop();
}
