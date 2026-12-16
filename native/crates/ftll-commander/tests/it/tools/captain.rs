//! Named swarms (captains, unit H7) through a commander over real links: two satellites on the
//! scripted backend and an app following `subscribe_hub`.
//!
//! - A named swarm whose threads run on sat-2 launches three threads without naming a machine;
//!   all three run on sat-2, and each finishing reaches its inbox and wakes it once.
//! - Its session carries the planner profile; each crew thread's carries `CREW.md`.
//! - A crew thread may read `CREW.md` from the Drive and not write it; its waiting on the user
//!   reaches the inbox; the swarm's Board tasks carry its label.
//! - A promoted thread keeps its transcript and runs under the planner profile from its next
//!   turn; deleting that swarm removes its thread from its machine; demoting the first leaves its
//!   thread an ordinary one.

use ftll_protocol::captain::{self as wire, Captain, CaptainId, RunsOn};
use ftll_protocol::hub::project::PLANNER_LINE;
use ftll_protocol::hub::{Hubs, InboxKind, Role, Settings, WakeState};
use ftll_protocol::{Request, ThreadStatus};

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

async fn captain_until(
    app: &mut Client,
    follow: &RequestId,
    id: &CaptainId,
    ready: impl Fn(&Captain) -> bool,
) -> Captain {
    loop {
        let hubs = next_hubs(app, follow).await;
        if let Some(found) = hubs.captain(id).filter(|c| ready(c)) {
            return found.clone();
        }
    }
}

fn captain(command: wire::Command) -> Command {
    Command::Captain(command)
}

