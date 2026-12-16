//! Batches (unit H10) through a commander over real links: two satellites on the scripted
//! backend and an app following `subscribe_hub`.
//!
//! A named swarm's 12-item batch, four at a time, uses both machines and never has more than four
//! at work. Satellite 2 goes away while its items run: once it has been gone the policy's
//! `lost_after_s`, they are tried again on satellite 1, and the batch settles once, with one
//! `batch_settled` in the swarm's inbox (none of its threads one by one) and a report holding
//! every item.

use ftll_protocol::Request;
use ftll_protocol::captain::{self as named, CaptainId, RunsOn};
use ftll_protocol::hub::{Hubs, InboxKind, Settings};
use ftll_protocol::swarm::{
    self as wire, Batch, BatchId, Collect, ItemSpec, ItemState, Owner, Placement, Retry,
};

use super::*;

async fn next_hubs(app: &mut Client, id: &RequestId) -> Hubs {
    loop {
        let (subscription, item) = app.next_stream_within(WAIT).await;
        if &subscription == id
            && let ftll_protocol::StreamItem::Hub(hubs) = item
        {
            return *hubs;
        }
    }
}

/// Follows the stream until `ready` holds of batch `id`, noting the most items it ever had at work.
async fn batch_until(
    app: &mut Client,
    follow: &RequestId,
    id: &BatchId,
    peak: &mut usize,
    ready: impl Fn(&Batch) -> bool,
) -> Batch {
    loop {
        let hubs = next_hubs(app, follow).await;
        if let Some(found) = hubs.batches.iter().find(|b| &b.id == id) {
            let at_work = found.items.iter().filter(|i| i.state.at_work()).count();
            *peak = (*peak).max(at_work);
            if ready(found) {
                return found.clone();
            }
        }
    }
}

