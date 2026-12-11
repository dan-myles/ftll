//! Swarms across projects (H11) over real links: two projects' orchestrators message each other,
//! one sets up a third project's swarm, and a swarm's worker models apply to what it launches.
//!
//! - A message is one inbox event in the other project, whatever a retry under its `dedupe` key
//!   does; the answer is hop 2; answering the answer (hop 3) is refused; a project that turned
//!   messages off refuses them; `list_hubs` names both swarms.
//! - `bootstrap_project` under a key seeds the goal, rules, notes, a pinned artifact and two tasks;
//!   retried with the key, even after losing its kept result as a crash would, it creates nothing
//!   twice; under another key it is refused.
//! - A worker the orchestrator launches without a model runs on the swarm's implementation model,
//!   or its review model for `purpose: review`.

use ftll_commander::hub;
use ftll_protocol::hub::{Hub, Settings};
use ftll_protocol::{ProjectId, Request};

use super::*;

async fn next_hubs(app: &mut Client, id: &RequestId) -> ftll_protocol::hub::Hubs {
    loop {
        let (subscription, item) = app.next_stream_within(WAIT).await;
        if &subscription == id
            && let ftll_protocol::StreamItem::Hub(hubs) = item
        {
            return *hubs;
        }
    }
}

async fn hub_until(
    app: &mut Client,
    id: &RequestId,
    project: &ProjectId,
    ready: impl Fn(&Hub) -> bool,
) -> Hub {
    loop {
        let hubs = next_hubs(app, id).await;
        if let Some(found) = hubs.get(project).filter(|hub| ready(hub)) {
            return found.clone();
        }
    }
}

async fn swarm_on(
    app: &mut Client,
    commander: &Commander,
    follow: &RequestId,
    project: &ProjectId,
    settings: Settings,
) -> Thread {
    let enable = Command::Hub(ftll_protocol::hub::Command::Enable {
        project: project.clone(),
        goal: Some(format!("Goal of {project}")),
        machine: Some("sat-1".into()),
    });
    assert_eq!(app.command(enable).await, Ok(Reply::Accepted));
    let configure = Command::Hub(ftll_protocol::hub::Command::Configure {
        project: project.clone(),
        settings,
    });
    assert_eq!(app.command(configure).await, Ok(Reply::Accepted));
    let pm = hub_until(app, follow, project, |hub| hub.pm.is_some())
        .await
        .pm
        .unwrap();
    until("the orchestrator in the mirror", async || {
        let pm = pm.clone();
        commander.read(move |core| hub::mirrored(core, &pm)).await
    })
    .await
}

