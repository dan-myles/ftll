//! Follow the same crew, Board and project swarm through the subscriptions the desktop uses.

use std::time::Duration;

use ftll_protocol::captain::{self, CaptainId};
use ftll_protocol::hub::board::{self, BoardView, TaskStatus};
use ftll_protocol::hub::{self, AlertKind, HubState, Hubs, InboxKind, Settings, WakeState, dream, memory};
use ftll_protocol::{
    ApprovalDecision, Command, ErrorCode, ProjectId, Reply, Request, StreamItem, Thread, ThreadStatus,
    TurnItemBody, queue, tool,
};
use ftll_testkit::Client;

use super::{gateway_thread, gateway_tool_turn, local_auth};

mod review;

const MODEL_WAIT: Duration = Duration::from_secs(240);

async fn until(watch: &mut Client, what: &str, ready: impl Fn(&Hubs) -> bool) -> Hubs {
    tokio::time::timeout(MODEL_WAIT, async {
        loop {
            match watch.next_item_within(MODEL_WAIT).await {
                StreamItem::Hub(hubs) if ready(&hubs) => break *hubs,
                StreamItem::Queue(q) => {
                    for entry in q.entries {
                        let Some(item) = entry.item else { continue };
                        let TurnItemBody::ApprovalRequest { action, .. } = item.body else {
                            continue;
                        };
                        assert!(
                            matches!(
                                action.as_str(),
                                "ftll_project_memory"
                                    | "ftll_project_board"
                                    | "ftll_captain_drive"
                                    | "ftll_queue"
                                    | "ftll_ask_user"
                                    | "ftll_thread"
                            ),
                            "unexpected approval for {action}"
                        );
                        // Snapshots can repeat. The Inbox accepts the same answer idempotently.
                        watch
                            .command(Command::Queue(queue::Command::Answer {
                                entry: entry.key,
                                answer: queue::Answer::Approval {
                                    decision: ApprovalDecision::Once,
                                },
                            }))
                            .await
                            .unwrap();
                    }
                }
                _ => {}
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("waiting for {what}"))
}

async fn accepted(app: &mut Client, command: Command) {
    assert_eq!(app.command(command).await, Ok(Reply::Accepted));
}

async fn drive(app: &mut Client, id: &CaptainId) {
    let write = |path: &str, text: &str, expected_revision| {
        Command::Captain(captain::Command::DriveWrite {
            captain: id.clone(),
            path: path.into(),
            text: text.into(),
            expected_revision,
        })
    };
    for path in [
        "AGENTS.md",
        "CREW.md",
        "NOTES.md",
        "skills/check.md",
        "reports/check.md",
    ] {
        let text = if path == "AGENTS.md" {
            "On a wake respond OK only. The user handles all events. Do not delegate or use tools."
        } else {
            "Check the release notes."
        };
        assert!(matches!(
            app.command(write(path, text, 0)).await,
            Ok(Reply::Captain(captain::Reply::Written { revision: 1, .. }))
        ));
    }
    assert!(matches!(
        app.command(write("NOTES.md", "Reviewed.", 1)).await,
        Ok(Reply::Captain(captain::Reply::Written { revision: 2, .. }))
    ));
    assert_eq!(
        app.command(write("NOTES.md", "Stale.", 1))
            .await
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );
    for (revision, expected) in [(Some(1), "Check the release notes."), (None, "Reviewed.")] {
        let read = captain::Command::DriveRead {
            captain: id.clone(),
            path: "NOTES.md".into(),
            revision,
        };
        assert!(matches!(app.command(Command::Captain(read)).await,
            Ok(Reply::Captain(captain::Reply::File {text, ..})) if text == expected));
    }
    println!("Drive kept both revisions and refused a stale edit.");
}

async fn crew_question(app: &mut Client, watch: &mut Client, thread: &Thread, id: &CaptainId) {
    let prompt = r#"Use only ftll_ask_user. Ask exactly "Which label?" with options Red and Blue. Include a decision_card with context, why_human, a source link and consequences for both labels.
Wait for the answer, then reply with that word alone."#;
    app.command(Command::MessageSend {
        thread: thread.id.clone(),
        text: prompt.into(),
        attachments: vec![],
        delivery: Default::default(),
    })
    .await
    .unwrap();
    let waiting = until(watch, "a crew question", |h| {
        h.captain(id).is_some_and(|c| {
            c.crew
                .iter()
                .any(|w| w.thread == thread.id && w.status == ThreadStatus::NeedsInput)
                && c.pending
                    .iter()
                    .any(|e| e.kind == InboxKind::ThreadWaiting && e.thread.as_ref() == Some(&thread.id))
        })
    })
    .await;
    let lead = waiting.captain(id).unwrap();
    let Reply::Questions { questions } = app
        .command(Command::Tool(tool::Command::Questions))
        .await
        .unwrap()
    else {
        panic!("questions")
    };
    let [question] = questions.as_slice() else {
        panic!("one ftll_ask_user question")
    };
    assert_eq!(question.thread, thread.id);
    assert_eq!(question.text, "Which label?");
    let event = lead.pending.last().unwrap();
    assert_eq!(event.machine.as_ref(), Some(&question.machine));
    assert!(!event.summary.contains(&question.text));
    accepted(
        app,
        Command::Tool(tool::Command::Answer {
            question: question.id.clone(),
            answer: "Blue".into(),
        }),
    )
    .await;
    let done = until(watch, "the crew member to finish", |h| {
        h.captain(id).is_some_and(|c| {
            c.pending.last().is_some_and(|e| {
                e.kind == InboxKind::ThreadCompleted && e.thread.as_ref() == Some(&thread.id)
            })
        })
    })
    .await;
    let lead = done.captain(id).unwrap();
    assert_eq!(lead.crew[0].status, ThreadStatus::Idle);
    assert_eq!(lead.pending.len(), waiting.captain(id).unwrap().pending.len() + 1);
    println!("ftll_ask_user showed the crew member waiting on the user. The answer cleared it.");
}

async fn crew(app: &mut Client, watch: &mut Client, thread: &Thread) {
    let id = CaptainId("release".into());
    let project = &thread.project;
    accepted(
        app,
        Command::Captain(captain::Command::Create {
            repositories: Vec::new(),
            captain: id.clone(),
            project: project.clone(),
            name: "Release".into(),
            settings: Box::new(Settings {
                model: thread.model.clone(),
                goal: Some("Acknowledge updates with OK. Do not use tools.".into()),
                // Hold the events until we can inspect their kinds and sources, then wake by hand.
                coalesce_ms: Some(600_000),
                ..Default::default()
            }),
            runs_on: Default::default(),
        }),
    )
    .await;
    until(watch, "lead", |h| {
        h.captain(&id).is_some_and(|c| c.thread.is_some())
    })
    .await;
    drive(app, &id).await;
    accepted(
        app,
        Command::Captain(captain::Command::CrewAdd {
            captain: id.clone(),
            thread: thread.id.clone(),
        }),
    )
    .await;
    accepted(
        app,
        Command::Board(board::Command::TaskCreate {
            project: project.clone(),
            title: "Check the release notes".into(),
            body: String::new(),
            priority: None,
            labels: vec![captain::label(&id)],
            depends_on: vec![],
            artifacts: vec![],
        }),
    )
    .await;
    let view = BoardView::tasks(project.clone(), 10);
    assert_eq!(
        watch.request(Request::SubscribeBoard { view }).await,
        Ok(Reply::Subscribed)
    );
    gateway_tool_turn(
        app,
        &thread.id,
        "Call ftll_project_board once with action claim_task and task #1. Leave it claimed. \
         Do not complete or release it. Reply only with claimed.",
        &["ftll_project_board"],
    )
    .await;
    tokio::time::timeout(super::WAIT, async {
        loop {
            if let StreamItem::Board(page) = watch.next_item().await
                && let Some(task) = page
                    .tasks
                    .iter()
                    .find(|t| t.seq == 1 && t.status == TaskStatus::InProgress)
            {
                assert!(task.labels.contains(&captain::label(&id)));
                assert_eq!(task.lease.as_ref().unwrap().thread, thread.id);
                break;
            }
        }
    })
    .await
    .expect("a lease held by this crew member");
    let Reply::MessageSent { run, .. } = app
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "Call ftll_project_board with action get_task for task #1. Do not call any other tools."
                .into(),
            attachments: vec![],
            delivery: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("Board request")
    };
    // Don't mistake the earlier Board approval for this turn's request.
    let waiting = until(watch, "a new request after the completion", |h| {
        h.captain(&id).is_some_and(|c| {
            c.pending
                .iter()
                .rev()
                .take(2)
                .map(|e| e.kind)
                .eq([InboxKind::ThreadWaiting, InboxKind::ThreadCompleted])
        })
    })
    .await;
    let events = &waiting.captain(&id).unwrap().pending;
    assert!(events.iter().all(|e| e.thread.as_ref() == Some(&thread.id)));
    assert!(
        events[..events.len() - 2]
            .iter()
            .all(|e| e.kind == InboxKind::ThreadWaiting)
    );
    accepted(
        app,
        Command::RunInterrupt {
            thread: thread.id.clone(),
            run,
        },
    )
    .await;
    let h = until(watch, "interruption", |h| {
        h.captain(&id).is_some_and(|c| {
            c.pending
                .last()
                .is_some_and(|e| e.kind == InboxKind::ThreadFailed && e.thread.as_ref() == Some(&thread.id))
        })
    })
    .await;
    let lead = h.captain(&id).unwrap();
    assert_eq!(lead.issues, 1);
    assert_eq!(lead.drive.files, 5);
    assert_eq!(lead.pending.len(), events.len() + 1);
    // From here on, the lead, dream and PM use the Inbox for tool approvals.
    watch.request(Request::SubscribeQueue).await.unwrap();
    let expected = lead.pending.len() as u32 + 1; // Include the manual wake.
    accepted(
        app,
        Command::Captain(captain::Command::Wake { captain: id.clone() }),
    )
    .await;
    let h = until(watch, "one lead wake", |h| {
        h.captain(&id)
            .is_some_and(|c| c.wakes.first().is_some_and(|w| w.state == WakeState::Done))
    })
    .await;
    let lead = h.captain(&id).unwrap();
    assert!(lead.pending.is_empty());
    assert_eq!(lead.wakes.len(), 1);
    assert_eq!(lead.wakes[0].sources, std::slice::from_ref(&thread.id));
    assert_eq!(lead.wakes[0].events, expected);
    println!(
        "The crew held issue #1. Its completion, approval request and interruption reached the lead in one wake."
    );
    crew_question(app, watch, thread, &id).await;
}

async fn proposals(app: &mut Client, watch: &mut Client, project: &ProjectId) -> (u64, dream::ProposedHabit) {
    let journal = "Release retrospective: missing database backups caused two failed deployments. The team requested exactly one follow-up task, Add a backup check to CI, and one recurring habit, Verify backups before every deployment. Record the deployment risk in facts/deployment.md with a memory file write. Both are still pending. Propose both for user approval with dream_finish.";
    let write = |day: &str| {
        Command::Memory(memory::Command::Write {
            project: project.clone(),
            path: format!("episodic/{day}.md"),
            text: journal.into(),
            expected_revision: 0,
        })
    };
    app.command(write("2026-12-10")).await.unwrap();
    let h = until(watch, "journal input", |h| {
        h.get(project).is_some_and(|p| p.dream.waiting > 0)
    })
    .await;
    let waiting = h.get(project).unwrap().dream.waiting;
    let Reply::Dream(dream::Reply::Started { run, .. }) = app
        .command(Command::Dream(dream::Command::Start {
            project: project.clone(),
        }))
        .await
        .unwrap()
    else {
        panic!("dream")
    };
    let h = until(watch, "dream finish", |h| {
        h.get(project)
            .is_some_and(|p| p.dream.runs.iter().any(|r| r.id == run && !r.state.live()))
    })
    .await;
    let dreams = &h.get(project).unwrap().dream;
    let ended = dreams.runs.iter().find(|r| r.id == run).unwrap();
    assert_eq!(ended.state, dream::RunState::Finished, "{:?}", ended.message);
    assert_eq!(ended.inputs, waiting);
    assert_eq!(dreams.waiting, 0);
    let task = ended.tasks.first().expect("a proposed task");
    let habit = ended.habits.first().expect("a proposed habit");
    let Reply::Memory(memory::Reply::Listing { habits, .. }) = app
        .command(Command::Memory(memory::Command::List {
            project: project.clone(),
        }))
        .await
        .unwrap()
    else {
        panic!("memory")
    };
    assert!(habits.iter().any(|h| h.id == habit.id
        && h.text == habit.text
        && h.state == memory::HabitState::Probation
        && h.actor == memory::Actor::Dream));
    let mut view = BoardView::tasks(project.clone(), 10);
    view.labels.push("dream".into());
    assert_eq!(
        app.request(Request::SubscribeBoard { view: view.clone() }).await,
        Ok(Reply::Subscribed)
    );
    tokio::time::timeout(super::WAIT, async {
        loop {
            if let StreamItem::Board(page) = app.next_item().await
                && page.view == view
            {
                assert!(
                    page.tasks
                        .iter()
                        .any(|t| t.seq == task.seq && t.title == task.title && t.status == TaskStatus::Todo)
                );
                break;
            }
        }
    })
    .await
    .expect("dream task");
    app.command(write("2026-12-11")).await.unwrap();
    until(watch, "only the new journal input", |h| {
        h.get(project).is_some_and(|p| p.dream.waiting == 1)
    })
    .await;
    println!(
        "Dream covered {waiting} inputs, left one new entry unread and proposed task #{} and habit {}.",
        task.seq, habit.id
    );
    (run, habit.clone())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs OpenCode and the e2e gateway"]
async fn crew_reports_dream_proposals_and_wake_budget() {
    let data = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (up, mut app, thread) = gateway_thread(data.path(), folder.path()).await;
    let project = &thread.project;
    let mut watch = Client::connect_as(up.addr, Some(local_auth(&data.path().join("commander")))).await;
    assert_eq!(watch.request(Request::SubscribeHub).await, Ok(Reply::Subscribed));
    accepted(
        &mut app,
        Command::Hub(hub::Command::Enable {
            project: project.clone(),
            machine: None,
            goal: Some(
                "Acknowledge each update with OK only. The user handles every task. Do not call tools."
                    .into(),
            ),
        }),
    )
    .await;
    let configure = |coalesce, budget| {
        Command::Hub(hub::Command::Configure {
            project: project.clone(),
            settings: Settings {
                model: thread.model.clone(),
                coalesce_ms: Some(coalesce),
                wakes_per_hour: Some(budget),
                rotate_turns: Some(1),
                ..Default::default()
            },
        })
    };
    accepted(&mut app, configure(600_000, 1)).await;
    let h = until(&mut watch, "orchestrator", |h| {
        h.get(project).is_some_and(|p| p.pm.is_some())
    })
    .await;
    app.command(Command::ThreadConfigure {
        thread: h.get(project).unwrap().pm.clone().unwrap(),
        model: thread.model.clone(),
        variant: None,
    })
    .await
    .unwrap();
    accepted(
        &mut app,
        Command::Dream(dream::Command::Configure {
            project: project.clone(),
            config: dream::Config {
                idle: false,
                nightly: false,
                model: thread.model.clone(),
                cap_minutes: 3,
                ..Default::default()
            },
        }),
    )
    .await;
    crew(&mut app, &mut watch, &thread).await;
    let (run, habit) = proposals(&mut app, &mut watch, project).await;

    // The dream's completion spends the only wake. Closing the issue must wait.
    accepted(&mut app, configure(0, 1)).await;
    let done = |p: &hub::Hub| p.wakes.iter().filter(|w| w.state == WakeState::Done).count();
    until(&mut watch, "first wake", |h| {
        h.get(project).is_some_and(|p| done(p) == 1)
    })
    .await;
    accepted(
        &mut app,
        Command::Board(board::Command::TaskSetStatus {
            project: project.clone(),
            seq: 1,
            status: TaskStatus::Done,
        }),
    )
    .await;
    let h = until(&mut watch, "hourly limit", |h| {
        h.get(project)
            .is_some_and(|p| p.alert.as_ref().is_some_and(|a| a.kind == AlertKind::Hourly))
    })
    .await;
    let paused = h.get(project).unwrap();
    assert_eq!(paused.state, HubState::Waiting);
    assert_eq!(paused.wakes.len(), 1);
    assert!(paused.pending.iter().any(|e| e.kind == InboxKind::TaskCompleted));
    assert_eq!(h.captains[0].issues, 0);
    accepted(&mut app, configure(0, 2)).await;
    accepted(
        &mut app,
        Command::Hub(hub::Command::Reset {
            project: project.clone(),
        }),
    )
    .await;
    let h = until(&mut watch, "resumed wake", |h| {
        h.get(project).is_some_and(|p| done(p) == 2)
    })
    .await;
    let resumed = h.get(project).unwrap();
    assert!(resumed.alert.is_none() && resumed.pending.is_empty());
    assert_eq!(resumed.wakes.len(), 2);
    assert!(resumed.wakes[0].summaries.iter().any(|s| s.contains("#1")));
    println!("The hourly limit held issue #1 until reset, then delivered it exactly once.");
    let [first, second] = resumed.sessions.as_slice() else {
        panic!("a fresh PM after one turn")
    };
    assert_ne!(first, second);
    assert_eq!(resumed.pm.as_ref(), Some(second));
    assert_eq!(resumed.wakes[0].thread, *second);
    assert!(resumed.wakes[0].rotation && !resumed.wakes[1].rotation);
    let fresh = crate::e2e_composer::snapshot(&mut app, second).await;
    let message = fresh
        .items
        .iter()
        .find_map(|item| match &item.body {
            TurnItemBody::UserMessage { text, .. } => Some(text),
            _ => None,
        })
        .expect("rotation message");
    assert!(message.starts_with("<ftll-rotation>") && message.contains(first.as_str()));
    assert!(message.contains("Goal: Acknowledge each update") && message.contains("#1"));
    assert_eq!(crate::e2e_composer::snapshot(&mut app, first).await.runs.len(), 1);
    println!(
        "The second wake rotated the PM and carried its predecessor, goal and issue into the new thread."
    );
    accepted(&mut app, configure(600_000, 10)).await;
    review::review_dream(&mut app, project, run, &habit).await;
    let other = tempfile::tempdir().unwrap();
    let Reply::Project { project: triage } = app
        .command(Command::ProjectAdd {
            path: other.path().to_str().unwrap().into(),
        })
        .await
        .unwrap()
    else {
        panic!("second project")
    };
    let Reply::Thread { thread: volunteer } = app
        .command(Command::ThreadCreate {
            project: triage.id.clone(),
            title: Some("Triage notes".into()),
            model: thread.model.clone(),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("triage thread")
    };
    review::requests(&mut app, &triage.id, &data.path().join("commander")).await;
    review::lifecycle(&mut app, &mut watch, &volunteer).await;
    let auth = local_auth(&data.path().join("commander"));
    tokio::time::timeout(super::WAIT, async {
        while crate::e2e_delegate::threads(up.addr, &auth)
            .await
            .iter()
            .any(|t| t.id == volunteer.id)
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("deleted captain thread to leave the shell");
    up.stop();
}
