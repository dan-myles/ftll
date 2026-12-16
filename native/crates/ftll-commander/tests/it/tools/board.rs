//! The Board through a commander over real links (H3's evidence): two satellites on the scripted
//! backend, workers on each calling `project_board` over their satellite's MCP endpoint, an app
//! following `subscribe_board` and sending `board.*`.
//!
//! - Two workers on two satellites race to claim one task: exactly one wins.
//! - Completing a dependency unblocks its dependent.
//! - A third review round is refused until a person grants it in the Inbox (the decision queue);
//!   an agent can't grant it.
//! - An expired lease frees the task, emits `board.lease_expired`, and wakes the orchestrator.

use ftll_protocol::Request;
use ftll_protocol::hub::board::{self, BoardPage, BoardView, TaskStatus};
use ftll_protocol::hub::{Settings, WakeState};

use super::*;

use ftll_commander::hub::board::set_clock as board_clock;

/// Sends `call` to each `(thread, arguments)` at once, then waits for every result.
async fn at_once(app: &mut Client, commander: &Commander, calls: &[(&Thread, Value)]) -> Vec<(String, bool)> {
    let mut runs = Vec::new();
    for (thread, arguments) in calls {
        let sent = app
            .command(Command::MessageSend {
                thread: thread.id.clone(),
                text: format!("tool project_board {arguments}"),
                attachments: Default::default(),
                delivery: Default::default(),
            })
            .await;
        match sent {
            Ok(Reply::MessageSent { run, .. }) => runs.push((thread.id.clone(), run)),
            other => panic!("expected a run, got {other:?}"),
        }
    }
    let mut out = Vec::new();
    for (thread, run) in runs {
        out.push(tool_output(commander, &thread, &run).await);
    }
    for (thread, _) in calls {
        settled(commander, thread).await;
    }
    out
}

/// Waits until `thread`'s last run has ended, so the next message starts a run of its own.
async fn settled(commander: &Commander, thread: &Thread) {
    until("the thread to finish its turn", async || {
        let id = thread.id.clone();
        let busy = commander
            .read(move |core| ftll_commander::hub::busy(core, &id))
            .await
            .unwrap();
        (!busy).then_some(())
    })
    .await;
}

async fn board_tool(
    app: &mut Client,
    commander: &Commander,
    thread: &Thread,
    arguments: Value,
) -> (String, bool) {
    settled(commander, thread).await;
    let out = agent(app, commander, thread, "project_board", arguments).await;
    settled(commander, thread).await;
    out
}

/// The next page the app's subscription `id` sends, once `ready` holds of it.
async fn page_until(app: &mut Client, id: &RequestId, ready: impl Fn(&BoardPage) -> bool) -> BoardPage {
    loop {
        let (subscription, item) = app.next_stream_within(WAIT).await;
        if &subscription == id
            && let ftll_protocol::StreamItem::Board(page) = item
            && ready(&page)
        {
            return *page;
        }
    }
}

