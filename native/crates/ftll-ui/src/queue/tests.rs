//! The Inbox driven as a person would: rows open decisions, options and keys answer them, your
//! own words go too, an answered entry gives way to the next, and notifications and the badge
//! follow the commander's queue.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Topic, Update};
use ftll_protocol::queue::{self, Answer, Queue};
use ftll_protocol::{ApprovalDecision, Command, Delivery, RequestId, StreamItem, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use crate::app::{self, State};
use crate::notify::Recorder as Notes;
use crate::view;

#[derive(Default)]
struct Sent(Mutex<Vec<Command>>);

impl Outbox for Sent {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.0.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }

    fn resend(&self, _: RequestId, _: Command, _: Delivery) {}

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Sent>, Arc<Notes>) {
    runtime_at(scene, 760.0)
}

fn runtime_at(scene: fn(&mut State), height: f32) -> (Runtime<State>, Arc<Sent>, Arc<Notes>) {
    let (sent, notes) = (Arc::new(Sent::default()), Arc::new(Notes::default()));
    let mut state = State::default();
    state.notify.sink = Some(notes.clone());
    scene(&mut state);
    state.outbox = Some(sent.clone());
    let mut rt = Runtime::new(
        state,
        view,
        (1180.0, height),
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.on_key = Some(app::on_key);
    rt.frame(0.0);
    (rt, sent, notes)
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
}

fn answers(sent: &Sent) -> Vec<(String, Answer)> {
    sent.0
        .lock()
        .unwrap()
        .iter()
        .filter_map(|c| match c {
            Command::Queue(queue::Command::Answer { entry, answer }) => Some((entry.clone(), answer.clone())),
            _ => None,
        })
        .collect()
}

/// The commander's next queue, changed by `change`.
fn queue_now(rt: &mut Runtime<State>, change: impl FnOnce(&mut Queue)) {
    let mut queue = rt.state.store.queue.clone().unwrap();
    change(&mut queue);
    queue.total = queue.entries.len() as u32;
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Queue,
            item: StreamItem::Queue(Box::new(queue)),
        })
    });
    rt.frame(1.0 / 60.0);
    // The Inbox replaces just the queue above Failed. Compare it with a complete layout
    // through insertions, a brief appearing, removals and replacements of the same length.
    let current = crate::sidebar::list::index(&rt.state);
    let fresh = crate::sidebar::list::built_fresh(&rt.state);
    assert_eq!(current.keys, fresh.keys);
    assert_eq!(current.heights, fresh.heights);
    assert_eq!(current.order, fresh.order);
}

#[test]
fn a_swarm_question_answered_by_its_recommended_option_gives_way_to_the_next() {
    let (mut rt, sent, _) = runtime(super::scenes::question);
    assert!(
        rt.find("queue-source").is_some(),
        "the swarm names itself as the asker"
    );
    assert!(rt.find("attach-answer-notice:n:merge-0").is_none());
    // The transcript's own question card: pick, then submit.
    press(&mut rt, "option-notice:n:merge-0-0");
    press(&mut rt, "submit-notice:n:merge");
    let merge = (
        "notice:n:merge".to_owned(),
        Answer::Text {
            text: "Merge the protocol split first".into(),
        },
    );
    assert_eq!(answers(&sent), std::slice::from_ref(&merge));
    // A second submit while it is on its way sends nothing more.
    press(&mut rt, "submit-notice:n:merge");
    assert_eq!(answers(&sent).len(), 1);
    // The commander clears it on every device: the next decision opens, urgent first.
    queue_now(&mut rt, |q| q.entries.retain(|e| e.key != "notice:n:merge"));
    assert_eq!(rt.state.queue.open.as_deref(), Some("alert:breaker:p-ftll:1"));
    let stopped = super::entry(&rt.state, "alert:breaker:p-ftll:1").unwrap();
    assert_eq!(super::ask_line(&rt.state, stopped), "ftll swarm stopped");
    assert!(
        rt.find("queue-notice:n:merge").is_none(),
        "its row left the Inbox"
    );

    // An agent's question, in your own words.
    press(&mut rt, "queue-ask:q:7");
    press(&mut rt, "typed-ask:q:7-0");
    key(&mut rt, Key::Text("When a line ends".into()));
    press(&mut rt, "submit-ask:q:7");
    assert_eq!(
        answers(&sent).last(),
        Some(&(
            "ask:q:7".to_owned(),
            Answer::Text {
                text: "When a line ends".into()
            }
        ))
    );
}

