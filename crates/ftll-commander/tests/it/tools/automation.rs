//! Automations through a commander over real links (H6 evidence, `docs/COMMANDER.md` §7.2): two
//! satellites on the scripted backend and an app following `subscribe_automations`.
//!
//! - A webhook with the wrong secret is refused; the right one fires once per delivery id, and
//!   its thread starts on the satellite the automation names.
//! - A thread finishing on sat-1 starts a templated thread on sat-2, which finishing in turn fires
//!   nothing more.
//! - An agent's follow-up timer, on an injected clock, sends the agent its note; one set to cancel
//!   on another thread finishing is dropped when it does.

use ftll_commander::scheduler;
use ftll_protocol::Request;
use ftll_protocol::automation::{
    self as auto, Action, Automation, Automations, Draft, Ending, FireState, Template, Trigger,
};

use super::*;

/// The next automations the app's subscription `id` sends.
async fn next_all(app: &mut Client, id: &RequestId) -> Automations {
    loop {
        let (subscription, item) = app.next_stream_within(WAIT).await;
        if &subscription == id
            && let ftll_protocol::StreamItem::Automations(all) = item
        {
            return *all;
        }
    }
}

/// Automation `wanted` once `ready` holds of it.
async fn automation_until(
    app: &mut Client,
    id: &RequestId,
    wanted: &auto::AutomationId,
    ready: impl Fn(&Automation) -> bool,
) -> Automation {
    loop {
        let all = next_all(app, id).await;
        if let Some(found) = all.get(wanted).filter(|a| ready(a)) {
            return found.clone();
        }
    }
}

async fn follow(app: &mut Client) -> RequestId {
    let id = RequestId("follow-automations".into());
    assert_eq!(
        app.request_as(id.clone(), Request::SubscribeAutomations).await,
        Ok(Reply::Subscribed)
    );
    next_all(app, &id).await;
    id
}

async fn create(app: &mut Client, project: &Project, draft: Draft) -> (auto::AutomationId, Option<String>) {
    let command = Command::Automation(auto::Command::Create {
        project: project.id.clone(),
        draft,
    });
    match app.command(command).await {
        Ok(Reply::Automation(auto::Reply::Created { automation, secret })) => (automation, secret),
        other => panic!("expected an automation, got {other:?}"),
    }
}

