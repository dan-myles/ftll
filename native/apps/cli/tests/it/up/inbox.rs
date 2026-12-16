//! Drive an approval and a swarm question in one native Inbox.
//! Run scripts/e2e/macos.sh up::inbox::review_held_requests_and_return_to_threads.

use ftll_protocol::{Command, Reply, Request, StreamItem, queue};
use serde_json::json;
use tokio::time::timeout;

use super::WAIT;
use super::construct::{capture, fleet, open_desktop};
use super::swarm_ui::start_lead;
use crate::e2e_captain::project;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires a macOS desktop and ftll-desktop next to ftll"]
async fn review_held_requests_and_return_to_threads() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let (commander, sat, mut app, addr) = fleet(&root).await;
    let project = project(&mut app, &root.join("garden")).await;
    let Reply::Thread { thread } = app
        .command(Command::ThreadCreate {
            project: project.id,
            title: Some("Review the planting calendar".into()),
            model: None,
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("worker thread")
    };
    let lead = start_lead(&mut app, &thread).await;
    app.request(Request::SubscribeQueue).await.unwrap();
    app.command(Command::Queue(queue::Command::Pause {
        until: Some(ftll_store::now() + 3_600_000),
    }))
    .await
    .unwrap();
    let mut desktop = open_desktop(&root, addr).await;
    let ask = json!({
        "action":"notify_user","title":"Which beds should we plant first?",
        "options":["Herbs","Vegetables"],"recommended":0,
        "decision_card":{
            "context":"We have room for one bed this week.",
            "why_human":"Only you know what the kitchen needs.",
            "links":[{"kind":"source","label":"Planting calendar"}],
            "options":[{"label":"Herbs","consequence":"Start the basil."},
                       {"label":"Vegetables","consequence":"Start the carrots."}]
        }
    });
    for (thread, text) in [
        (thread.id, "ask".to_owned()),
        (lead, format!("tool project_hub {ask}")),
    ] {
        app.command(Command::MessageSend {
            thread,
            text,
            attachments: vec![],
            delivery: Default::default(),
        })
        .await
        .unwrap();
    }
    let (permission, question) = timeout(WAIT, async {
        loop {
            if let StreamItem::Queue(q) = app.next_item().await
                && let Some(permission) = q.entries.iter().find(|e| e.kind == queue::Kind::Approval)
                && let Some(question) = q
                    .entries
                    .iter()
                    .find(|e| e.title == "Which beds should we plant first?")
            {
                assert!(!permission.notify && !question.notify);
                break (permission.key.clone(), question.key.clone());
            }
        }
    })
    .await
    .expect("both requests held");
    desktop.log_until("ftll-desktop: Dock 2").await;
    desktop.click("main", "rail-inbox").await;
    desktop.click("main", "queue-held").await;
    capture(&mut desktop, "held-deliver", "inbox-held").await;
    desktop.click("main", "held-deliver").await;
    desktop.click("main", "queue-brief-read").await;
    capture(&mut desktop, "brief-needs-you", "inbox-brief").await;
    desktop.click("main", "queue-brief-page-dismiss").await;
    desktop.click("main", &format!("queue-{permission}")).await;
    desktop.click("main", "always-per_1").await;
    desktop.click("main", "approve-per_1").await;
    capture(&mut desktop, "permission-send-per_1", "inbox-approval").await;
    assert!(sat.backend.answered.lock().unwrap().is_empty());
    desktop.click("main", "permission-send-per_1").await;
    desktop.click("main", &format!("option-{question}-0-1")).await;
    let submit = format!("submit-{question}");
    capture(&mut desktop, &submit, "inbox-swarm").await;
    desktop.click("main", &submit).await;
    capture(&mut desktop, "queue-back", "inbox-clear").await;
    desktop.click("main", "queue-back").await;
    timeout(WAIT, async {
        while sat.backend.answered.lock().unwrap().is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("satellite received the approval");
    assert_eq!(*sat.backend.answered.lock().unwrap(), ["per_1 Once"]);
    let answer = commander
        .read(|core| {
            ftll_commander::hub::outbox::notices(core)
                .unwrap()
                .into_iter()
                .find(|n| n.title == "Which beds should we plant first?")
                .and_then(|n| n.answer)
        })
        .await;
    assert_eq!(answer.as_deref(), Some("Vegetables"));
    println!("Inbox delivered one Allow once and the second answer, Vegetables.");
    desktop.quit().await;
}
