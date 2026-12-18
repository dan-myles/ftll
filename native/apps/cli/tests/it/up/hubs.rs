use super::WAIT;
use crate::e2e_composer::snapshot;
use ftll_protocol::hub::{self, Hubs, Settings, WorkerPreferences};
use ftll_protocol::{Command, ProjectId, StreamItem, ThreadId};
use ftll_testkit::Client;

pub(super) async fn hubs(watch: &mut Client, condition: impl Fn(&Hubs) -> bool) -> Hubs {
    tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Hub(h) = watch.next_item().await
                && condition(&h)
            {
                break *h;
            }
        }
    })
    .await
    .expect("hub update")
}

pub(super) async fn enable(
    app: &mut Client,
    watch: &mut Client,
    project: &ProjectId,
    model: &str,
    builder: &str,
    reviewer: &str,
) -> ThreadId {
    let goal =
        "Follow explicit user requests. Acknowledge background updates with OK and use no tools on a wake.";
    app.command(Command::Hub(hub::Command::Enable {
        project: project.clone(),
        machine: None,
        goal: Some(goal.into()),
    }))
    .await
    .unwrap();
    app.command(Command::Hub(hub::Command::Configure {
        project: project.clone(),
        settings: Settings {
            model: Some(model.into()),
            coalesce_ms: Some(600_000),
            worker_preferences: Some(Box::new(WorkerPreferences {
                implementation: Some(builder.into()),
                review: Some(reviewer.into()),
            })),
            ..Default::default()
        },
    }))
    .await
    .unwrap();
    let h = hubs(watch, |h| {
        h.get(project)
            .is_some_and(|p| p.pm.is_some() && p.settings.worker_preferences.is_some())
    })
    .await;
    let pm = h.get(project).unwrap().pm.clone().unwrap();
    app.command(Command::ThreadConfigure {
        thread: pm.clone(),
        model: Some(model.into()),
        variant: None,
    })
    .await
    .unwrap();
    snapshot(app, &pm).await;
    pm
}