fn sent_to(daemon: &Daemon, prefix: &str) -> Vec<String> {
    daemon
        .backend
        .sent
        .lock()
        .unwrap()
        .iter()
        .filter(|text| text.starts_with(prefix))
        .cloned()
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_webhook_with_the_wrong_secret_is_refused_and_the_right_one_starts_its_thread_once() {
    let Fleet {
        commander,
        addr,
        mut app,
        project,
        two,
        _root: root,
        ..
    } = fleet().await;
    commander
        .loadouts()
        .set_keychain(ftll_keychain::Keychain::file(&root.path().join("keys")));
    let follow = follow(&mut app).await;
    let (hook, secret) = create(
        &mut app,
        &project,
        Draft {
            name: "Deploy finished".into(),
            trigger: Trigger::Webhook,
            action: Action::StartThread {
                template: Template {
                    brief: "Check the deploy".into(),
                    machine: Some("sat-2".into()),
                    ..Template::default()
                },
            },
        },
    )
    .await;
    let secret = secret.expect("a webhook's secret, shown once");
    assert_eq!(secret.len(), 64);
    let url = format!("http://{addr}/hooks/{hook}");
    let http = reqwest::Client::new();
    let post = |key: Option<&str>, auth: &str| {
        let mut request = http
            .post(&url)
            .header("authorization", format!("Bearer {auth}"))
            .body(r#"{"status":"green"}"#);
        if let Some(key) = key {
            request = request.header("idempotency-key", key);
        }
        request.send()
    };
    let wrong = post(Some("d-1"), "not-the-secret").await.unwrap();
    assert_eq!(wrong.status(), reqwest::StatusCode::UNAUTHORIZED);
    let unknown = http
        .post(format!("http://{addr}/hooks/a-0000000000000000"))
        .header("authorization", format!("Bearer {secret}"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        unknown.status(),
        reqwest::StatusCode::UNAUTHORIZED,
        "the same answer"
    );
    let right = post(Some("d-1"), &secret).await.unwrap();
    assert_eq!(right.status(), reqwest::StatusCode::ACCEPTED);
    let again = post(Some("d-1"), &secret).await.unwrap();
    assert_eq!(
        again.status(),
        reqwest::StatusCode::OK,
        "a resent delivery fires nothing more"
    );

    let fired = automation_until(&mut app, &follow, &hook, |a| {
        a.last().is_some_and(|f| f.state == FireState::Done)
    })
    .await;
    assert_eq!(fired.fires.len(), 1, "{:?}", fired.fires);
    let thread = fired.fires[0].thread.clone().unwrap();
    let machine = commander
        .read(move |core| core.thread_machine(&thread))
        .await
        .unwrap();
    assert_eq!(machine.as_str(), "sat-2");
    let briefs = sent_to(&two, "Check the deploy");
    assert_eq!(briefs.len(), 1, "{briefs:?}");
    assert!(briefs[0].contains(r#"{"status":"green"}"#), "{}", briefs[0]);
    // A refused call fired nothing; links still work on the same port.
    assert!(app.command(Command::ProjectList).await.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_finishing_starts_a_templated_thread_on_the_chosen_satellite() {
    let Fleet {
        commander,
        mut app,
        project,
        one,
        two,
        ..
    } = fleet().await;
    let follow = follow(&mut app).await;
    let (review, _) = create(
        &mut app,
        &project,
        Draft {
            name: "Review what finished".into(),
            trigger: Trigger::ThreadFinished {
                ending: Ending::Completed,
                thread: None,
            },
            action: Action::StartThread {
                template: Template {
                    title: Some("Review".into()),
                    brief: "Review the work".into(),
                    model: None,
                    machine: Some("sat-2".into()),
                },
            },
        },
    )
    .await;
    let work = super::create(&mut app, &project, "sat-1").await;
    let sent = app
        .command(Command::MessageSend {
            thread: work.id.clone(),
            text: "say done".into(),
            attachments: Vec::new(),
            delivery: Default::default(),
        })
        .await;
    assert!(matches!(sent, Ok(Reply::MessageSent { .. })), "{sent:?}");
    let fired = automation_until(&mut app, &follow, &review, |a| {
        a.last().is_some_and(|f| f.state == FireState::Done)
    })
    .await;
    let started = fired.fires[0].thread.clone().unwrap();
    assert!(
        fired.fires[0].reason.ends_with("finished"),
        "{:?}",
        fired.fires[0]
    );
    let on = commander
        .read({
            let started = started.clone();
            move |core| core.thread_machine(&started)
        })
        .await
        .unwrap();
    assert_eq!(on.as_str(), "sat-2");
    let briefs = sent_to(&two, "Review the work");
    assert_eq!(briefs.len(), 1);
    assert!(
        briefs[0].contains(work.id.as_str()) && briefs[0].contains("done"),
        "{}",
        briefs[0]
    );
    assert!(sent_to(&one, "Review the work").is_empty());
    // The started thread finishing (it answers "pong") fires nothing: its own automation's
    // threads never trigger it again.
    until("the review thread to finish its turn", async || {
        let started = started.clone();
        commander
            .read(move |core| {
                let store = core.mirror_store(core.thread_log(&started)?)?;
                let finished: i64 = store
                    .conn()
                    .query_row(
                        "SELECT count(*) FROM runs WHERE thread = ?1 AND status != 'running'",
                        [started.as_str()],
                        |r| r.get(0),
                    )
                    .ok()?;
                (finished > 0).then_some(())
            })
            .await
    })
    .await;
    let all = commander
        .read(|core| scheduler::snapshot(core, None))
        .await
        .unwrap();
    assert_eq!(all.get(&review).unwrap().fires.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agents_follow_up_fires_on_the_clock_and_one_waiting_on_an_event_is_cancelled_by_it() {
    let Fleet {
        commander,
        mut app,
        project,
        one,
        ..
    } = fleet().await;
    let follow = follow(&mut app).await;
    let agent_thread = super::create(&mut app, &project, "sat-1").await;
    let other = super::create(&mut app, &project, "sat-1").await;
    let (set, error) = agent(
        &mut app,
        &commander,
        &agent_thread,
        "project_hub",
        json!({ "action": "schedule_timer", "note": "check back on CI", "in_minutes": 5 }),
    )
    .await;
    assert!(!error, "{set}");
    let timer = auto::AutomationId(json_of(&set)["scheduled"]["timer"].as_str().unwrap().to_owned());
    let (waiting, error) = agent(
        &mut app,
        &commander,
        &agent_thread,
        "project_hub",
        json!({
            "action": "schedule_timer", "note": "nudge the other thread", "in_minutes": 60,
            "cancel_on": format!("thread_finished:{}", other.id)
        }),
    )
    .await;
    assert!(!error, "{waiting}");
    let cancelled = auto::AutomationId(
        json_of(&waiting)["scheduled"]["timer"]
            .as_str()
            .unwrap()
            .to_owned(),
    );
    let (listed, _) = agent(
        &mut app,
        &commander,
        &agent_thread,
        "project_hub",
        json!({ "action": "list_timers" }),
    )
    .await;
    assert_eq!(
        json_of(&listed)["timers"].as_array().unwrap().len(),
        2,
        "{listed}"
    );
    let owned = next_all(&mut app, &follow).await;
    assert_eq!(owned.get(&timer).unwrap().owner.as_ref(), Some(&agent_thread.id));

    // The other thread finishes: the timer waiting on it goes.
    app.command(Command::MessageSend {
        thread: other.id.clone(),
        text: "say finished".into(),
        attachments: Vec::new(),
        delivery: Default::default(),
    })
    .await
    .unwrap();
    loop {
        let all = next_all(&mut app, &follow).await;
        if all.get(&cancelled).is_none() {
            assert!(all.get(&timer).is_some());
            break;
        }
    }
    // Six minutes on, by the commander's clock: the first fires and the agent gets its note.
    let later = ftll_store::now() + 6 * 60_000;
    scheduler::set_clock(&commander, Some(later)).await;
    automation_until(&mut app, &follow, &timer, |a| {
        a.last().is_some_and(|f| f.state == FireState::Done)
    })
    .await;
    until("the agent to get its note", async || {
        (sent_to(&one, "check back on CI").len() == 1).then_some(())
    })
    .await;
    scheduler::set_clock(&commander, None).await;
}