fn on(item: &wire::Item, machine: &str) -> bool {
    item.machine.as_ref().map(MachineId::as_str) == Some(machine)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_over_two_satellites_holds_four_at_work_retries_a_lost_machines_items_and_settles_once() {
    let Fleet {
        _root,
        commander,
        mut app,
        project,
        two_uplink,
        ..
    } = fleet().await;
    let follow = RequestId("follow-hubs".into());
    assert_eq!(
        app.request_as(follow.clone(), Request::SubscribeHub).await,
        Ok(Reply::Subscribed)
    );
    let fanout = CaptainId("fanout".into());
    let made = app
        .command(Command::Captain(named::Command::Create {
            repositories: Vec::new(),
            captain: fanout.clone(),
            project: project.id.clone(),
            name: "Fan-out".into(),
            settings: Box::new(Settings {
                machine: Some("sat-1".into()),
                ..Settings::default()
            }),
            runs_on: RunsOn::Any,
        }))
        .await;
    assert_eq!(made, Ok(Reply::Accepted));
    // The first four start first, two on each machine, and run long enough to be caught there.
    let items: Vec<ItemSpec> = (0..12)
        .map(|i| ItemSpec {
            project: None,
            key: format!("k{i}"),
            input: None,
            brief: (i < 4).then(|| "drip 600".to_owned()),
        })
        .collect();
    let launch = wire::Launch {
        batch: "fan-12".into(),
        project: project.id.clone(),
        owner: Owner::Named {
            captain: fanout.clone(),
        },
        title: "Twelve keys".into(),
        brief: "say answer-{key}".into(),
        items,
        models: Vec::new(),
        placement: Placement::Any,
        max_parallel: 4,
        retry: Retry {
            attempts: 2,
            failed: true,
            lost_after_s: 1,
        },
        collect: Collect::Report,
        stages: Vec::new(),
        worktree: false,
    };
    let id = launch.batch.clone();
    let command = Command::Swarm(wire::Command::Launch(Box::new(launch)));
    assert_eq!(app.command(command.clone()).await, Ok(Reply::Accepted));
    // The same launch again changes nothing.
    assert_eq!(app.command(command).await, Ok(Reply::Accepted));

    let mut peak = 0;
    let caught = batch_until(&mut app, &follow, &id, &mut peak, |b| {
        b.items
            .iter()
            .any(|i| i.state == ItemState::Running && on(i, "sat-2"))
            && b.items
                .iter()
                .any(|i| i.state == ItemState::Running && on(i, "sat-1"))
    })
    .await;
    // Running there: tried again. Only placed there, not started: placed again on the same try.
    let lost: Vec<String> = caught
        .items
        .iter()
        .filter(|i| on(i, "sat-2") && i.state == ItemState::Running)
        .map(|i| i.key.clone())
        .collect();
    assert!(!lost.is_empty(), "both machines at work: {caught:#?}");
    // Satellite 2 goes away mid-run.
    two_uplink.abort();
    offline(&commander, "sat-2").await;

    let settled = batch_until(&mut app, &follow, &id, &mut peak, Batch::settled).await;
    assert!(peak <= 4, "{peak} items were at work at once");
    assert_eq!(settled.rollup().done, 12, "{settled:#?}");
    for item in &settled.items {
        assert!(
            on(item, "sat-1"),
            "with sat-2 gone every item ends on sat-1: {item:?}"
        );
    }
    for key in &lost {
        let item = settled.items.iter().find(|i| &i.key == key).unwrap();
        assert_eq!(item.attempt, 2, "{key} was tried again: {item:?}");
    }
    let audit = commander.read(ftll_commander::swarm::audit).await.unwrap();
    assert_eq!(audit.inbox, vec!["batch:fan-12".to_owned()], "one inbox event");
    assert_eq!(
        audit.settled_events,
        vec!["fan-12".to_owned()],
        "one settled event"
    );
    // The swarm heard of the batch once, and of none of its threads one by one; they joined it.
    let swarm = loop {
        let hubs = next_hubs(&mut app, &follow).await;
        let swarm = hubs.captain(&fanout).cloned().unwrap();
        if swarm.crew.len() >= 12 {
            break swarm;
        }
    };
    let pending: Vec<_> = swarm.pending.iter().map(|e| e.kind).collect();
    assert!(
        !pending.contains(&InboxKind::ThreadCompleted) && !pending.contains(&InboxKind::ThreadFailed),
        "{pending:?}"
    );
    // The report holds every item and its answer.
    let report = app
        .command(Command::Swarm(wire::Command::Report { batch: id.clone() }))
        .await;
    let Ok(Reply::Swarm(wire::Reply::Report { text, .. })) = report else {
        panic!("{report:?}");
    };
    for i in 0..12 {
        assert!(text.contains(&format!("## k{i} ")), "k{i} in {text}");
    }
    assert!(text.contains("answer-k11"), "{text}");
    // Cancelling a settled batch changes nothing.
    assert_eq!(
        app.command(Command::Swarm(wire::Command::Cancel { batch: id }))
            .await,
        Ok(Reply::Accepted)
    );

    // An agent's launch belongs to its own swarm, from the link: a thread in no swarm is
    // refused; one of the swarm's agents launches for it, whatever swarm it names.
    let plain = create(&mut app, &project, "sat-1").await;
    let ask = json!({
        "action": "launch",
        "title": "From an agent",
        "brief": "say {key}",
        "items": ["x"],
        "captain": "somebody-else",
    });
    let (text, error) = agent(&mut app, &commander, &plain, "swarm", ask.clone()).await;
    assert!(error && text.contains("Only a swarm"), "{text}");
    let added = app
        .command(Command::Captain(named::Command::CrewAdd {
            captain: fanout.clone(),
            thread: plain.id.clone(),
        }))
        .await;
    assert_eq!(added, Ok(Reply::Accepted));
    let (text, error) = agent(&mut app, &commander, &plain, "swarm", ask).await;
    assert!(!error, "{text}");
    let launched = json_of(&text)["batch"].as_str().unwrap().to_owned();
    let theirs = loop {
        let hubs = next_hubs(&mut app, &follow).await;
        if let Some(found) = hubs.batches.iter().find(|b| b.id.as_str() == launched) {
            break found.clone();
        }
    };
    assert_eq!(
        theirs.owner,
        Owner::Named {
            captain: fanout.clone()
        }
    );
    assert_eq!(theirs.by, plain.id.to_string());
}