fn status_of(page: &BoardPage, seq: u64) -> Option<TaskStatus> {
    page.tasks.iter().find(|t| t.seq == seq).map(|t| t.status)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn workers_on_two_satellites_race_for_a_task_one_wins_and_the_board_keeps_its_rules() {
    let Fleet {
        _root,
        commander,
        mut app,
        project,
        one,
        two,
        ..
    } = fleet().await;
    // The swarm's orchestrator, to hear what the Board does.
    let enable = Command::Hub(ftll_protocol::hub::Command::Enable {
        project: project.id.clone(),
        goal: Some("Ship the login page".into()),
        machine: Some("sat-1".into()),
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
    let left = create(&mut app, &project, "sat-1").await;
    let right = create(&mut app, &project, "sat-2").await;

    let follow = RequestId("follow-board".into());
    let view = BoardView::tasks(project.id.clone(), 50);
    assert_eq!(
        app.request_as(follow.clone(), Request::SubscribeBoard { view })
            .await,
        Ok(Reply::Subscribed)
    );
    page_until(&mut app, &follow, |page| page.total == 0).await;
    for (title, depends_on) in [("Build the API", vec![]), ("Build the form", vec![1])] {
        let create = Command::Board(board::Command::TaskCreate {
            project: project.id.clone(),
            title: title.into(),
            body: String::new(),
            priority: None,
            labels: vec!["login".into()],
            depends_on,
            artifacts: Vec::new(),
        });
        assert_eq!(app.command(create).await, Ok(Reply::Accepted));
    }
    let page = page_until(&mut app, &follow, |page| page.total == 2).await;
    assert!(page.tasks.iter().any(|t| t.seq == 2 && t.blocked), "{page:?}");

    // The race: both claim #1 at once, from two machines. Exactly one gets it.
    let claim = json!({ "action": "claim_task", "task": "#1" });
    let results = at_once(&mut app, &commander, &[(&left, claim.clone()), (&right, claim)]).await;
    let won: Vec<usize> = (0..2).filter(|i| !results[*i].1).collect();
    assert_eq!(won.len(), 1, "exactly one claim wins: {results:?}");
    let lost = 1 - won[0];
    assert!(results[lost].0.contains("is claimed by"), "{results:?}");
    let (winner, loser) = if won[0] == 0 {
        (&left, &right)
    } else {
        (&right, &left)
    };
    let (text, error) = board_tool(
        &mut app,
        &commander,
        loser,
        json!({ "action": "claim_task", "task": 2 }),
    )
    .await;
    assert!(error && text.contains("waits on dependencies"), "{text}");

    // Completing #1 unblocks #2.
    let (text, error) = board_tool(
        &mut app,
        &commander,
        winner,
        json!({ "action": "complete_task", "task": "#1", "summary": "API is up" }),
    )
    .await;
    assert!(!error, "{text}");
    assert_eq!(json_of(&text)["unblocked"], json!([2]));
    let page = page_until(&mut app, &follow, |page| {
        status_of(page, 1) == Some(TaskStatus::Done)
    })
    .await;
    assert!(page.tasks.iter().any(|t| t.seq == 2 && !t.blocked), "{page:?}");

    // Review: two rounds, then the third waits on a person.
    for (round, head) in ["aaa111", "bbb222"].into_iter().enumerate() {
        let (text, error) = board_tool(
            &mut app,
            &commander,
            loser,
            json!({ "action": "claim_task", "task": 2 }),
        )
        .await;
        assert!(!error, "{text}");
        let (text, error) = board_tool(
            &mut app,
            &commander,
            loser,
            json!({ "action": "complete_task", "task": 2, "branch": "feat/form", "head": head }),
        )
        .await;
        assert!(!error, "{text}");
        assert_eq!(json_of(&text)["task"]["review"]["round"], round + 1);
        if round == 0 {
            let page = page_until(&mut app, &follow, |p| {
                status_of(p, 2) == Some(TaskStatus::InReview)
            })
            .await;
            let task = page.tasks.iter().find(|t| t.seq == 2).unwrap();
            let changes = Command::Board(board::Command::ReviewChanges {
                project: project.id.clone(),
                seq: 2,
                expected_round: 1,
                expected_ask: task.review.as_ref().unwrap().ask,
                expected_updated: task.updated_at,
                body: "Rename the field.".into(),
            });
            assert_eq!(app.command(changes.clone()).await, Ok(Reply::Accepted));
            assert_eq!(
                app.command(changes).await.unwrap_err().code,
                ftll_protocol::ErrorCode::Conflict
            );
            page_until(&mut app, &follow, |p| status_of(p, 2) == Some(TaskStatus::Todo)).await;
            continue;
        }
        let (text, error) = board_tool(
            &mut app,
            &commander,
            winner,
            json!({ "action": "reopen_task", "task": 2, "summary": "rename the field" }),
        )
        .await;
        assert!(!error, "{text}");
    }
    let (text, error) = board_tool(
        &mut app,
        &commander,
        loser,
        json!({ "action": "claim_task", "task": 2 }),
    )
    .await;
    assert!(!error, "{text}");
    let third = json!({ "action": "complete_task", "task": 2, "branch": "feat/form", "head": "ccc333" });
    let (text, error) = board_tool(&mut app, &commander, loser, third.clone()).await;
    assert!(error && text.contains("A person must grant another"), "{text}");
    let page = page_until(&mut app, &follow, |page| page.waiting == 1).await;
    assert_eq!(status_of(&page, 2), Some(TaskStatus::InProgress));
    let old_ask = commander
        .read(|core| ftll_commander::queue::snapshot(core, ftll_store::now()))
        .await
        .unwrap()
        .0
        .entries
        .into_iter()
        .find(|e| e.key.starts_with("board:grant:"))
        .unwrap()
        .key;
    let held = page.tasks.iter().find(|t| t.seq == 2).unwrap();
    let changes = |body: &str| {
        Command::Board(board::Command::ReviewChanges {
            project: project.id.clone(),
            seq: 2,
            expected_round: 2,
            expected_ask: held.review.as_ref().unwrap().ask,
            expected_updated: held.updated_at,
            body: body.into(),
        })
    };
    assert!(app.command(changes("  ")).await.is_err());
    assert_eq!(
        app.command(changes("Check narrow layouts.")).await,
        Ok(Reply::Accepted)
    );
    let updated = page_until(&mut app, &follow, |p| {
        p.waiting == 0 && status_of(p, 2) == Some(TaskStatus::InProgress)
    })
    .await;
    let task = updated.tasks.iter().find(|t| t.seq == 2).unwrap();
    assert_eq!(task.lease.as_ref().unwrap().thread, loser.id);
    assert_eq!(task.review.as_ref().unwrap().cap, board::REVIEW_CAP);
    let holder = [&one, &two][lost];
    until("the holder to receive the review note", async || {
        holder
            .backend
            .sent
            .lock()
            .unwrap()
            .iter()
            .any(|m| m.starts_with(board::NOTICE_OPEN) && m.contains("Check narrow layouts."))
            .then_some(())
    })
    .await;
    let (_, refused) = board_tool(&mut app, &commander, loser, third.clone()).await;
    assert!(refused);
    let next = page_until(&mut app, &follow, |p| p.waiting == 1).await;
    let repeated = next.tasks.iter().find(|t| t.seq == 2).unwrap();
    let stale_note = Command::Board(board::Command::ReviewChanges {
        project: project.id.clone(),
        seq: 2,
        expected_round: 2,
        expected_ask: held.review.as_ref().unwrap().ask,
        expected_updated: repeated.updated_at,
        body: "Old note".into(),
    });
    assert_eq!(
        app.command(stale_note).await.unwrap_err().code,
        ftll_protocol::ErrorCode::Conflict
    );
    // No agent can grant it: the tool has no such action.
    let (text, error) = board_tool(
        &mut app,
        &commander,
        winner,
        json!({ "action": "review_grant", "task": 2 }),
    )
    .await;
    assert!(error, "{text}");
    // It waits in the Inbox, the decision queue, and the person grants it there.
    let queue = commander
        .read(|core| ftll_commander::queue::snapshot(core, ftll_store::now()))
        .await
        .unwrap()
        .0;
    let entry = queue
        .entries
        .iter()
        .find(|e| e.key.starts_with("board:grant:"))
        .cloned()
        .unwrap_or_else(|| panic!("the grant waits in the queue: {:?}", queue.entries));
    assert_ne!(entry.key, old_ask);
    let stale_grant = Command::Board(board::Command::ReviewGrant {
        project: project.id.clone(),
        seq: 2,
        ask: held.review.as_ref().unwrap().ask,
    });
    assert_eq!(
        app.command(stale_grant).await.unwrap_err().code,
        ftll_protocol::ErrorCode::Conflict
    );
    let stale = Command::Queue(ftll_protocol::queue::Command::Answer {
        entry: old_ask,
        answer: ftll_protocol::queue::Answer::Text {
            text: "Grant another round".into(),
        },
    });
    assert_eq!(
        app.command(stale).await.unwrap_err().code,
        ftll_protocol::ErrorCode::Conflict
    );
    assert_eq!(entry.options, ["Grant another round"]);
    let grant = Command::Queue(ftll_protocol::queue::Command::Answer {
        entry: entry.key.clone(),
        answer: ftll_protocol::queue::Answer::Text {
            text: "Grant another round".into(),
        },
    });
    assert_eq!(app.command(grant.clone()).await, Ok(Reply::Accepted));
    assert_eq!(
        app.command(grant).await,
        Ok(Reply::Accepted),
        "the same answer again does nothing"
    );
    // The worker holding it is told, as a message of its own.
    until("the worker to hear of the grant", async || {
        [&one, &two]
            .iter()
            .any(|d| {
                d.backend
                    .sent
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|m| m.contains("granted task #2"))
            })
            .then_some(())
    })
    .await;
    let (text, error) = board_tool(&mut app, &commander, loser, third).await;
    assert!(!error, "{text}");
    assert_eq!(json_of(&text)["task"]["review"]["round"], 3);
    page_until(&mut app, &follow, |page| {
        status_of(page, 2) == Some(TaskStatus::InReview) && page.waiting == 0
    })
    .await;

    // A lease that runs out: claimed with the commander's clock 31 minutes back, so it ended a
    // minute ago; the driver frees the task and the orchestrator is woken.
    let create = Command::Board(board::Command::TaskCreate {
        project: project.id.clone(),
        title: "Write the docs".into(),
        body: String::new(),
        priority: Some(0),
        labels: Vec::new(),
        depends_on: Vec::new(),
        artifacts: Vec::new(),
    });
    assert_eq!(app.command(create).await, Ok(Reply::Accepted));
    let past = ftll_store::now() - 31 * 60_000;
    board_clock(&commander, Some(past)).await;
    let (text, error) = board_tool(&mut app, &commander, winner, json!({ "action": "claim_task" })).await;
    board_clock(&commander, None).await;
    assert!(!error, "{text}");
    assert_eq!(json_of(&text)["task"]["seq"], 3, "the most urgent ready task");
    page_until(&mut app, &follow, |page| {
        status_of(page, 3) == Some(TaskStatus::Todo) && page.tasks.iter().all(|t| t.lease.is_none())
    })
    .await;
    until("the orchestrator woken for the expired lease", async || {
        let wakes = one.backend.sent.lock().unwrap().clone();
        wakes
            .iter()
            .find(|text| text.starts_with("<ftll-wake") && text.contains("lease_expired:"))
            .cloned()
    })
    .await;
    let expired = commander
        .read(|core| {
            core.events()
                .unwrap()
                .into_iter()
                .filter(|r| {
                    matches!(
                        r.event,
                        ftll_protocol::Event::Board(board::Event::LeaseExpired { seq: 3, .. })
                    )
                })
                .count()
        })
        .await;
    assert_eq!(expired, 1);
    let hubs = commander
        .read(|core| ftll_commander::hub::snapshot(core, ftll_store::now()))
        .await
        .unwrap();
    assert!(
        hubs.hubs[0]
            .wakes
            .iter()
            .any(|w| w.summaries.iter().any(|s| s.contains("lease on #3")) && w.state != WakeState::Failed),
        "{:?}",
        hubs.hubs[0].wakes
    );
}

// Peer notices (N3/S5)
/// Board mentions between workers count hops as messages between them do: a notice carries the
/// poster's hop, read back when its thread acts on it, and a post at a conversation's last hop
/// tells no one and says so. The post itself always lands.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mentions_between_workers_carry_hops_and_stop_at_the_last() {
    let Fleet {
        _root,
        commander,
        mut app,
        project,
        two,
        ..
    } = fleet().await;
    let enable = Command::Hub(ftll_protocol::hub::Command::Enable {
        project: project.id.clone(),
        goal: Some("Ship the login page".into()),
        machine: Some("sat-1".into()),
    });
    assert_eq!(app.command(enable).await, Ok(Reply::Accepted));
    let lead = create(&mut app, &project, "sat-1").await;
    let peer = create(&mut app, &project, "sat-2").await;
    let post = |body: &str| json!({ "action": "post", "body": body, "mentions": [peer.id.as_str()] });
    let notice = |words: &str| {
        let sent = two.backend.sent.lock().unwrap().clone();
        sent.into_iter().find(|m| m.contains(words))
    };

    // Work the user started: its post's notice is the first hop.
    let (posted, error) = board_tool(&mut app, &commander, &lead, post("Can you check the build?")).await;
    assert!(!error, "{posted}");
    let first = until("the peer's notice", async || notice("Can you check the build?")).await;
    assert!(
        first.starts_with(&format!(
            "{}\n[FTLL: the agent in thread \"{}\" ({}) posted this on the Board, not the user.]\n",
            board::NOTICE_OPEN,
            lead.title,
            lead.id
        )) && first.contains("Hop 1 of 8.]"),
        "{first}"
    );

    // Work that came in as a notice at hop `hop`: what its post sends is one more.
    let post_at = async |app: &mut Client, hop: u32, body: &str| {
        settled(&commander, &lead).await;
        let text = format!(
            "[FTLL: the agent in thread \"x\" ({}) posted this on the Board, not the user.]\n\
             [To answer, post on the Board with project_board. Hop {hop} of 8.]\n\n\
             tool project_board {}",
            peer.id,
            post(body)
        );
        let run = match app
            .command(Command::MessageSend {
                thread: lead.id.clone(),
                text,
                attachments: Default::default(),
                delivery: Default::default(),
            })
            .await
        {
            Ok(Reply::MessageSent { run, .. }) => run,
            other => panic!("expected a run, got {other:?}"),
        };
        let out = tool_output(&commander, &lead.id, &run).await;
        settled(&commander, &lead).await;
        out
    };
    let (posted, error) = post_at(&mut app, 7, "Hop seven's question").await;
    assert!(!error, "{posted}");
    let eighth = until("the peer's notice at hop 8", async || {
        notice("Hop seven's question")
    })
    .await;
    assert!(eighth.contains("Hop 8 of 8.]"), "{eighth}");

    let (posted, error) = post_at(&mut app, 8, "One hop too many").await;
    assert!(!error, "{posted}");
    let answer = json_of(&posted);
    assert!(answer["post"].is_number(), "the post lands: {posted}");
    assert!(
        answer["note"]
            .as_str()
            .unwrap_or_default()
            .contains("has gone 8 hops"),
        "{posted}"
    );
    // Nothing reached the peer: the backend saw no such notice once the post's effects ran.
    settled(&commander, &peer).await;
    assert!(notice("One hop too many").is_none());
}
