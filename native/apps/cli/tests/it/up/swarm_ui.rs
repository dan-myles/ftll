use ftll_protocol::hub::{self, Settings};
use ftll_protocol::{Command, Request, StreamItem, Thread};
use ftll_testkit::Client;

use super::WAIT;

pub(super) async fn start_lead(app: &mut Client, thread: &Thread) -> ftll_protocol::ThreadId {
    let project = thread.project.clone();
    app.request(Request::SubscribeHub).await.unwrap();
    app.command(Command::Hub(hub::Command::Enable {
        project: project.clone(),
        machine: None,
        goal: Some("Review release notes. Only use the tools requested by the user.".into()),
    }))
    .await
    .unwrap();
    app.command(Command::Hub(hub::Command::Configure {
        project: project.clone(),
        settings: Settings {
            model: thread.model.clone(),
            coalesce_ms: Some(600_000),
            ..Default::default()
        },
    }))
    .await
    .unwrap();
    let lead = tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Hub(hubs) = app.next_item().await
                && let Some(pm) = hubs.get(&project).and_then(|h| h.pm.clone())
            {
                break pm;
            }
        }
    })
    .await
    .expect("project lead");
    app.command(Command::ThreadConfigure {
        thread: lead.clone(),
        model: thread.model.clone(),
        variant: None,
    })
    .await
    .unwrap();
    lead
}
