//! Inbox scenes: the decision queue with mixed entries (an approval from another machine, the
//! swarm's question, an agent's question, an alert), a swarm's question open with its options,
//! the catch-up brief after do-not-disturb, and the Notifications settings page.

use ftll_client::{Topic, Update};
use ftll_protocol::hub::outbox::{Held, Mode};
use ftll_protocol::queue::{Brief, Entry, Kind, Line, Queue};
use ftll_protocol::{StreamItem, ThreadStatus};

use crate::app::State;
use crate::scenes::SCENE_EPOCH;

/// The scenes' now: what `crate::scenes::connected` sets the sidebar's clock to.
const NOW: i64 = SCENE_EPOCH + 4 * 3_600_000;

pub(crate) fn entry(key: &str, kind: Kind, minutes_ago: i64, title: &str) -> Entry {
    Entry {
        key: key.into(),
        kind,
        urgent: false,
        at: NOW - minutes_ago * 60_000,
        title: title.into(),
        detail: String::new(),
        project: Some("p-ftll".into()),
        thread: None,
        machine: None,
        swarm: false,
        options: Vec::new(),
        recommended: None,
        other: false,
        in_thread: false,
        decision_card: None,
        push_hooks: None,
        secret_name: None,
        approval: None,
        notify: true,
        failed: None,
        item: None,
    }
}

/// Keep the Inbox row and the command it opens in the same thread.
fn command_approval(
    thread: &str,
    machine: Option<ftll_protocol::MachineId>,
    at: i64,
    command: &str,
    rule: Option<&str>,
) -> Entry {
    let item = ftll_protocol::TurnItem {
        id: "i-per7".into(),
        thread: thread.into(),
        run: Some(ftll_protocol::RunId(format!("r-{thread}"))),
        ordinal: 4,
        status: ftll_protocol::ItemStatus::Running,
        body: ftll_protocol::TurnItemBody::ApprovalRequest {
            approval: "per_7".into(),
            action: "bash".into(),
            resources: vec![command.into()],
            decision: None,
            kind: ftll_protocol::ApprovalKind::Command,
            always: rule.into_iter().map(String::from).collect(),
            diff: None,
            reason: None,
            subagent: None,
        },
        parent: None,
        started_at: Some(at),
        ended_at: None,
    };
    let mut options = vec!["Allow once".into()];
    if rule.is_some() {
        options.push("Always allow".into());
    }
    options.push("Deny".into());
    Entry {
        thread: Some(item.thread.clone()),
        machine,
        at,
        item: Some(Box::new(item)),
        options,
        approval: Some("per_7".into()),
        ..entry(
            &format!("approval:{thread}:per_7"),
            Kind::Approval,
            0,
            &format!("Run {command}"),
        )
    }
}

fn swarm_question() -> Entry {
    Entry {
        detail: "The protocol split and the event log both touch `rpc.rs`. Merging the split first means \
                 the log's branch rebases onto it; holding it keeps the log's review small."
            .into(),
        swarm: true,
        thread: Some("t-pm".into()),
        machine: Some("this-mac".into()),
        options: vec![
            "Merge the protocol split first".into(),
            "Hold it until the event log lands".into(),
            "Ask me again tomorrow".into(),
        ],
        recommended: Some(0),
        other: true,
        ..entry(
            "notice:n:merge",
            Kind::Notice,
            12,
            "Which lands first, the protocol split or the event log?",
        )
    }
}

/// The incoming question in the Inbox motion scene.
pub(crate) fn dream_question() -> Entry {
    Entry {
        swarm: true,
        thread: Some("t-pm".into()),
        machine: Some("this-mac".into()),
        options: vec!["Before the build".into(), "After the build".into()],
        other: true,
        ..entry(
            "notice:a1:arrived",
            Kind::Notice,
            0,
            "Should the dream run before or after the nightly build?",
        )
    }
}

