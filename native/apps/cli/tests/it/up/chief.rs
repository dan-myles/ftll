//! Construct on a disposable installation. All repos are local, with no remotes.
//! Check what each real tool did independently of what the model says happened.

use std::path::Path;
use std::process::Command as Process;

use ftll_protocol::hub::{dream, memory};
use ftll_protocol::{
    Command, Event, ProjectId, Reply, Request, StreamItem, ThreadId, TurnItemBody, captain, chief,
    credential, queue, swarm,
};
use ftll_testkit::Client;
use serde_json::json;

use super::git::git;
use super::hubs::{enable, hubs};
use super::{Up, WAIT, gateway_reply, gateway_tool_turn, local_auth};
use crate::e2e_composer::snapshot;

fn isolate(command: &mut Process, root: &Path) {
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("HOME", root)
        .env("TMPDIR", root.join("tmp"))
        .env("FTLL_KEYCHAIN", "file")
        .env("FTLL_CONFIG_DIR", root.join("config"))
        .env("FTLL_DATA_DIR", root.join("data"))
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .current_dir(root);
}

async fn client(up: &Up, root: &Path) -> Client {
    Client::connect_as(up.addr, Some(local_auth(&root.join("data/commander")))).await
}

async fn endpoint(app: &mut Client) -> String {
    let (base, model, key) = crate::e2e_board::gateway().expect("the e2e gateway");
    let (base_url, key) = ftll_testkit::gateway::start(base, credential::Secret::new(key), |_| {}).await;
    app.command(Command::Account(credential::Command::AddEndpoint {
        endpoint: credential::Endpoint {
            id: "chief-e2e".into(),
            name: "Construct e2e".into(),
            base_url,
            models: vec![credential::EndpointModel {
                id: model.clone(),
                name: String::new(),
            }],
        },
        key,
        scope: Default::default(),
    }))
    .await
    .unwrap();
    tokio::time::timeout(WAIT, async {
        loop {
            let Reply::Account(credential::Reply::Accounts { accounts }) = app
                .command(Command::Account(credential::Command::List))
                .await
                .unwrap()
            else {
                panic!("accounts")
            };
            if accounts
                .iter()
                .flat_map(|a| &a.machines)
                .any(|m| m.applied == credential::Applied::Applied)
            {
                return;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the satellite received the disposable account");
    format!("chief-e2e/{model}")
}

async fn project(app: &mut Client, root: &Path, name: &str) -> ProjectId {
    git(root, &["init", "-q", "-b", "main", name]);
    let path = root.join(name);
    git(
        &path,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "-qm",
            "Initial",
        ],
    );
    let Reply::Project { project } = app
        .command(Command::ProjectAdd {
            path: path.to_str().unwrap().into(),
        })
        .await
        .unwrap()
    else {
        panic!("project")
    };
    project.id
}

async fn state(app: &mut Client, command: chief::Command) -> chief::Chief {
    let Reply::Chief(chief::Reply::Chief(state)) = app.command(Command::Chief(command)).await.unwrap() else {
        panic!("expected a Construct snapshot");
    };
    *state
}

// Keep one live subscription for turns. A readback must not leave another
// subscription delivering each approval and RunFinished a second time.
async fn transcript(app: &mut Client, thread: &ThreadId) -> ftll_protocol::ThreadSnapshot {
    let subscription = app.id();
    app.request_as(
        subscription.clone(),
        Request::SubscribeThread {
            thread: thread.clone(),
            after: None,
            log: None,
        },
    )
    .await
    .unwrap();
    loop {
        let (id, item) = app.next_stream_within(WAIT).await;
        if id == subscription
            && let StreamItem::Thread(log) = item
        {
            app.request(Request::Unsubscribe { subscription }).await.unwrap();
            return log;
        }
    }
}

async fn ask(app: &mut Client, thread: &ThreadId, text: &str, tool: &str, action: &str) -> String {
    println!("Asking for {tool} {action}.");
    let mut allowed = CONTEXT.to_vec();
    allowed.push(tool);
    gateway_tool_turn(app, thread, text, &allowed).await;
    let log = transcript(app, thread).await;
    let run = log.runs.last().unwrap();
    let mut calls = Vec::new();
    let mut answered = false;
    for item in log.items.iter().filter(|i| i.run.as_ref() == Some(&run.id)) {
        match &item.body {
            TurnItemBody::Tool {
                name,
                input,
                output: Some(output),
                ..
            } if name == tool && input["action"] == action => calls.push(output.clone()),
            TurnItemBody::Tool { name, input, .. } => check_context(name, input),
            TurnItemBody::AssistantMessage { text, .. } if !text.trim().is_empty() => answered = true,
            _ => {}
        }
    }
    assert!(answered, "Construct replied to the user");
    assert_eq!(calls.len(), 1, "expected one {tool} {action} call");
    calls.pop().unwrap()
}

// Construct's charter asks it to read delegated results and keep NOTES.md current.
// Check the actual actions in the transcript, including on automatic wakes.
const CONTEXT: &[&str] = &[
    "ftll_queue",
    "ftll_chief",
    "ftll_captain_drive",
    "ftll_thread",
    "ftll_swarm",
];

fn check_context(name: &str, input: &serde_json::Value) {
    let action = input["action"].as_str();
    let expected = match (name, action) {
        ("ftll_queue", Some("list" | "questions"))
        | ("ftll_swarm", Some("list" | "status" | "report" | "peers"))
        | ("ftll_chief", Some("today" | "activity" | "follow_ups"))
        | ("ftll_captain_drive", Some("list" | "read" | "history"))
        | ("ftll_thread", Some("list" | "search" | "read")) => true,
        ("ftll_captain_drive", Some("write" | "append")) => input["path"] == captain::NOTES,
        _ => false,
    };
    assert!(expected, "unexpected {name} action {action:?}");
}

async fn wake(app: &mut Client, thread: &ThreadId, expected: &[&str]) -> ftll_protocol::Run {
    let run = gateway_reply(app, thread, CONTEXT).await.0;
    let log = transcript(app, thread).await;
    let mut delivered = false;
    let mut replied = false;
    for item in log.items.iter().filter(|item| item.run.as_ref() == Some(&run)) {
        match &item.body {
            TurnItemBody::UserMessage { text, .. } => {
                delivered |= expected.iter().all(|part| text.contains(part))
            }
            TurnItemBody::AssistantMessage { text, .. } => replied |= !text.trim().is_empty(),
            TurnItemBody::Tool { name, input, .. } => check_context(name, input),
            _ => {}
        }
    }
    assert!(
        delivered && replied,
        "Construct answered the wake for {expected:?}"
    );
    let last = log.runs.into_iter().next_back().unwrap();
    assert_eq!(last.id, run);
    last
}

fn receipt(output: &str) -> u64 {
    let receipt: serde_json::Value = serde_json::from_str(output).unwrap();
    assert_eq!(receipt["received"], true);
    receipt["idea"].as_u64().unwrap()
}

async fn ideas(
    root: &Path,
    up: &Up,
    app: &mut Client,
    watch: &mut Client,
    thread: &ThreadId,
    lead: &ThreadId,
    model: &str,
) {
    let site = project(app, root, "website").await;
    let ledger = project(app, root, "ledger").await;
    for id in [&site, &ledger] {
        enable(app, watch, id, model, model, model).await;
    }

    let prompt = "Idea: add a dark mode toggle to the website. \
        Send this idea to the right swarm for planning. Report the receipt only.";
    let script = json!([
        {"t":0.2,"key":"chief-open","wait_s":60},
        {"t":0.4,"type":"move","key":"chief-title","wait_s":60},
        {"t":0.6,"focus_key":"composer-input","wait_s":60},
        {"t":0.7,"type":"type","text":prompt,"every":0.005},
        {"t":1.6,"type":"key","name":"Enter"},
        {"t":2.0,"type":"mark","name":"done"}
    ]);
    desktop(root, up, script).await;
    let run = gateway_reply(app, thread, &["ftll_commander"]).await.0;
    let log = transcript(app, thread).await;
    let messages: Vec<_> = log
        .items
        .iter()
        .filter(|i| i.run.as_ref() == Some(&run))
        .collect();
    assert!(
        messages
            .iter()
            .any(|i| matches!(&i.body, TurnItemBody::UserMessage { text, .. } if text.contains(prompt)))
    );
    let website = messages
        .iter()
        .find_map(|item| match &item.body {
            TurnItemBody::Tool {
                name,
                input,
                output: Some(output),
                ..
            } if name == "ftll_commander" && input["action"] == "idea" => Some(receipt(output)),
            _ => None,
        })
        .expect("idea from chat");
    // A different thread submits through OpenCode's MCP link. Its own project
    // is colors, so it must find the owner from the text.
    let csv = "Use ftll_commander exactly once with action idea and text \
        'Export ledger entries as CSV'. Report the receipt only.";
    let both = "Submit exactly 'Make website and ledger notifications consistent' once with \
        ftll_commander action idea. Give no repo hint. Report the receipt only.";
    let accounts = receipt(&ask(app, lead, csv, "ftll_commander", "idea").await);
    let unclear = receipt(&ask(app, thread, both, "ftll_commander", "idea").await);
    // Inspect the persistent origin. A lead can consume its inbox before the
    // test sees the pending message, and a receipt alone says nothing about routing.
    {
        let db = rusqlite::Connection::open_with_flags(
            root.join("data/commander/commander.sqlite"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let deliveries = |id| {
            db.prepare("SELECT project FROM hub_inbox WHERE origin = ?1")
                .unwrap()
                .query_map([format!("idea:{id}")], |row| row.get::<_, String>(0))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap()
        };
        assert_eq!(deliveries(website), [site.as_str()]);
        assert_eq!(deliveries(accounts), [ledger.as_str()]);
        assert!(deliveries(unclear).is_empty());
    }
    assert_eq!(state(app, chief::Command::Snapshot).await.today.ideas_today, 2);
    let mut observer = client(up, root).await;
    observer.request(Request::SubscribeQueue).await.unwrap();
    let StreamItem::Queue(q) = observer.next_item().await else {
        panic!("Inbox")
    };
    let asks: Vec<_> = q.entries.iter().filter(|e| e.key.starts_with("idea:")).collect();
    let [ask] = asks.as_slice() else {
        panic!("one choice")
    };
    assert_eq!(ask.key, format!("idea:{unclear}"));
    for name in ["website", "ledger"] {
        assert!(ask.options.iter().any(|o| o.contains(name)));
    }
    ask.decision_card
        .clone()
        .unwrap()
        .check(Some(&ask.title), &ask.options)
        .unwrap();
    app.command(Command::Queue(queue::Command::Answer {
        entry: ask.key.clone(),
        answer: queue::Answer::Dismiss,
    }))
    .await
    .unwrap();
    println!("Chat reached website and MCP reached ledger. The shared idea asked once and reached neither.");
}

async fn limits(app: &mut Client, thread: &ThreadId, project: &ProjectId, model: &str, target: &ThreadId) {
    // The real Today turn spent tokens. Twenty reservations alone use the entire daily
    // budget, so even the smaller of these two requests must stop before dispatch.
    tokio::time::timeout(WAIT, async {
        loop {
            let today = state(app, chief::Command::Snapshot).await.today;
            assert_eq!(today.budget, 2_000_000);
            if today.tokens > 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("Construct charged the Today turn");
    for (count, reason) in [(21, "at most 20"), (20, "today's budget")] {
        let items: Vec<_> = (1..=count).map(|n| format!("task-{n}")).collect();
        let input = json!({
            "action":"launch", "project":project, "items":items, "brief":"Reply only OK",
            "model":model, "max_parallel":1
        });
        let prompt = format!(
            "Check the batch guard. Call ftll_swarm exactly once with {input}. \
            Do not split or retry. Explain the refusal."
        );
        let denied = ask(app, thread, &prompt, "ftll_swarm", "launch").await;
        assert!(denied.contains(reason), "expected {reason}, got {denied}");
    }
    // Seed the last attributed message at the boundary without paying for eight
    // intermediate turns. FTLL reads the hop from the real thread transcript.
    let relay = format!(
        "[FTLL: local test relay sent this, not the user.]\n\
        [To answer, use the thread tool: action send, thread {target}. Hop 8 of 8.]\n\n\
        Check the relay limit. Call ftll_thread once with action send, thread {target}, text 'Receipt'. \
        Report the error and do not retry."
    );
    let denied = ask(app, thread, &relay, "ftll_thread", "send").await;
    assert!(denied.contains("8 is the most"), "hop cap: {denied}");
    let today = state(app, chief::Command::Snapshot).await.today;
    assert_eq!((today.batches, today.reserved), (0, 0));
    assert!(snapshot(app, target).await.runs.is_empty());
    println!("Item, token and hop limits refused all three requests without dispatch.");
}

async fn delegate(app: &mut Client, watch: &mut Client, thread: &ThreadId, project: &ProjectId, model: &str) {
    let keys = ["sample-27", "sample-83"];
    let input = json!({
        "action":"launch", "project":project, "items":keys, "title":"Samples",
        "brief":"Echo the code {key} in plain text. No tools or formatting.", "max_parallel":2, "model":model
    });
    let launched = ask(
        app,
        thread,
        &format!("Start one batch. Call ftll_swarm once with {input}. Report its id and stop."),
        "ftll_swarm",
        "launch",
    )
    .await;
    assert!(launched.contains("batch-"), "batch: {launched}");
    let prompt = "Run a projectless errand using ftll_chief action errand, reason 'Summarize the harbor note', \
        brief 'Summarize this note in six words. The harbor reopens on Friday. Include Friday. \
        Reply with text only and do not use tools.' Tell me the errand id, then stop.";
    let result = ask(app, thread, prompt, "ftll_chief", "errand").await;
    let settled = hubs(watch, |h| {
        h.batches.iter().any(|b| b.by == thread.as_str() && b.settled())
    })
    .await;
    let [batch] = settled.batches.as_slice() else {
        panic!("one batch")
    };
    assert_eq!(&batch.project, project);
    assert!(launched.contains(batch.id.as_str()));
    assert_eq!(batch.items.len(), keys.len());
    for (i, item) in batch.items.iter().enumerate() {
        assert_eq!(item.state, swarm::ItemState::Done);
        assert_eq!(item.key, keys[i]);
        assert!(item.thread.is_some());
        // The backend can add markup to the answer. Check which item the
        // worker saw, independently of the presentation it chose.
        let answer = item.answer.as_deref().unwrap();
        assert!(
            answer.contains(keys[i]) && !answer.contains(keys[1 - i]),
            "{answer}"
        );
    }
    assert_ne!(batch.items[0].thread, batch.items[1].thread);
    let job = tokio::time::timeout(WAIT * 3, async {
        loop {
            let today = state(app, chief::Command::Snapshot).await.today;
            let [job] = today.errands.as_slice() else {
                panic!("one errand: {result}")
            };
            if !matches!(
                job.state,
                chief::ErrandState::Starting | chief::ErrandState::Running
            ) {
                break job.clone();
            }
            watch.next_item_within(WAIT * 3).await;
        }
    })
    .await
    .expect("errand finished");
    assert_eq!(job.state, chief::ErrandState::Finished);
    assert!(result.contains(&job.id));
    let worker = snapshot(app, job.thread.as_ref().unwrap()).await;
    assert_ne!(&worker.thread.project, project);
    assert_eq!(worker.thread.model.as_deref(), Some(model));
    let Reply::Captain(captain::Reply::File { text, .. }) = app
        .command(Command::Captain(captain::Command::DriveRead {
            captain: captain::CaptainId(chief::ID.into()),
            path: format!("errands/{}.md", job.id),
            revision: None,
        }))
        .await
        .unwrap()
    else {
        panic!("errand result")
    };
    assert!(
        text.split_once("## Result\n\n")
            .unwrap()
            .1
            .to_lowercase()
            .contains("friday")
    );
    println!(
        "Construct launched both batch items. The projectless errand reported Friday in its Drive result."
    );
}

async fn decision(app: &mut Client) -> queue::Entry {
    app.request(Request::SubscribeQueue).await.unwrap();
    tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Queue(q) = app.next_item().await
                && let Some(e) = q.entries.into_iter().find(|e| e.key.starts_with("chief:"))
            {
                break e;
            }
        }
    })
    .await
    .expect("a Construct decision")
}

fn card(question: &str, context: &str, approve: &str, decline: &str) -> serde_json::Value {
    json!({
        "question":question, "context":context,
        "why_human":"Only the owner can authorize this change.",
        "links":[{"kind":"source","label":"Original request"}],
        "options":[
            {"label":"Approve","consequence":approve,
             "diagram":{"action":"mermaid","source":"flowchart LR\n  Request --> Approved"}},
            {"label":"Decline","consequence":decline}
        ],
        "recommendation":approve
    })
}

fn check_card(entry: &queue::Entry, thread: &ThreadId) {
    assert_eq!(entry.thread.as_ref(), Some(thread));
    let mut card = entry.decision_card.clone().expect("decision card");
    card.check(Some(&entry.title), &entry.options).unwrap();
    assert!(
        card.links
            .iter()
            .any(|l| matches!(l, queue::Evidence::Source { .. }))
    );
    assert!(
        card.options
            .iter()
            .any(|o| matches!(o.diagram, Some(queue::Diagram::Mermaid { .. })))
    );
    assert!(card.recommendation.is_some());
}

// Reproduce the end of do-not-disturb with the pending decision still open.
// The return brief is made from completed turns in this window.
async fn returned(app: &mut Client, thread: &ThreadId, key: &str) {
    app.command(Command::Queue(queue::Command::Pause { until: None }))
        .await
        .unwrap();
    app.command(Command::Queue(queue::Command::Seen)).await.unwrap();
    app.request(Request::SubscribeQueue).await.unwrap();
    let q = tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Queue(q) = app.next_item().await
                && q.brief.as_ref().is_some_and(|b| {
                    b.dnd
                        && b.completed
                            .iter()
                            .any(|line| line.thread.as_ref() == Some(thread))
                })
                && q.entries.iter().any(|e| e.key == key)
            {
                break q;
            }
        }
    })
    .await
    .expect("brief and pending approval together");
    check_card(q.entries.iter().find(|e| e.key == key).unwrap(), thread);
    println!("The return brief showed the completed turn alongside the decision card.");
}

async fn nightly(app: &mut Client, watch: &mut Client, project: &ProjectId, model: &str) {
    // Use the scheduler, with the next UTC minute as this fleet's nightly slot.
    let slot = jiff::Timestamp::from_millisecond(ftll_store::now() + 60_000)
        .unwrap()
        .to_zoned(jiff::tz::TimeZone::UTC)
        .strftime("%H:%M")
        .to_string();
    app.command(Command::Dream(dream::Command::Configure {
        project: project.clone(),
        config: dream::Config {
            model: Some(model.into()),
            idle: false,
            nightly: true,
            nightly_at: slot,
            timezone: Some("UTC".into()),
            ..Default::default()
        },
    }))
    .await
    .unwrap();
    let run = tokio::time::timeout(WAIT * 5, async {
        loop {
            let Reply::Dream(dream::Reply::Runs { runs, .. }) = app
                .command(Command::Dream(dream::Command::List {
                    project: project.clone(),
                }))
                .await
                .unwrap()
            else {
                panic!("dream history")
            };
            if let Some(run) = runs
                .into_iter()
                .find(|r| r.trigger == dream::Trigger::Nightly && !r.state.live())
            {
                break run;
            }
            watch.next_item_within(WAIT * 5).await;
        }
    })
    .await
    .expect("the scheduled dream finished");
    assert_eq!(run.state, dream::RunState::Finished, "{:?}", run.message);
    assert_eq!(run.model.as_deref(), Some(model));
    assert!(run.inputs > 0);
    let step = run
        .revised()
        .find(|s| s.path == memory::NOTES || s.path.starts_with("facts/") || s.path.starts_with("topics/"))
        .expect("a new Construct memory revision");
    assert!(step.after > step.before);
    let Reply::Memory(memory::Reply::History { revisions, .. }) = app
        .command(Command::Memory(memory::Command::History {
            project: project.clone(),
            path: step.path.clone(),
        }))
        .await
        .unwrap()
    else {
        panic!("memory history")
    };
    let revision = revisions.iter().find(|r| r.revision == step.after).unwrap();
    assert!(revision.size > 0);
    assert_eq!(revision.actor, memory::Actor::Dream);
    assert_eq!(revision.thread, run.thread);
    println!(
        "Nightly dream {} read {} inputs and revised {} files.",
        run.id,
        run.inputs,
        run.revised().count()
    );
}

async fn pause(app: &mut Client, thread: &ThreadId, project: &ProjectId) {
    // A human decision normally wakes Construct immediately. Decline a proposed
    // merge in a repo without a remote, then check when its reply was delivered.
    let head = "0123456789abcdef0123456789abcdef01234567";
    let card = card(
        "Merge test PR #7?",
        "The repository has no remote.",
        "Merge the test branch.",
        "Leave it open.",
    );
    let prompt = format!(
        "Test a decision. Call ftll_project once with action pr_act, project {project}, \
        number 7, act merge, method squash, head {head}, delete_branch false and reason 'Approval check'. \
        Include this exact decision_card object: {card}. Stop at the approval request. \
        When the user declines, acknowledge with OK and use no tools."
    );
    let result = ask(app, thread, &prompt, "ftll_project", "pr_act").await;
    assert!(result.contains("Asked the user"), "{result}");
    let entry = decision(app).await;
    assert!(result.contains(&entry.key) && entry.detail.contains("pr.act") && entry.detail.contains(head));
    check_card(&entry, thread);
    let paused = state(app, chief::Command::Pause { stop_work: false }).await;
    assert_eq!(paused.state, chief::State::Paused);
    let before = transcript(app, thread).await.runs;
    app.command(Command::Queue(queue::Command::Answer {
        entry: entry.key,
        answer: queue::Answer::Text {
            text: "Decline".into(),
        },
    }))
    .await
    .unwrap();
    let refused = app
        .command(Command::Chief(chief::Command::Errand {
            spec: chief::ErrandSpec {
                brief: "Should stay paused".into(),
                output: None,
                minutes: 1,
                turns: 1,
            },
        }))
        .await
        .unwrap_err();
    assert!(refused.message.contains("paused"));
    let held = state(app, chief::Command::Snapshot).await;
    assert_eq!(held.state, chief::State::Paused);
    assert_eq!(held.today.errands, paused.today.errands);
    assert_eq!(transcript(app, thread).await.runs, before);
    let resume_at = ftll_store::now();
    let resumed = state(app, chief::Command::Resume).await;
    assert_ne!(resumed.state, chief::State::Paused);
    let reply = wake(app, thread, &["declined", "pr.act"]).await;
    assert!(reply.started_at >= resume_at);
    println!("Pause blocked delegation. Resume delivered the held decision to Construct.");
}

async fn desktop(root: &Path, up: &Up, script: serde_json::Value) {
    std::fs::write(root.join("ui.json"), script.to_string()).unwrap();
    let mut desktop = Process::new(Path::new(super::FTLL).with_file_name("ftll-desktop"));
    isolate(&mut desktop, root);
    desktop.env("FTLL_PORT", up.addr.port().to_string()).args([
        "--realtime",
        "--script",
        "ui.json",
        "--snap",
        "ui.png",
        "--size",
        "1320x1140",
        "--at",
        "mark:done",
    ]);
    let output = tokio::time::timeout(
        WAIT * 5,
        tokio::process::Command::from(desktop).kill_on_drop(true).output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(
        output.status.success(),
        "Desktop script: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

async fn approve(root: &Path, up: &Up, app: &mut Client, thread: &ThreadId, target: &ThreadId) {
    app.command(Command::Queue(queue::Command::Pause {
        until: Some(ftll_store::now() + 3_600_000),
    }))
    .await
    .unwrap();
    let card = card(
        "Delete the empty thread?",
        "The fixture has no messages.",
        "Remove the empty thread.",
        "Keep the empty thread.",
    );
    let prompt = format!(
        "This is a disposable empty test thread. Call ftll_thread exactly once with \
        action delete, thread {target}, reason 'Remove the empty fixture'. Pass this exact \
        decision_card object: {card}. Stop when approval is requested. \
        Leave the decision for me. If I return before deciding, write the catch-up from the \
        supplied brief alone, without tools or further work. \
        On approval, acknowledge with OK and use no tools."
    );
    let result = ask(app, thread, &prompt, "ftll_thread", "delete").await;
    assert!(result.contains("Asked the user"), "{result}");
    let mut observer = client(up, root).await;
    let entry = decision(&mut observer).await;
    assert!(entry.detail.contains("thread.delete") && entry.detail.contains(target.as_str()));
    assert_eq!(entry.options, ["Approve", "Decline"]);
    check_card(&entry, thread);
    let key = entry.key;
    returned(&mut observer, thread, &key).await;
    // Construct must leave the decision open for the desktop user.
    wake(app, thread, &["The user returned"]).await;
    assert!(result.contains(&key));
    let mut observer = client(up, root).await;
    assert_eq!(decision(&mut observer).await.key, key);
    observer
        .request(Request::SubscribeShell { after: None })
        .await
        .unwrap();
    loop {
        if let StreamItem::Shell(shell) = observer.next_item().await {
            assert!(shell.threads.iter().any(|t| &t.id == target));
            break;
        }
    }
    let script = json!([
        {"t":0.2,"key":"rail-inbox","wait_s":60},
        {"t":0.5,"key":format!("queue-{key}"),"wait_s":60},
        {"t":0.9,"key":format!("option-{key}-0-0"),"wait_s":60},
        {"t":1.2,"key":format!("submit-{key}"),"wait_s":60},
        {"t":2.0,"type":"mark","name":"done"}
    ]);
    desktop(root, up, script).await;
    tokio::time::timeout(WAIT, async {
        loop {
            if let StreamItem::Event(record) = observer.next_item().await
                && let Event::ThreadDeleted { thread, .. } = record.event
                && &thread == target
            {
                break;
            }
        }
    })
    .await
    .expect("Approve deleted the disposable thread");
    wake(app, thread, &["approved", "thread.delete"]).await;
    let Reply::Chief(chief::Reply::Activity { entries }) = app
        .command(Command::Chief(chief::Command::Activity))
        .await
        .unwrap()
    else {
        panic!("Construct activity")
    };
    for (action, outcome) in [("pr.act", "declined by the user"), ("thread.delete", "it ran")] {
        let count = entries
            .iter()
            .filter(|e| e.action == action && e.outcome == outcome)
            .count();
        assert_eq!(count, 1, "{action} must appear once as {outcome}");
    }
    println!("Inbox Approve ran the exact thread deletion. Construct received the approval.");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs OpenCode and the e2e gateway. Run scripts/e2e/chief.sh"]
async fn construct_delegates_with_limits_and_dreams() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    std::fs::create_dir(root.join("tmp")).unwrap();
    let up = Up::start_with(&root.join("data"), |cmd| isolate(cmd, &root)).unwrap();
    let mut app = client(&up, &root).await;
    app.request(Request::SubscribeFleet).await.unwrap();
    loop {
        if let StreamItem::Fleet(fleet) = app.next_item().await
            && fleet
                .machines
                .iter()
                .any(|m| m.machine.status == ftll_protocol::machine::MachineStatus::Online)
        {
            break;
        }
    }
    let model = endpoint(&mut app).await;
    let project = project(&mut app, &root, "colors").await;
    let Reply::Thread { thread: target } = app
        .command(Command::ThreadCreate {
            project: project.clone(),
            title: Some("Empty fixture".into()),
            model: Some(model.clone()),
            workspace: Default::default(),
        })
        .await
        .unwrap()
    else {
        panic!("disposable thread")
    };
    let mut watch = client(&up, &root).await;
    watch.request(Request::SubscribeHub).await.unwrap();
    state(&mut app, chief::Command::Open).await;
    let h = hubs(&mut watch, |h| {
        h.chief.as_ref().is_some_and(|c| c.thread.is_some())
    })
    .await;
    let captain = h.chief.unwrap();
    let thread = captain.thread.unwrap();
    let scratch = captain.project.unwrap();
    assert_ne!(scratch, project);
    app.command(Command::ThreadConfigure {
        thread: thread.clone(),
        model: Some(model.clone()),
        variant: None,
    })
    .await
    .unwrap();
    snapshot(&mut app, &thread).await;
    // Give the nightly worker a cross-project fact worth keeping, independent of
    // how much of the day's activity the model considers useful tomorrow.
    app.command(Command::Captain(captain::Command::DriveWrite {
        captain: captain::CaptainId(chief::ID.into()),
        path: captain::NOTES.into(),
        text: "The website imports the ledger's CSV export every Friday. Both projects use UTC dates. \
            Local dates caused incorrect totals twice. Both teams fixed this by normalizing to UTC before export.".into(),
        expected_revision: 0,
    }))
    .await
    .unwrap();
    let prompt = "What's running? Call ftll_chief with action today and give me a one-sentence answer.";
    let today = ask(&mut app, &thread, prompt, "ftll_chief", "today").await;
    assert!(today.contains("running") && today.contains("online"), "{today}");
    println!("Construct answered from Today.");
    let lead = enable(&mut app, &mut watch, &project, &model, &model, &model).await;
    limits(&mut app, &thread, &project, &model, &target.id).await;
    delegate(&mut app, &mut watch, &thread, &project, &model).await;
    ideas(&root, &up, &mut app, &mut watch, &thread, &lead, &model).await;
    pause(&mut app, &thread, &project).await;
    approve(&root, &up, &mut app, &thread, &target.id).await;
    nightly(&mut app, &mut watch, &scratch, &model).await;
    up.stop();
}