#[test]
fn commander_gets_the_selected_action_from_the_inbox() {
    for (index, label) in ["Approve", "Decline"].into_iter().enumerate() {
        let (mut rt, sent, _) = runtime(|s| {
            super::scenes::question(s);
            let e = s
                .store
                .queue
                .as_mut()
                .unwrap()
                .entries
                .iter_mut()
                .find(|e| e.key == "notice:n:merge")
                .unwrap();
            e.key = "chief:42".into();
            e.decision_card = None;
            e.options = vec!["Approve".into(), "Decline".into()];
            e.other = false;
            e.recommended = None;
            s.open_entry("chief:42".into());
        });
        press(&mut rt, &format!("option-chief:42-0-{index}"));
        press(&mut rt, "submit-chief:42");
        assert_eq!(
            answers(&sent),
            [("chief:42".into(), Answer::Text { text: label.into() })]
        );
    }
}

/// Switching decisions mid-transition must keep the footer attached and
/// leave only the current decision actionable.
#[test]
fn the_inbox_keeps_the_answers_with_the_open_request() {
    let (mut rt, sent, _) = runtime_at(super::scenes::inbox, 1100.);
    let bounds = |rt: &Runtime<State>| {
        let ([_, top, _, height], _) = rt.presented("inbox-frame").unwrap();
        let ([_, buttons, _, row], _) = rt.presented("inbox-answers").unwrap();
        assert!((top + height - buttons - row).abs() <= 0.5);
        top + height
    };
    let start = bounds(&rt);
    press(&mut rt, "always-per_7");
    assert_eq!(rt.state.queue.permission, Some(ApprovalDecision::Always));
    press(&mut rt, "queue-notice:n:merge");
    let first = bounds(&rt);
    assert_eq!(rt.state.queue.permission, None);
    for _ in 0..6 {
        rt.frame(1.0 / 120.0);
        bounds(&rt);
    }
    let end = bounds(&rt);
    assert!(
        start < first && first < end,
        "Inbox bottom should grow over several frames, got {start}, {first}, {end}"
    );
    press(&mut rt, "queue-approval:t-proto:per_7");
    for _ in 0..60 {
        rt.frame(1.0 / 120.0);
        bounds(&rt);
    }
    assert!((bounds(&rt) - start).abs() <= 0.5);
    assert!(rt.state.queue.permission.is_none());
    press(&mut rt, "decline-per_7");
    queue_now(&mut rt, |q| {
        let e = q
            .entries
            .iter_mut()
            .find(|e| e.key == "approval:t-proto:per_7")
            .unwrap();
        if let ftll_protocol::TurnItemBody::ApprovalRequest { resources, .. } =
            &mut e.item.as_mut().unwrap().body
        {
            resources.push("cargo test -p ftll-ui".into());
        }
    });
    assert!(rt.state.queue.permission.is_none());
    press(&mut rt, "queue-later");
    assert_ne!(rt.state.queue.open.as_deref(), Some("approval:t-proto:per_7"));
    assert!(answers(&sent).is_empty());
}

#[test]
fn inbox_navigation_respects_the_request_or_destination_the_user_picked() {
    let (mut rt, _, notes) = runtime(crate::scenes::hill::home_review);
    let second = rt.state.store.queue.as_ref().unwrap().entries[1].key.clone();
    notes.withdrawn.lock().unwrap().clear();
    press(&mut rt, &format!("home-review-{second}"));
    assert_eq!(rt.state.queue.open.as_ref(), Some(&second));
    assert_eq!(*notes.withdrawn.lock().unwrap(), [super::note_id(&second)]);

    let (mut rt, sent, _) = runtime(crate::scenes::projects);
    press(&mut rt, "rail-inbox");
    assert!(rt.find("queue-clear").is_none(), "no empty claim while loading");
    rt.update(|s, _| super::scenes::swarm_ask(s));
    rt.frame(0.);
    assert_eq!(rt.state.queue.open.as_deref(), Some("notice:n:merge"));

    assert!(answers(&sent).is_empty());
    let (mut rt, sent, _) = runtime(crate::scenes::projects);
    press(&mut rt, "rail-inbox");
    press(&mut rt, "rail-threads");
    rt.update(|s, _| super::scenes::swarm_ask(s));
    rt.frame(0.);
    assert!(rt.state.queue.open.is_none());
    assert!(answers(&sent).is_empty());
}