fn entries() -> Vec<Entry> {
    use ftll_protocol::queue::{Decision, Evidence, OptionChange};
    let mut entries = vec![
        Entry {
            urgent: true,
            swarm: true,
            thread: Some("t-pm".into()),
            detail: "Its last 5 turns failed, so it stopped until you resume it.".into(),
            options: vec!["Resume".into()],
            recommended: Some(0),
            ..entry("alert:breaker:p-ftll:1", Kind::Alert, 3, "Stopped")
        },
        command_approval(
            "t-proto",
            Some("studio".into()),
            NOW - 41 * 60_000,
            "cargo test -p ftll-protocol --test it",
            Some("cargo test *"),
        ),
        swarm_question(),
        Entry {
            thread: Some("t-stream".into()),
            machine: Some("this-mac".into()),
            options: vec!["Every 16 ms".into(), "Every frame".into()],
            other: true,
            ..entry(
                "ask:q:7",
                Kind::Question,
                8,
                "How often should streamed text flush?",
            )
        },
        Entry {
            project: None,
            machine: Some("studio".into()),
            notify: false,
            detail: "They go once it is back.".into(),
            ..entry(
                "alert:offline:studio:1",
                Kind::Alert,
                2,
                "Offline, 2 messages waiting",
            )
        },
    ];
    for e in &mut entries {
        let (context, why, changes) = match e.key.as_str() {
            "approval:t-proto:per_7" => (
                "The tests run in the current worktree on studio.",
                "This command falls outside the rules you set for this thread.",
                [
                    "Run this command now.",
                    "Remember this rule for this thread.",
                    "Send a refusal to the agent.",
                ],
            ),
            "notice:n:merge" => (
                "The protocol split and the event log both change rpc.rs.",
                "You decide which review gets priority this week.",
                [
                    "Rebase the event log after the merge.",
                    "Rebase the protocol split after review.",
                    "Leave both branches open.",
                ],
            ),
            _ => continue,
        };
        e.detail.clear();
        e.decision_card = Some(Box::new(Decision {
            question: e.title.clone(),
            context: context.into(),
            why_human: why.into(),
            links: vec![Evidence::Source {
                label: "Source thread".into(),
            }],
            options: e
                .options
                .iter()
                .zip(changes)
                .map(|(label, consequence)| OptionChange {
                    label: label.clone(),
                    consequence: consequence.into(),
                    diagram: None,
                })
                .collect(),
            recommendation: None,
        }));
    }
    entries
}

fn ordered(mut entries: Vec<Entry>) -> Vec<Entry> {
    entries.sort_by(ftll_protocol::queue::order);
    entries
}

// Hub finish (H11)
/// The swarm's question waiting in the Inbox: what its overview's Outbox leads with.
pub(crate) fn swarm_ask(s: &mut State) {
    let mut ask = swarm_question();
    ask.at = SCENE_EPOCH - 12 * 60_000;
    with_queue(
        s,
        Queue {
            entries: vec![ask],
            total: 1,
            ..Queue::default()
        },
    );
}

pub(crate) fn pending_cleanup(s: &mut State) {
    use ftll_protocol::queue::{Decision, Evidence, OptionChange};
    let mut ask = entry(
        "cleanup:activate:1",
        Kind::Notice,
        4,
        "Activate the cleanup for ftll?",
    );
    ask.thread = Some("t-sqlite".into());
    ask.options = vec!["Activate cleanup".into(), "Turn off automatic cleanup".into()];
    ask.recommended = Some(0);
    ask.decision_card = Some(Box::new(Decision {
        question: ask.title.clone(),
        context: "#42 Simulator image missing\nUp to 2 cleanup starts per UTC day, within Construct's budget.".into(),
        links: vec![Evidence::Thread { label: "Issue #42 · reporting thread".into(), thread:"t-sqlite".into() }],
        options: vec![
            OptionChange {label:ask.options[0].clone(), consequence: "Start the project swarm for these issues and future eligible reports. Each worker opens a PR for review. Pause still applies.".into(), diagram: None},
            OptionChange {label:ask.options[1].clone(), consequence: "Leave these issues open. No automatic work starts until you turn cleanup on again.".into(), diagram: None}
        ],
        recommendation: None,
        why_human: "The project swarm is asleep. Only you can authorize ongoing work in this repository.".into(),
    }));
    with_queue(s, queue(vec![ask]));
}

pub fn cleanup(s: &mut State) {
    base(s);
    pending_cleanup(s);
    s.open_entry("cleanup:activate:1".into());
}

pub(crate) fn with_queue(s: &mut State, queue: Queue) {
    s.apply(Update::Stream {
        topic: Topic::Queue,
        item: StreamItem::Queue(Box::new(queue)),
    });
}

fn base(s: &mut State) {
    crate::scenes::projects(s);
    for thread in &mut s.store.shell.threads {
        match thread.id.as_str() {
            "t-proto" => thread.status = ThreadStatus::NeedsApproval,
            "t-copy" => thread.status = ThreadStatus::Failed,
            _ => {}
        }
    }
    s.sidebar.view = crate::sidebar::View::Inbox;
}

fn queue(entries: Vec<Entry>) -> Queue {
    let entries = ordered(entries);
    Queue {
        total: entries.len() as u32,
        entries,
        mode: Mode::Balanced,
        ..Queue::default()
    }
}

/// The two waits in Home's sidebar are also the two requests in its Inbox.
pub(crate) fn home_requests(s: &mut State) {
    let stage = s.store.shell.thread(&"t-stage".into()).expect("staging thread");
    let approval = command_approval(
        stage.id.as_str(),
        stage.machine.clone(),
        stage.updated_at,
        "sqlx migrate run",
        None,
    );
    let mut question = swarm_question();
    question.at = s.sidebar.now() - 12 * 60_000;
    with_queue(s, queue(vec![approval, question]));
}

/// The Inbox with everything mixed in it, the approval from studio open.
pub fn inbox(s: &mut State) {
    base(s);
    with_queue(s, queue(entries()));
    s.open_entry("approval:t-proto:per_7".into());
}

/// The swarm's question open, its recommended option lit.
pub fn question(s: &mut State) {
    base(s);
    with_queue(s, queue(entries()));
    s.open_entry("notice:n:merge".into());
}