async fn session_context(daemon: &Daemon, thread: &ThreadId) -> Option<ftll_protocol::hub::Context> {
    let id = thread.clone();
    let session = daemon
        .orchestrator
        .read(move |s| s.session(&id))
        .await
        .unwrap()
        .unwrap();
    daemon
        .backend
        .contexts
        .lock()
        .unwrap()
        .iter()
        .filter(|(s, _)| s == &session)
        .map(|(_, context)| context.clone())
        .next_back()
        .flatten()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_named_swarm_runs_its_threads_where_it_says_hears_them_and_hands_them_its_rules() {
    let Fleet {
        _root,
        commander,
        mut app,
        project,
        one,
        two,
        ..
    } = fleet().await;
    let follow = RequestId("follow-hubs".into());
    assert_eq!(
        app.request_as(follow.clone(), Request::SubscribeHub).await,
        Ok(Reply::Subscribed)
    );
    let parity = CaptainId("parity".into());
    let make = captain(wire::Command::Create {
        repositories: Vec::new(),
        captain: parity.clone(),
        project: project.id.clone(),
        name: "Parity".into(),
        settings: Box::new(Settings {
            goal: Some("Close the parity gaps".into()),
            machine: Some("sat-1".into()),
            // Long enough that all three threads finish before the first wake.
            coalesce_ms: Some(600_000),
            ..Settings::default()
        }),
        runs_on: RunsOn::Machines {
            machines: vec!["sat-2".into()],
        },
    });
    assert_eq!(app.command(make.clone()).await, Ok(Reply::Accepted));
    // The same create again changes nothing; another under the same id is refused.
    assert_eq!(app.command(make).await, Ok(Reply::Accepted));
    let other = app
        .command(captain(wire::Command::Create {
            repositories: Vec::new(),
            captain: parity.clone(),
            project: project.id.clone(),
            name: "Something else".into(),
            settings: Default::default(),
            runs_on: RunsOn::Any,
        }))
        .await;
    assert!(
        matches!(other, Err(ref e) if e.code == ftll_protocol::ErrorCode::Conflict),
        "{other:?}"
    );
    let started = captain_until(&mut app, &follow, &parity, |c| c.thread.is_some()).await;
    assert_eq!(started.machine.as_ref().map(MachineId::as_str), Some("sat-1"));
    let lead_id = started.thread.clone().unwrap();

    // Its rules for its threads.
    let written = app
        .command(captain(wire::Command::DriveWrite {
            captain: parity.clone(),
            path: "CREW.md".into(),
            text: "Always run the parity checker before you report.".into(),
            expected_revision: 0,
        }))
        .await;
    assert!(
        matches!(
            written,
            Ok(Reply::Captain(wire::Reply::Written { revision: 1, .. }))
        ),
        "{written:?}"
    );
    let stale = app
        .command(captain(wire::Command::DriveWrite {
            captain: parity.clone(),
            path: "CREW.md".into(),
            text: "stale".into(),
            expected_revision: 0,
        }))
        .await;
    assert!(
        matches!(stale, Err(ref e) if e.code == ftll_protocol::ErrorCode::Conflict),
        "{stale:?}"
    );

    // Three threads, no machine named: all on sat-2.
    let lead = commander
        .read({
            let lead = lead_id.clone();
            move |core| ftll_commander::hub::mirrored(core, &lead)
        })
        .await
        .unwrap();
    let mut crew = Vec::new();
    for n in 0..3 {
        let (launched, error) = agent(
            &mut app,
            &commander,
            &lead,
            "thread",
            json!({ "action": "launch", "brief": format!("say done {n}") }),
        )
        .await;
        assert!(!error, "{launched}");
        let launched = json_of(&launched);
        assert_eq!(launched["launched"]["machine"], "sat-2", "{launched}");
        crew.push(ThreadId(
            launched["launched"]["thread"].as_str().unwrap().to_owned(),
        ));
    }
    let heard = captain_until(&mut app, &follow, &parity, |c| {
        c.crew.len() == 3 && c.pending.len() == 3
    })
    .await;
    assert!(heard.pending.iter().all(|e| e.kind == InboxKind::ThreadCompleted
        && e.machine.as_ref().map(MachineId::as_str) == Some("sat-2")));
    // Let it wake now: one wake, naming all three.
    assert_eq!(
        app.command(captain(wire::Command::Configure {
            captain: parity.clone(),
            name: None,
            settings: Box::new(Settings {
                coalesce_ms: Some(0),
                ..Settings::default()
            }),
            runs_on: None,
        }))
        .await,
        Ok(Reply::Accepted)
    );
    let woken = captain_until(&mut app, &follow, &parity, |c| {
        c.wakes.len() == 1 && c.wakes[0].state == WakeState::Done
    })
    .await;
    let mut sources = woken.wakes[0].sources.clone();
    sources.sort();
    let mut expected = crew.clone();
    expected.sort();
    assert_eq!(sources, expected);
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
        crew.iter().all(|thread| wakes[0].contains(thread.as_str())),
        "{}",
        wakes[0]
    );

    // The planner profile on its session; CREW.md on every crew thread's.
    let lead_context = session_context(&one, &lead_id).await.unwrap();
    assert_eq!(lead_context.role, Role::Captain);
    assert!(lead_context.planner() && lead_context.text.contains(PLANNER_LINE));
    assert!(lead_context.text.contains("Close the parity gaps"));
    for thread in &crew {
        let context = session_context(&two, thread).await.unwrap();
        assert_eq!(context.role, Role::Crew);
        assert!(!context.planner());
        assert!(
            context
                .text
                .contains("Always run the parity checker before you report."),
            "{}",
            context.text
        );
    }

    // A crew thread reads CREW.md and may not write it; the lead writes its notes.
    let member = commander
        .read({
            let thread = crew[0].clone();
            move |core| ftll_commander::hub::mirrored(core, &thread)
        })
        .await
        .unwrap();
    let (read, error) = agent(
        &mut app,
        &commander,
        &member,
        "captain_drive",
        json!({ "action": "read", "path": "CREW.md" }),
    )
    .await;
    assert!(
        !error && json_of(&read)["text"] == "Always run the parity checker before you report.",
        "{read}"
    );
    let (refused, error) = agent(
        &mut app,
        &commander,
        &member,
        "captain_drive",
        json!({ "action": "write", "path": "CREW.md", "text": "mine now", "expected_revision": 1 }),
    )
    .await;
    assert!(error, "{refused}");
    let (noted, error) = agent(
        &mut app,
        &commander,
        &lead,
        "captain_drive",
        json!({ "action": "append", "path": "NOTES.md", "text": "Three checks out on sat-2." }),
    )
    .await;
    assert!(!error && json_of(&noted)["revision"] == 1, "{noted}");
    // Its Board tasks are its issues.
    let (task, error) = agent(
        &mut app,
        &commander,
        &lead,
        "project_board",
        json!({ "action": "create_task", "title": "Port the diff view" }),
    )
    .await;
    assert!(!error, "{task}");
    let issues = captain_until(&mut app, &follow, &parity, |c| c.issues == 1).await;
    assert_eq!(issues.drive.files, 2);

    // A thread added by hand that waits on the user reaches the inbox too.
    assert_eq!(
        app.command(captain(wire::Command::Configure {
            captain: parity.clone(),
            name: None,
            settings: Box::new(Settings {
                coalesce_ms: Some(600_000),
                ..Default::default()
            }),
            runs_on: None,
        }))
        .await,
        Ok(Reply::Accepted)
    );
    let plain = create(&mut app, &project, "sat-1").await;
    assert_eq!(
        app.command(captain(wire::Command::CrewAdd {
            captain: parity.clone(),
            thread: plain.id.clone(),
        }))
        .await,
        Ok(Reply::Accepted)
    );
    assert!(matches!(
        app.command(Command::MessageSend {
            thread: plain.id.clone(),
            text: "question".into(),
            attachments: Vec::new(),
            delivery: Default::default(),
        })
        .await,
        Ok(Reply::MessageSent { .. })
    ));
    let member_status = |c: &Captain| c.crew.iter().find(|w| w.thread == plain.id).map(|w| w.status);
    let asked = captain_until(&mut app, &follow, &parity, |c| {
        c.pending
            .iter()
            .any(|e| e.kind == InboxKind::ThreadWaiting && e.thread.as_ref() == Some(&plain.id))
    })
    .await;
    assert_eq!(member_status(&asked), Some(ThreadStatus::NeedsInput));
    assert_eq!(
        app.command(Command::QuestionRespond {
            thread: plain.id.clone(),
            request: "frm_1".into(),
            answers: Some(ftll_protocol::Answers::from([(
                "q0".into(),
                vec!["Green".into()]
            )])),
            files: Default::default(),
        })
        .await,
        Ok(Reply::Accepted)
    );
    captain_until(&mut app, &follow, &parity, |c| {
        member_status(c) == Some(ThreadStatus::Running)
    })
    .await;
    assert_eq!(
        app.command(captain(wire::Command::CrewRelease {
            captain: parity.clone(),
            thread: plain.id.clone(),
        }))
        .await,
        Ok(Reply::Accepted)
    );
    captain_until(&mut app, &follow, &parity, |c| {
        !c.crew.iter().any(|w| w.thread == plain.id)
    })
    .await;

    // A thread with a transcript, promoted: same thread, same transcript, planner from now on.
    let veteran = create(&mut app, &project, "sat-1").await;
    assert!(matches!(
        app.command(Command::MessageSend {
            thread: veteran.id.clone(),
            text: "say I know where the bodies are buried".into(),
            attachments: Vec::new(),
            delivery: Default::default(),
        })
        .await,
        Ok(Reply::MessageSent { .. })
    ));
    let items_before = until("the veteran's reply", async || {
        let thread = veteran.id.clone();
        let items = one
            .orchestrator
            .read(move |s| s.thread_snapshot(&thread))
            .await
            .unwrap()
            .unwrap()
            .items;
        (items.len() >= 2).then_some(items.len())
    })
    .await;
    let triage = CaptainId("triage".into());
    assert_eq!(
        app.command(captain(wire::Command::Promote {
            captain: triage.clone(),
            thread: veteran.id.clone(),
            name: "Triage".into(),
            settings: Default::default(),
            runs_on: RunsOn::Any,
        }))
        .await,
        Ok(Reply::Accepted)
    );
    let promoted = captain_until(&mut app, &follow, &triage, |c| c.thread.is_some()).await;
    assert_eq!(promoted.thread.as_ref(), Some(&veteran.id));
    assert!(matches!(
        app.command(Command::MessageSend {
            thread: veteran.id.clone(),
            text: "say still here".into(),
            attachments: Vec::new(),
            delivery: Default::default(),
        })
        .await,
        Ok(Reply::MessageSent { .. })
    ));
    let items_after = until("the veteran's next reply", async || {
        let thread = veteran.id.clone();
        let items = one
            .orchestrator
            .read(move |s| s.thread_snapshot(&thread))
            .await
            .unwrap()
            .unwrap()
            .items;
        (items.len() >= items_before + 2).then_some(items)
    })
    .await;
    assert!(items_after.iter().any(|item| matches!(
        &item.body,
        TurnItemBody::AssistantMessage { text, .. } if text.contains("bodies are buried")
    )));
    let veteran_context = session_context(&one, &veteran.id).await.unwrap();
    assert_eq!(veteran_context.role, Role::Captain);
    assert!(veteran_context.planner());

    // Two standing orchestrators in one project can find each other after a promotion,
    // read the existing conversation and send a message with the link's attribution.
    let (listed, error) = agent(&mut app, &commander, &lead, "swarm", json!({"action":"peers"})).await;
    assert!(!error, "{listed}");
    let listed = json_of(&listed);
    assert_eq!(
        listed["peers"],
        json!([{"captain":triage,"name":"Triage","thread":veteran.id}])
    );
    let (read, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({"action":"read","thread":veteran.id}),
    )
    .await;
    assert!(!error && read.contains("still here"), "{read}");
    let (sent, error) = agent(
        &mut app,
        &commander,
        &lead,
        "thread",
        json!({"action":"send","thread":veteran.id,"text":"Review the release notes."}),
    )
    .await;
    assert!(!error, "{sent}");
    until("the other swarm receives an attributed message", async || {
        let thread = veteran.id.clone();
        let snapshot = one
            .orchestrator
            .read(move |s| s.thread_snapshot(&thread))
            .await
            .unwrap()
            .unwrap();
        snapshot
            .items
            .iter()
            .any(|item| {
                matches!(
                    &item.body, TurnItemBody::UserMessage { text, .. }
                        if text.contains(lead_id.as_str()) && text.contains("Review the release notes.")
                )
            })
            .then_some(())
    })
    .await;
    let outsider = create(&mut app, &project, "sat-1").await;
    let (_, error) = agent(
        &mut app,
        &commander,
        &outsider,
        "swarm",
        json!({"action":"peers","caller":lead_id}),
    )
    .await;
    assert!(error, "a thread cannot claim its former orchestrator's identity");

    // Deleting it removes its thread from its machine; demoting the first keeps its thread.
    let veteran_session = {
        let thread = veteran.id.clone();
        one.orchestrator
            .read(move |s| s.session(&thread))
            .await
            .unwrap()
            .unwrap()
    };
    assert_eq!(
        app.command(captain(wire::Command::Delete {
            captain: triage.clone()
        }))
        .await,
        Ok(Reply::Accepted)
    );
    until("the promoted thread to be deleted on sat-1", async || {
        one.backend
            .deleted
            .lock()
            .unwrap()
            .contains(&veteran_session)
            .then_some(())
    })
    .await;
    assert_eq!(
        app.command(captain(wire::Command::Demote {
            captain: parity.clone()
        }))
        .await,
        Ok(Reply::Accepted)
    );
    let gone = loop {
        let hubs = next_hubs(&mut app, &follow).await;
        if hubs.captains.is_empty() {
            break hubs;
        }
    };
    assert!(gone.captains.is_empty());
    let still = commander
        .read({
            let lead = lead_id.clone();
            move |core| ftll_commander::hub::mirrored(core, &lead)
        })
        .await;
    assert!(still.is_some(), "a demoted swarm's thread stays");
    let context = commander
        .read({
            let lead = lead_id.clone();
            move |core| ftll_commander::hub::context::context(core, &MachineId("sat-1".into()), &lead)
        })
        .await
        .unwrap();
    // Issues agents file (I1): an ordinary thread hears only the line about filing issues.
    assert!(
        context
            .as_ref()
            .is_some_and(|c| c.text == ftll_commander::hub::context::ISSUE_LINE),
        "and runs as an ordinary thread: {context:?}"
    );
}