#[test]
fn the_inbox_follows_a_hold_a_brief_and_the_last_answer() {
    let (mut rt, sent, _) = runtime_at(super::scenes::held, 1300.);
    assert!(rt.find("held-settings").is_some() && rt.find("held-deliver").is_none());
    assert!(
        rt.find("held-alert:breaker:p-ftll:1").is_none(),
        "urgent alerts bypass quiet hours"
    );
    queue_now(&mut rt, |q| {
        q.held = Some(ftll_protocol::hub::outbox::Held::Dnd {
            until: q.held.unwrap().until(),
        })
    });
    press(&mut rt, "held-deliver");
    assert!(
        sent.0
            .lock()
            .unwrap()
            .contains(&Command::Queue(queue::Command::Pause { until: None }))
    );
    queue_now(&mut rt, |q| {
        q.held = None;
        q.entries.retain(|e| e.key == "notice:n:merge");
        q.brief = Some(super::scenes::brief());
    });
    press(&mut rt, "queue-brief-read");
    assert!(rt.find("queue-brief-Waiting on you").is_none());
    assert!(rt.find("queue-brief-Unread from your swarms").is_none());
    press(&mut rt, "brief-open-notice:n:merge");
    assert_eq!(rt.state.queue.open.as_deref(), Some("notice:n:merge"));
    press(&mut rt, "queue-later");
    assert!(answers(&sent).is_empty());
    press(&mut rt, "rail-inbox");
    queue_now(&mut rt, |q| q.entries.clear());
    press(&mut rt, "queue-brief-page-dismiss");
    queue_now(&mut rt, |q| q.brief = None);
    press(&mut rt, "queue-back");
    assert_eq!(rt.state.sidebar.view, crate::sidebar::View::Threads);
    assert!(rt.state.queue.open.is_none());
}

#[test]
fn an_approval_from_another_machine_is_answered_from_the_inbox_by_click_or_key() {
    let (mut rt, sent, _) = runtime_at(super::scenes::inbox, 1100.);
    assert_eq!(rt.state.queue.open.as_deref(), Some("approval:t-proto:per_7"));
    key(&mut rt, Key::Enter);
    assert!(answers(&sent).is_empty(), "no default grant");
    press(&mut rt, "decline-per_7");
    press(&mut rt, "approve-per_7");
    assert_eq!(rt.state.queue.permission, Some(ApprovalDecision::Once));
    assert!(answers(&sent).is_empty(), "selection alone sends nothing");
    press(&mut rt, "permission-send-per_7");
    key(&mut rt, Key::Enter);
    assert_eq!(
        answers(&sent),
        [(
            "approval:t-proto:per_7".to_owned(),
            Answer::Approval {
                decision: ApprovalDecision::Once
            }
        )]
    );
    // A swarm's question dismissed from its card.
    press(&mut rt, "queue-notice:n:merge");
    press(&mut rt, "dismiss-notice:n:merge");
    assert_eq!(
        answers(&sent).last().map(|(_, a)| a.clone()),
        Some(Answer::Dismiss)
    );
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.queue.open, None, "esc leaves the page");
    // A refusal (answered on another device first) says why on the entry.
    press(&mut rt, "queue-ask:q:7");
    press(&mut rt, "option-ask:q:7-0-0");
    press(&mut rt, "submit-ask:q:7");
    let request = rt.state.queue.sent.last().unwrap().1.clone();
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Failed {
            request,
            command: None,
            error: ftll_protocol::RpcError::new(
                ftll_protocol::ErrorCode::Conflict,
                "already answered: Every frame",
            ),
        })
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.find("queue-error").is_some());
}

#[test]
fn notifications_and_the_badge_follow_the_queue_once_each() {
    let (mut rt, sent, notes) = runtime_at(super::scenes::held, 1600.0);
    // First sight says what is, not what happened: nothing posts. The badge is the total.
    assert!(notes.posted.lock().unwrap().is_empty());
    assert_eq!(notes.badges.lock().unwrap().last(), Some(&5));
    assert!(
        rt.find("queue-held").is_some(),
        "quiet hours, said above the Inbox"
    );
    let fresh = |key: &str, notify: bool| ftll_protocol::queue::Entry {
        key: key.into(),
        notify,
        ..rt.state.store.queue.as_ref().unwrap().entries[2].clone()
    };
    let (quiet, loud) = (fresh("notice:n:quiet", false), fresh("notice:n:loud", true));
    queue_now(&mut rt, |q| q.entries.extend([quiet.clone(), loud.clone()]));
    let posted: Vec<String> = notes
        .posted
        .lock()
        .unwrap()
        .iter()
        .map(|n| n.id.clone())
        .collect();
    assert_eq!(posted, ["queue-notice:n:loud"], "the construct's policy decides");
    assert_eq!(notes.posted.lock().unwrap()[0].title, "ftll swarm asks");
    // The same queue again posts nothing; answered elsewhere, it is withdrawn.
    queue_now(&mut rt, |_| {});
    assert_eq!(notes.posted.lock().unwrap().len(), 1);
    queue_now(&mut rt, |q| q.entries.retain(|e| e.key != "notice:n:loud"));
    assert!(
        notes
            .withdrawn
            .lock()
            .unwrap()
            .contains(&"queue-notice:n:loud".to_owned())
    );
    assert_eq!(notes.badges.lock().unwrap().last(), Some(&6));
    queue_now(&mut rt, |q| q.entries.reverse());
    assert!(
        rt.find("thread-t-copy").is_some(),
        "Failed stays below the decisions"
    );

    // The brief, read and put away; do not disturb from Settings.
    queue_now(&mut rt, |q| {
        q.brief = Some(ftll_protocol::queue::Brief {
            completed: vec![ftll_protocol::queue::Line {
                text: "Event log in SQLite finished on studio".into(),
                thread: Some("t-sqlite".into()),
                project: None,
            }],
            ..Default::default()
        })
    });
    press(&mut rt, "queue-brief-read");
    assert!(rt.find("queue-brief-page").is_some());
    assert!(
        rt.find("queue-brief-read").is_none(),
        "an open brief offers no Read, only Dismiss"
    );
    press(&mut rt, "queue-brief-dismiss");
    rt.update(|s: &mut State, _| s.open_settings_page(ftll_protocol::settings::Page::Notifications));
    rt.frame(1.0 / 60.0);
    press(&mut rt, "queue-pause-60");
    let now = rt.state.sidebar.now();
    let sent = sent.0.lock().unwrap();
    assert!(sent.contains(&Command::Queue(queue::Command::BriefDismiss)));
    assert_eq!(
        sent.last(),
        Some(&Command::Queue(queue::Command::Pause {
            until: Some(now + 3_600_000)
        }))
    );
}