pub fn push_hooks(s: &mut State) {
    base(s);
    crate::git::actions_scenes::host(s, "t-proto");
    let mut ask = entry("ask:push:test", Kind::Question, 1, "Push 2 commits");
    ask.machine = Some("this-mac".into());
    ask.thread = Some("t-proto".into());
    ask.push_hooks = Some(ftll_protocol::git::PushHooks {
        preview: Some(crate::git::actions_scenes::outgoing()),
        project: "p-ftll".into(),
        thread: ask.thread.clone(),
        destination: "origin/ftll/diff-view".into(),
        names: vec![".git/hooks/pre-push".into()],
        digest: "a".repeat(64),
    });
    with_queue(s, queue(vec![ask]));
    s.open_entry("ask:push:test".into());
}

pub(crate) fn brief() -> Brief {
    let line = |text: &str, thread: Option<&str>| Line {
        text: text.into(),
        thread: thread.map(Into::into),
        project: Some("p-ftll".into()),
    };
    Brief {
        from: NOW - 3 * 3_600_000,
        to: NOW - 60_000,
        dnd: true,
        completed: vec![line(
            "Event log in SQLite finished on studio (3 turns)",
            Some("t-sqlite"),
        )],
        blocked: vec![line(
            "Split the protocol into modules waits for you",
            Some("t-proto"),
        )],
        failed: vec![line(
            "Tighten the landing page copy failed on this-mac",
            Some("t-copy"),
        )],
        unread: vec![line(
            "Which lands first, the protocol split or the event log?",
            Some("t-pm"),
        )],
        decisions: vec![line("Allowed `git push` once", None)],
        merged: vec![line("#41 merged: Settings from one schema", Some("t-sqlite"))],
    }
}

/// Back from do-not-disturb: the brief at the Inbox's top, open in the main column.
pub fn catch_up(s: &mut State) {
    base(s);
    let mut queue = queue(
        entries()
            .into_iter()
            .filter(|e| matches!(e.kind, Kind::Approval | Kind::Notice))
            .collect(),
    );
    queue.brief = Some(brief());
    with_queue(s, queue);
    s.open_brief();
}

/// Quiet hours hold notifications. Every request is still available.
pub fn held(s: &mut State) {
    base(s);
    let mut queue = queue(entries());
    queue.held = Some(Held::Quiet {
        until: NOW + 7 * 3_600_000,
    });
    for e in &mut queue.entries {
        e.notify = e.urgent;
    }
    with_queue(s, queue);
    s.open_entry(super::HELD.into());
}

/// The Notifications settings page: the attention policy, and do-not-disturb on.
pub fn settings(s: &mut State) {
    base(s);
    let mut queue = queue(entries());
    queue.dnd_until = Some(NOW + 45 * 60_000);
    queue.held = Some(Held::Dnd {
        until: NOW + 45 * 60_000,
    });
    with_queue(s, queue);
    s.open_settings_page(ftll_protocol::settings::Page::Notifications);
    let mut values = ftll_protocol::settings::Values::default();
    for (key, value) in [
        ("attention.quiet_hours", serde_json::json!(true)),
        ("attention.timezone", serde_json::json!("Europe/Berlin")),
    ] {
        values.put(key, ftll_protocol::settings::Level::Global, Some(value));
    }
    s.settings.commander = Some(values);
}

pub fn secret_manual(s: &mut State) {
    crate::scenes::projects(s);
    s.sidebar.view = crate::sidebar::View::Inbox;
    for thread in &mut s.store.shell.threads {
        if thread.id.as_str() == "t-proto" {
            thread.title = "Release build".into();
            thread.status = ThreadStatus::NeedsApproval;
        }
    }
    let mut ask = entry(
        "ask:secret:test",
        Kind::Question,
        1,
        "The release build needs a token to download private packages.",
    );
    ask.thread = Some("t-proto".into());
    ask.machine = Some("forge".into());
    ask.secret_name = Some("REGISTRY_TOKEN".into());
    with_queue(s, queue(vec![ask]));
    s.open_entry("ask:secret:test".into());
    s.queue.private.value = rune::TextEdit::new("fictional-demo-value").secure();
}

pub fn secret_request(s: &mut State) {
    secret_manual(s);
    s.store.queue.as_mut().unwrap().one_password_available = true;
}

pub fn secret_reference(s: &mut State) {
    secret_request(s);
    s.queue.private.reference = true;
    s.queue.private.value = rune::TextEdit::default().secure();
}

pub(crate) fn workflow_diff(s: &mut State) {
    s.queue.candidate.display(
        "9c05477a0cca35381987ec93fca6609f0d2dd304",
        "diff --git a/.github/workflows/ci.yml b/.github/workflows/ci.yml
--- a/.github/workflows/ci.yml
+++ b/.github/workflows/ci.yml
@@ -9,4 +9,4 @@ jobs:
   test:
-    runs-on: ubuntu-22.04
+    runs-on: ubuntu-24.04
     steps:
       - uses: actions/checkout@v4
",
    );
    s.sync_item();
}
