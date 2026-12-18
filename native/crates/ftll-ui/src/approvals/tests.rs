//! Approvals, questions and the mode picker, driven through the views as a user would.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Topic, Update};
use ftll_protocol::{
    ApprovalDecision, Command, EventRecord, ItemStatus, RequestId, Seq, StreamItem, ThreadId, TurnItem,
};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::scenes::{self, THREAD, command_body};
use crate::app::State;
use crate::view;

#[derive(Default)]
struct Recorder {
    sent: Mutex<Vec<Command>>,
}

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.sent.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}
}

impl Recorder {
    fn take(&self) -> Vec<Command> {
        std::mem::take(&mut *self.sent.lock().unwrap())
            .into_iter()
            // Usage limits (U6): what opening a thread asks for isn't the cards'.
            .filter(|c| !matches!(c, Command::UsageLimits { .. }))
            .collect()
    }
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    let mut rt = Runtime::new(
        state,
        view,
        (1180.0, 760.0),
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.on_key = Some(crate::app::on_key);
    rt.frame(0.0);
    (rt, recorder)
}

fn press(rt: &mut Runtime<State>, key: &str) {
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

fn bare(rt: &mut Runtime<State>, key: Key, shift: bool) {
    rt.key(KeyEvent {
        key,
        mods: Mods {
            shift,
            ..Mods::default()
        },
    });
    rt.frame(1.0 / 60.0);
}

fn approvals_sent(recorder: &Recorder) -> usize {
    recorder
        .take()
        .iter()
        .filter(|c| matches!(c, Command::ApprovalRespond { .. }))
        .count()
}

fn type_text(rt: &mut Runtime<State>, text: &str) {
    rt.key(KeyEvent {
        key: Key::Text(text.into()),
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
}

fn approval(decision: ApprovalDecision) -> Command {
    Command::ApprovalRespond {
        thread: THREAD.into(),
        approval: "per_push".into(),
        decision,
    }
}

#[test]
fn each_approval_button_sends_its_decision() {
    let (mut rt, recorder) = runtime(scenes::approval_command);
    assert!(
        rt.find("needs-attention").is_some(),
        "the header says the thread waits"
    );
    press(&mut rt, "approve-per_push");
    assert_eq!(recorder.take(), [approval(ApprovalDecision::Once)]);
    press(&mut rt, "always-per_push");
    assert!(recorder.take().is_empty(), "checking a scope does not grant it");
    press(&mut rt, "approve-per_push");
    assert_eq!(recorder.take(), [approval(ApprovalDecision::Always)]);
    press(&mut rt, "decline-per_push");
    assert_eq!(recorder.take(), [approval(ApprovalDecision::Reject)]);
}

#[test]
fn with_text_in_the_composer_return_is_the_composers() {
    let (mut rt, recorder) = runtime(scenes::approval_command);
    press(&mut rt, "composer-input");
    type_text(&mut rt, "hold on");
    // Composer: Return sends (queued behind the run) and empties the field, after which esc
    // would rightly be the card's; so esc first, while the text is there.
    bare(&mut rt, Key::Escape, false);
    bare(&mut rt, Key::Enter, false);
    assert_eq!(approvals_sent(&recorder), 0, "no card key fired");
}

fn upsert(rt: &mut Runtime<State>, seq: u64, item: TurnItem) {
    let update = Update::Stream {
        topic: Topic::Thread(THREAD.into()),
        item: StreamItem::Event(EventRecord {
            seq: Seq(seq),
            at: 0,
            event: ftll_protocol::Event::ItemUpserted { item },
        }),
    };
    rt.update(move |s, _| s.apply(update));
    rt.frame(2.0 / 60.0);
}

fn second_approval() -> TurnItem {
    let mut body = command_body(None);
    if let ftll_protocol::TurnItemBody::ApprovalRequest {
        approval, subagent, ..
    } = &mut body
    {
        *approval = "per_child".into();
        *subagent = Some("general".into());
    }
    TurnItem {
        started_at: None,
        ended_at: None,
        parent: None,
        id: "a2".into(),
        thread: THREAD.into(),
        run: Some("r1".into()),
        ordinal: 3,
        status: ItemStatus::Running,
        body,
    }
}

// Review 2, P2.
#[test]
fn only_the_card_the_shortcuts_answer_shows_them() {
    let (mut rt, recorder) = runtime(scenes::approval_command);
    upsert(&mut rt, 20, second_approval());
    assert!(
        rt.find("approve-per_push-hint").is_some(),
        "the oldest card shows ↵"
    );
    assert!(
        rt.find("approve-per_child-hint").is_none(),
        "a newer card shows none"
    );
    assert!(
        rt.find("approve-per_child").is_some(),
        "its buttons still work by click"
    );
    bare(&mut rt, Key::Enter, false);
    assert_eq!(
        recorder.take(),
        [approval(ApprovalDecision::Once)],
        "↵ answers the card that showed it"
    );
}

fn held(rt: &mut Runtime<State>, request: &str, command: Command) {
    let update = Update::Failed {
        request: RequestId(request.into()),
        command: Some(command),
        error: ftll_protocol::RpcError::new(
            ftll_protocol::ErrorCode::Untrusted,
            "This folder has its own OpenCode config (/work/ftll/opencode.json), which can run plugins, MCP servers and formatter commands. FTLL's modes cover the agent's tool actions, not what this config runs.",
        ),
    };
    rt.update(move |s, _| s.apply(update));
    rt.frame(2.0 / 60.0);
}

fn replied(rt: &mut Runtime<State>, request: &str) {
    let update = Update::Replied {
        request: RequestId(request.into()),
        reply: ftll_protocol::Reply::Accepted,
    };
    rt.update(move |s, _| s.apply(update));
    rt.frame(3.0 / 60.0);
}

// Review 4: a project whose config loads plugins asks the user, and what it held goes again once
// they chose.
#[test]
fn a_held_message_asks_about_the_folders_config_and_goes_once_the_user_chose() {
    let (mut rt, recorder) = runtime(scenes::approval_command);
    let project = rt
        .state
        .store
        .shell
        .thread(&THREAD.into())
        .unwrap()
        .project
        .clone();
    let message = Command::MessageSend {
        thread: THREAD.into(),
        text: "push it".into(),
        attachments: Vec::new(),
        delivery: ftll_protocol::composer::Delivery::Queue,
    };
    held(&mut rt, "cancelled", message.clone());
    bare(&mut rt, Key::Escape, false);
    assert!(rt.find("trust-card").is_none());
    assert!(recorder.take().is_empty());
    held(&mut rt, "earlier", message.clone());
    assert!(rt.find("trust-card").is_some());
    assert!(
        rt.find("banner").is_none(),
        "the card says it; the banner doesn't repeat it"
    );
    press(&mut rt, "trust-without");
    assert_eq!(
        recorder.take(),
        [Command::ProjectTrustSet {
            project: project.clone(),
            trust: ftll_protocol::ProjectTrust::WithoutProjectConfig,
        }]
    );
    assert!(rt.find("trust-card").is_none());
    replied(&mut rt, "r1");
    assert_eq!(recorder.take(), [message], "the held message goes again");

    rt.update(|s, _| s.start_draft(project.clone(), "Review this patch".into()));
    let [create]: [Command; 1] = recorder.take().try_into().expect("one thread create");
    let request = rt.state.opening().unwrap();
    held(&mut rt, request.as_str(), create.clone());
    press(&mut rt, "trust-yes");
    assert_eq!(
        recorder.take(),
        [Command::ProjectTrustSet {
            project,
            trust: ftll_protocol::ProjectTrust::Trusted,
        }]
    );
    replied(&mut rt, "r1");
    assert_eq!(recorder.take(), [create], "and a held thread starts");
    assert!(matches!(
        &rt.state.prompt_link,
        Some(crate::prompt_links::Pending::Opening { request, prompt })
            if rt.state.opens_on(request) && prompt == "Review this patch"
    ));
}
