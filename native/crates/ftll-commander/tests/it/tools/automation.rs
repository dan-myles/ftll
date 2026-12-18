//! Automations through a commander over real links (H6 evidence, `docs/COMMANDER.md` §7.2): two
//! satellites on the scripted backend and an app following `subscribe_automations`.
//!
//! - A webhook with the wrong secret is refused; the right one fires once per delivery id, and
//!   its thread starts on the satellite the automation names.

use ftll_protocol::Request;
use ftll_protocol::automation::{
    self as auto, Action, Automation, Automations, Draft, FireState, Template, Trigger,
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