/// Inbox events of `project` that came from another project, as `(id, detail)`.
async fn messages_in(commander: &Commander, project: &ProjectId) -> Vec<(u64, String)> {
    let project = project.clone();
    commander
        .read(move |core| hub::federation::received(core, &project))
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn orchestrators_message_two_hops_at_most_and_a_retried_bootstrap_creates_nothing_twice() {
    let Fleet {
        commander,
        mut app,
        project,
        _root: root,
        ..
    } = fleet().await;
    let other = add(&mut app, &folder(root.path(), "other"), "sat-1", None).await;
    let fresh = add(&mut app, &folder(root.path(), "fresh"), "sat-1", None).await;
    let follow = RequestId("follow-hubs".into());
    assert_eq!(
        app.request_as(follow.clone(), Request::SubscribeHub).await,
        Ok(Reply::Subscribed)
    );
    let models = Settings {
        // Messages gather for an hour: nothing wakes either orchestrator while the test talks.
        coalesce_ms: Some(60 * 60 * 1000),
        worker_preferences: Some(Box::new(ftll_protocol::hub::WorkerPreferences {
            implementation: Some("scripted/builder".into()),
            review: Some("scripted/reviewer".into()),
        })),
        ..Settings::default()
    };
    let one = swarm_on(&mut app, &commander, &follow, &project.id, models).await;
    let quiet = Settings {
        coalesce_ms: Some(60 * 60 * 1000),
        ..Settings::default()
    };
    let two = swarm_on(&mut app, &commander, &follow, &other.id, quiet).await;

    let (listed, error) = agent(
        &mut app,
        &commander,
        &one,
        "project_hub",
        json!({ "action": "list_hubs" }),
    )
    .await;
    assert!(!error, "{listed}");
    assert_eq!(
        json_of(&listed)["hubs"].as_array().map(Vec::len),
        Some(2),
        "{listed}"
    );

    // A message, and its retry under the same key: one event.
    let message = json!({
        "action": "message_project", "project": other.id, "subject": "The login API changed",
        "body": "POST /login takes an email now.", "dedupe": "login-api"
    });
    let (sent, error) = agent(&mut app, &commander, &one, "project_hub", message.clone()).await;
    assert!(!error, "{sent}");
    assert_eq!(
        (
            json_of(&sent)["delivered"].as_bool(),
            json_of(&sent)["hop"].as_u64()
        ),
        (Some(true), Some(1))
    );
    let (again, error) = agent(&mut app, &commander, &one, "project_hub", message).await;
    assert!(!error, "{again}");
    assert_eq!(json_of(&again)["delivered"], json!(false), "{again}");
    let received = messages_in(&commander, &other.id).await;
    assert_eq!(received.len(), 1, "{received:?}");
    let (first, detail) = received[0].clone();
    assert!(
        detail.contains("hop 1 of 2") && detail.contains("POST /login"),
        "{detail}"
    );

    // The answer is hop 2; answering the answer would be hop 3, and is refused.
    let (answer, error) = agent(
        &mut app,
        &commander,
        &two,
        "project_hub",
        json!({ "action": "message_project", "project": project.id, "subject": "Thanks", "reply_to": first }),
    )
    .await;
    assert!(!error, "{answer}");
    assert_eq!(json_of(&answer)["hop"], json!(2));
    let back = messages_in(&commander, &project.id).await;
    let (answered, _) = back[0].clone();
    let (third, error) = agent(
        &mut app,
        &commander,
        &one,
        "project_hub",
        json!({ "action": "message_project", "project": other.id, "subject": "And", "reply_to": answered }),
    )
    .await;
    assert!(error && third.contains("hop 3"), "{third}");
    assert_eq!(messages_in(&commander, &other.id).await.len(), 1);

    // A project that turned messages off refuses them.
    let off = Command::Hub(ftll_protocol::hub::Command::Configure {
        project: other.id.clone(),
        settings: Settings {
            accept_messages: Some(false),
            ..Settings::default()
        },
    });
    assert_eq!(app.command(off).await, Ok(Reply::Accepted));
    let (refused, error) = agent(
        &mut app,
        &commander,
        &one,
        "project_hub",
        json!({ "action": "message_project", "project": other.id, "subject": "Still there?" }),
    )
    .await;
    assert!(error && refused.contains("doesn't take messages"), "{refused}");

    // A bootstrap, retried under its key: nothing twice, even with its kept result lost.
    let boot = json!({
        "action": "bootstrap_project", "project": fresh.id, "goal": "Ship the docs site",
        "instructions": "Write in plain English.", "memory": "The site is built with Zola.",
        "artifacts": [{ "slug": "plan", "title": "Plan", "content": "# Plan\n\nThree pages." }],
        "tasks": [{ "title": "Draft the home page", "priority": 1 }, { "title": "Draft the FAQ", "labels": ["docs"] }],
        "dedupe": "docs-v1"
    });
    let (made, error) = agent(&mut app, &commander, &one, "project_hub", boot.clone()).await;
    assert!(!error, "{made}");
    assert_eq!(json_of(&made)["tasks"], json!([1, 2]), "{made}");
    let fresh_id = fresh.id.clone();
    commander
        .read(move |core| hub::bootstrap::forget_result(core, &fresh_id))
        .await
        .unwrap();
    let (resumed, error) = agent(&mut app, &commander, &one, "project_hub", boot.clone()).await;
    assert!(!error, "{resumed}");
    assert_eq!(json_of(&resumed)["tasks"], json!([1, 2]), "{resumed}");
    let (replayed, error) = agent(&mut app, &commander, &one, "project_hub", boot.clone()).await;
    assert!(!error && json_of(&replayed) == json_of(&resumed), "{replayed}");
    let fresh_id = fresh.id.clone();
    let counts = commander
        .read(move |core| hub::bootstrap::seeded(core, &fresh_id))
        .await
        .unwrap();
    assert_eq!(
        counts,
        (2, 1, 1, 1),
        "tasks, artifacts, rules revisions, bootstrap wakes"
    );
    let mut other_key = boot;
    other_key["dedupe"] = json!("docs-v2");
    let (refused, error) = agent(&mut app, &commander, &one, "project_hub", other_key).await;
    assert!(error && refused.contains("bootstrapped already"), "{refused}");
    let seeded = hub_until(&mut app, &follow, &fresh.id, |hub| hub.enabled).await;
    assert_eq!(seeded.settings.goal.as_deref(), Some("Ship the docs site"));

    // Worker models: the implementation model by default, the review model for a review.
    for (purpose, model) in [
        ("implementation", "scripted/builder"),
        ("review", "scripted/reviewer"),
    ] {
        let (launched, error) = agent(
            &mut app,
            &commander,
            &one,
            "thread",
            json!({ "action": "launch", "brief": "say done", "purpose": purpose }),
        )
        .await;
        assert!(!error, "{launched}");
        let worker = ThreadId(
            json_of(&launched)["launched"]["thread"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
        let got = until("the worker in the mirror", async || {
            let worker = worker.clone();
            commander.read(move |core| hub::mirrored(core, &worker)).await
        })
        .await;
        assert_eq!(got.model.as_deref(), Some(model), "{purpose}");
    }
}