#[test]
fn push_hooks_in_the_inbox_answer_only_the_open_request() {
    let (mut rt, sent, _) = runtime(super::scenes::push_hooks);
    let (open_x, open_y) = rt.find("queue-open-thread").unwrap();
    let (skip_x, skip_y) = rt.find("git-hook-skip").unwrap();
    assert!(open_x < skip_x && (open_y - skip_y).abs() < 1.0);
    press(&mut rt, "queue-open-thread");
    assert_eq!(rt.state.selected, Some(ThreadId::from("t-proto")));
    assert!(rt.state.queue.open.is_none() && answers(&sent).is_empty());
    if rt.state.sidebar.view != crate::sidebar::View::Inbox {
        press(&mut rt, "rail-inbox");
    }
    press(&mut rt, "queue-ask:push:test");
    press(&mut rt, "git-hook-allow");
    assert_eq!(
        answers(&sent),
        vec![(
            "ask:push:test".into(),
            Answer::Text {
                text: "Allow once".into()
            }
        )]
    );
}

#[test]
fn secret_requests_wipe_the_masked_field_on_switch_submit_and_dismiss() {
    let (mut rt, sent, _) = runtime(|s| {
        super::scenes::secret_request(s);
        s.queue.private = Default::default();
    });
    press(&mut rt, "secret-input");
    rt.paste("never-print-this");
    rt.frame(1.0 / 60.0);
    let field = &rt.state.queue.private.value;
    assert!(field.is_secure() && !field.is_revealed());
    assert_eq!(field.text, "never-print-this");
    assert!(!format!("{field:?}").contains("never-print-this"));
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("never-print-this"))
    );
    press(&mut rt, "secret-source-Enter a value");
    assert_eq!(rt.state.queue.private.value.text, "never-print-this");
    press(&mut rt, "secret-source-1Password");
    assert!(rt.state.queue.private.value.text.is_empty());
    press(&mut rt, "secret-input");
    rt.paste("op://demo/registry/token");
    key(&mut rt, Key::Enter);
    assert!(rt.state.queue.private.value.text.is_empty());
    assert!(answers(&sent).is_empty());
    let cmds = sent.0.lock().unwrap();
    assert!(
        matches!(cmds.last(), Some(Command::Tool(ftll_protocol::tool::Command::SecretAnswer {
        one_password: true, value, question
    })) if value.expose() == "op://demo/registry/token" && question.as_str() == "secret:test")
    );
    assert!(!format!("{cmds:?}").contains("op://"));
    let (mut rt, sent, _) = runtime(super::scenes::secret_manual);
    assert!(rt.find("secret-source-1Password").is_none());
    queue_now(&mut rt, |q| q.one_password_available = true);
    press(&mut rt, "secret-source-1Password");
    press(&mut rt, "secret-input");
    rt.paste("op://demo/registry/token");
    queue_now(&mut rt, |q| q.one_password_available = false);
    assert!(rt.find("secret-source-1Password").is_none());
    assert!(rt.state.queue.private.value.text.is_empty());
    assert!(!rt.state.queue.private.reference);
    press(&mut rt, "secret-input");
    rt.paste("forget-this");
    press(&mut rt, "secret-decline");
    assert!(rt.state.queue.private.value.text.is_empty());
    assert_eq!(answers(&sent), vec![("ask:secret:test".into(), Answer::Dismiss)]);
}
