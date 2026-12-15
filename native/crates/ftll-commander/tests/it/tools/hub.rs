//! A project hub through a commander over real links: two satellites on the scripted backend, an
//! app following `subscribe_hub`, and the PM's agent launching a worker with `ftll_thread`.
//!
//! - Turning the hub on makes the PM on the least busy machine holding a checkout.
//! - A worker the PM launched on the other satellite finishing wakes the PM once, with a batch
//!   naming it.
//! - Before each turn, the PM's session carries the planner profile and the goal, the worker's
//!   carries the goal within the cap, and a thread of a project with no hub carries nothing.

use ftll_commander::hub;
use ftll_protocol::Request;
use ftll_protocol::hub::project::{CONTEXT_CAP, PLANNER_LINE};
use ftll_protocol::hub::{Hub, HubState, Role, Settings, WakeState};

use super::*;

/// The next hubs the app's subscription `id` sends.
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

/// The project's hub, once `ready` holds of it.
async fn hub_until(app: &mut Client, id: &RequestId, project: &Project, ready: impl Fn(&Hub) -> bool) -> Hub {
    loop {
        let hubs = next_hubs(app, id).await;
        if let Some(found) = hubs.get(&project.id).filter(|hub| ready(hub)) {
            return found.clone();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_swarm_makes_its_pm_where_it_should_and_a_worker_finishing_elsewhere_wakes_it_once() {
    let Fleet {
        commander,
        mut app,
        project,
        one,
        two,
        _root: root,
        ..
    } = fleet().await;
    // sat-2 is busy with a thread of another project, which has no hub.
    let other = add(&mut app, &folder(root.path(), "other"), "sat-2", None).await;
    let busy = create(&mut app, &other, "sat-2").await;
    let sent = app
        .command(Command::MessageSend {
            thread: busy.id.clone(),
            text: "hang".into(),
            attachments: Vec::new(),
            delivery: Default::default(),
        })
        .await;
    assert!(matches!(sent, Ok(Reply::MessageSent { .. })), "{sent:?}");
    until("sat-2 to report its run", async || {
        let machines = commander.read(|core| core.machines()).await;
        machines
            .iter()
            .any(|m| m.id.as_str() == "sat-2" && m.load.is_some_and(|l| l.running_runs > 0))
            .then_some(())
    })
    .await;

    let follow = RequestId("follow-hubs".into());
    assert_eq!(
        app.request_as(follow.clone(), Request::SubscribeHub).await,
        Ok(Reply::Subscribed)
    );
    assert!(next_hubs(&mut app, &follow).await.hubs.is_empty());
    let enable = Command::Hub(ftll_protocol::hub::Command::Enable {
        project: project.id.clone(),
        goal: Some("Ship the login page".into()),
        machine: None,
    });
    assert_eq!(app.command(enable).await, Ok(Reply::Accepted));
    let configure = Command::Hub(ftll_protocol::hub::Command::Configure {
        project: project.id.clone(),
        settings: Settings {
            coalesce_ms: Some(0),
            ..Settings::default()
        },
    });
    assert_eq!(app.command(configure).await, Ok(Reply::Accepted));
    let started = hub_until(&mut app, &follow, &project, |hub| hub.pm.is_some()).await;
    assert_eq!(
        started.machine.as_ref().map(MachineId::as_str),
        Some("sat-1"),
        "the least busy"
    );
    let pm_id = started.pm.clone().unwrap();
    assert!(
        one.orchestrator
            .read({
                let pm = pm_id.clone();
                move |s| s.thread(&pm)
            })
            .await
            .unwrap()
            .is_some()
    );

    // The PM's agent launches a worker on sat-2; the worker finishing wakes the PM.
    let pm = commander
        .read({
            let pm = pm_id.clone();
            move |core| hub::mirrored(core, &pm)
        })
        .await
        .unwrap();
    let (launched, error) = agent(
        &mut app,
        &commander,
        &pm,
        "thread",
        json!({ "action": "launch", "brief": "say done", "machine": "sat-2" }),
    )
    .await;
    assert!(!error, "{launched}");
    let worker = ThreadId(
        json_of(&launched)["launched"]["thread"]
            .as_str()
            .unwrap()
            .to_owned(),
    );
    let woken = hub_until(&mut app, &follow, &project, |hub| {
        hub.wakes.len() == 1 && hub.wakes[0].state == WakeState::Done && hub.state == HubState::Idle
    })
    .await;
    assert!(woken.pending.is_empty());
    assert_eq!(woken.wakes[0].sources, vec![worker.clone()]);
    let wakes: Vec<String> = one
        .backend
        .sent
        .lock()
        .unwrap()
        .iter()
        .filter(|text| text.starts_with("<ftll-wake"))
        .cloned()
        .collect();
    assert_eq!(wakes.len(), 1, "{wakes:?}");
    assert!(
        wakes[0].contains(worker.as_str()) && wakes[0].contains("done"),
        "{}",
        wakes[0]
    );

    // What each session carried.
    let session_of = async |daemon: &Daemon, thread: &ThreadId| {
        let thread = thread.clone();
        daemon
            .orchestrator
            .read(move |s| s.session(&thread))
            .await
            .unwrap()
            .unwrap()
    };
    let contexts_of = |daemon: &Daemon, session: &ftll_backend::SessionId| {
        daemon
            .backend
            .contexts
            .lock()
            .unwrap()
            .iter()
            .filter(|(s, _)| s == session)
            .map(|(_, context)| context.clone())
            .collect::<Vec<_>>()
    };
    let pm_session = session_of(&one, &pm_id).await;
    let pm_context = contexts_of(&one, &pm_session).last().cloned().flatten().unwrap();
    assert_eq!(pm_context.role, Role::Pm);
    assert!(pm_context.text.contains(PLANNER_LINE) && pm_context.text.contains("Ship the login page"));
    // Hub finish (H11): the delegation charter, Board first and workers in worktrees.
    assert!(
        pm_context.text.contains(hub::context::CHARTER),
        "{}",
        pm_context.text
    );
    let worker_session = session_of(&two, &worker).await;
    let worker_context = contexts_of(&two, &worker_session)
        .last()
        .cloned()
        .flatten()
        .unwrap();
    assert_eq!(worker_context.role, Role::Worker);
    assert!(worker_context.text.contains("Goal: Ship the login page"));
    assert!(worker_context.text.chars().count() <= CONTEXT_CAP);
    let busy_session = session_of(&two, &busy.id).await;
    let busy_contexts = contexts_of(&two, &busy_session);
    assert!(
        !busy_contexts.is_empty()
            && busy_contexts.iter().all(|c| c
                .as_ref()
                .is_some_and(|c| c.text == ftll_commander::hub::context::ISSUE_LINE)),
        "a thread with no hub carries only the issues line (I1): {busy_contexts:?}"
    );

    // Off keeps the PM; on again picks it up.
    let disable = Command::Hub(ftll_protocol::hub::Command::Disable {
        project: project.id.clone(),
    });
    assert_eq!(app.command(disable).await, Ok(Reply::Accepted));
    hub_until(&mut app, &follow, &project, |hub| hub.state == HubState::Off).await;
    let enable = Command::Hub(ftll_protocol::hub::Command::Enable {
        project: project.id.clone(),
        goal: None,
        machine: None,
    });
    assert_eq!(app.command(enable).await, Ok(Reply::Accepted));
    let back = hub_until(&mut app, &follow, &project, |hub| hub.enabled).await;
    assert_eq!(back.pm, Some(pm_id));
    assert_eq!(back.settings.goal.as_deref(), Some("Ship the login page"));
}

/// Every client watching hubs reads them again after each change, under the commander's lock: one
/// read serves them all (Q2). Three reads at once make one snapshot, so do three more while nothing
/// changed, and a change makes one more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn clients_watching_hubs_share_one_read_per_change() {
    let root = tempfile::tempdir().unwrap();
    let (commander, _addr, _serve) = crate::routing::commander(&root.path().join("commander"), None).await;
    let reads = || commander.hub_shared().reads();
    let before = reads();
    let (a, b, c) = tokio::join!(
        hub::read_hubs(&commander),
        hub::read_hubs(&commander),
        hub::read_hubs(&commander)
    );
    assert_eq!(reads(), before + 1, "three clients, one read");
    assert!(a.is_ok() && a == b && b == c, "each gets the same hubs");
    let _ = hub::read_hubs(&commander).await;
    assert_eq!(reads(), before + 1, "no change, no read");
    commander.hub_signal().bump();
    let (d, e) = tokio::join!(hub::read_hubs(&commander), hub::read_hubs(&commander));
    assert_eq!(reads(), before + 2, "a change, one read");
    assert!(d.is_ok() && d == e);
}

/// Hub migration step 3 (Q2): a commander from before it, with usage already recorded, gets totals
/// by project and role equal to summing every run, and runs recorded after it (one twice, as a
/// refeed does) keep them equal.
#[test]
fn usage_totals_backfill_and_follow_every_recorded_run() {
    let dir = tempfile::tempdir().unwrap();
    let before = ftll_store::Subject {
        name: hub::HUB.name,
        steps: &hub::HUB.steps[..2],
        legacy: &[],
    };
    let insert = |conn: &rusqlite::Connection, run: &str, project: &str, role: &str, input: i64| {
        conn.execute(
            "INSERT OR IGNORE INTO hub_usage (run, project, role, input, output, cost, at)
             VALUES (?1, ?2, ?3, ?4, 7, 0.25, 1)",
            rusqlite::params![run, project, role, input],
        )
        .unwrap();
    };
    {
        let store = ftll_store::Store::open(&dir.path().join("commander.sqlite"), &[&before]).unwrap();
        for n in 0..30 {
            insert(
                store.conn(),
                &format!("r{n}"),
                ["p-a", "p-b"][n % 2],
                ["pm", "worker", "dream"][n % 3],
                n as i64,
            );
        }
    }
    let core = ftll_commander::Core::open(dir.path()).unwrap();
    drop(core);
    let conn = rusqlite::Connection::open(dir.path().join("commander.sqlite")).unwrap();
    let totals = |conn: &rusqlite::Connection| -> Vec<(String, String, i64, i64, i64)> {
        conn.prepare("SELECT project, role, runs, input, output FROM hub_usage_totals ORDER BY project, role")
            .unwrap()
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let plain = |conn: &rusqlite::Connection| -> Vec<(String, String, i64, i64, i64)> {
        conn.prepare(
            "SELECT project, role, count(*), sum(input), sum(output) FROM hub_usage
              GROUP BY project, role ORDER BY project, role",
        )
        .unwrap()
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
    };
    assert_eq!(totals(&conn).len(), 6);
    assert_eq!(totals(&conn), plain(&conn), "backfilled");
    for n in 30..45 {
        insert(
            &conn,
            &format!("r{n}"),
            ["p-a", "p-c"][n % 2],
            ["pm", "worker"][n % 2],
            n as i64,
        );
    }
    insert(&conn, "r31", "p-c", "worker", 1_000);
    assert_eq!(
        totals(&conn),
        plain(&conn),
        "kept by the trigger, a run recorded once"
    );
}
