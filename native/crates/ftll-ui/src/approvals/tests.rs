//! Approvals, questions and the mode picker, driven through the views as a user would.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Topic, Update};
use ftll_protocol::{
    Answers, ApprovalDecision, Command, EventRecord, ItemStatus, RequestId, RuntimeMode, Seq, StreamItem,
    ThreadId, TurnItem,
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

fn chord(rt: &mut Runtime<State>, key: Key, shift: bool) {
    rt.key(KeyEvent {
        key,
        mods: Mods {
            cmd: true,
            shift,
            ..Mods::default()
        },
    });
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

/// The daemon's word that the request was answered.
fn resolve(rt: &mut Runtime<State>, body: ftll_protocol::TurnItemBody) {
    let update = Update::Stream {
        topic: Topic::Thread(THREAD.into()),
        item: StreamItem::Event(EventRecord {
            seq: Seq(20),
            at: 0,
            event: ftll_protocol::Event::ItemUpserted {
                item: TurnItem {
                    started_at: None,
                    ended_at: None,
                    parent: None,
                    id: "a1".into(),
                    thread: THREAD.into(),
                    run: Some("r1".into()),
                    ordinal: 2,
                    status: ItemStatus::Completed,
                    body,
                },
            },
        }),
    };
    rt.update(move |s, _| s.apply(update));
    rt.frame(2.0 / 60.0);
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
fn pending_approvals_wait_for_the_link_and_work_again_on_back() {
    let (mut rt, recorder) = runtime(scenes::approval_command);
    press(&mut rt, "always-per_push");
    assert!(rt.state.approvals.remember.is_some());
    rt.update(|s, _| {
        s.apply(Update::Disconnected {
            reason: "link lost".into(),
        })
    });
    rt.frame(1.0 / 60.0);
    let reason = "Approvals can't be answered while offline.";
    for (key, name) in [
        ("approve-per_push", "Allow once"),
        ("always-per_push", "Always allow git push * in this thread"),
        ("decline-per_push", "Deny"),
    ] {
        let control = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap();
        assert!(!control.focusable);
        assert_eq!(control.label, Some(format!("{name}. {reason}")));
        assert_eq!(control.help.as_deref(), Some(reason));
        assert!(rt.find(&format!("{key}-hint")).is_none());
        press(&mut rt, key);
    }
    rt.update(|s, _| {
        s.sidebar.clock = Some(s.sidebar.now() + crate::connection::OFFLINE_AFTER);
        s.apply(Update::Connecting);
    });
    rt.frame(1.0 / 60.0);
    bare(&mut rt, Key::Enter, false);
    bare(&mut rt, Key::Enter, true);
    bare(&mut rt, Key::Escape, false);
    assert_eq!(approvals_sent(&recorder), 0);
    rt.update(|s, _| {
        s.apply(Update::Connected {
            machine: crate::scenes::EXAMPLE_HOST.into(),
            log: "log_demo".into(),
        })
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(
        crate::connection::phase(&rt.state),
        crate::connection::Phase::Back
    );
    assert!(rt.find("always-per_push-hint").is_some());
    assert!(rt.state.approvals.remember.is_none());
    // Reconnection refreshes setup. It must not submit the old grant.
    assert_eq!(approvals_sent(&recorder), 0);
    press(&mut rt, "approve-per_push");
    assert_eq!(recorder.take(), [approval(ApprovalDecision::Once)]);
}

#[test]
fn an_answered_approval_shows_its_outcome_without_buttons() {
    let (mut rt, _) = runtime(scenes::approval_command);
    resolve(&mut rt, command_body(Some(ApprovalDecision::Once)));
    assert!(rt.find("approve-per_push").is_none());
    assert!(rt.find("outcome-per_push").is_some());
}

#[test]
fn return_shift_return_and_escape_answer_an_approval_from_an_empty_composer() {
    let (mut rt, recorder) = runtime(scenes::approval_command);
    bare(&mut rt, Key::Enter, false);
    assert_eq!(
        recorder.take(),
        [approval(ApprovalDecision::Once)],
        "↵ with nothing focused"
    );

    press(&mut rt, "composer-input");
    bare(&mut rt, Key::Escape, false);
    assert_eq!(
        recorder.take(),
        [approval(ApprovalDecision::Reject)],
        "esc in the empty composer"
    );
    bare(&mut rt, Key::Enter, true);
    assert_eq!(recorder.take(), [approval(ApprovalDecision::Always)], "⇧↵");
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

#[test]
fn mod_digits_jump_threads_and_never_answer_a_card() {
    let (mut rt, recorder) = runtime(scenes::approval_command);
    for c in ['1', '2', '3'] {
        chord(&mut rt, Key::Command(c), false);
    }
    assert_eq!(approvals_sent(&recorder), 0);
}

fn answered(answers: &[(&str, &[&str])]) -> Command {
    let answers: Answers = answers
        .iter()
        .map(|(key, values)| {
            (
                (*key).to_owned(),
                values.iter().map(|v| (*v).to_owned()).collect(),
            )
        })
        .collect();
    Command::QuestionRespond {
        thread: THREAD.into(),
        request: "frm_sync".into(),
        answers: Some(answers),
        files: Default::default(),
    }
}

#[test]
fn a_question_is_answered_by_picking_an_option_and_submitting() {
    let (mut rt, recorder) = runtime(scenes::question);
    assert!(rt.find("needs-attention").is_some());
    // Agent questions (U6): the agent is held, so the bar doesn't also say it's working.
    assert!(rt.find("thread-state").is_none());
    press(&mut rt, "option-frm_sync-0-1");
    press(&mut rt, "submit-frm_sync");
    assert_eq!(
        recorder.take(),
        [answered(&[("q0", &["FULL"]), ("q1", &["Busy timeout"])])]
    );
}

#[test]
fn an_inbox_recommendation_starts_unselected_and_only_the_last_choice_is_sent() {
    use ftll_protocol::queue::{self, Answer};

    let (mut rt, recorder) = runtime(crate::chief::scenes::decision);
    rt.set_viewport((1440., 1100.), 2.);
    rt.frame(1.0 / 60.0);
    let id = ftll_protocol::ApprovalId::from("notice:n:merge");
    assert!(!rt.state.can_submit(&id));
    press(&mut rt, "option-notice:n:merge-0-0");
    assert_eq!(
        rt.state.approvals.drafts[&id].picked("answer"),
        ["Keep drafts on this device"]
    );
    press(&mut rt, "option-notice:n:merge-0-1");
    assert_eq!(
        rt.state.approvals.drafts[&id].picked("answer"),
        ["Sync across devices"]
    );
    press(&mut rt, "submit-notice:n:merge");
    assert!(recorder.take().iter().any(|command| matches!(command,
        Command::Queue(queue::Command::Answer { entry, answer: Answer::Text { text } })
            if entry == "notice:n:merge" && text == "Sync across devices"
    )));
}

#[test]
fn a_question_is_answered_with_typed_text_and_the_keyboard() {
    let (mut rt, recorder) = runtime(scenes::question);
    bare(&mut rt, Key::Enter, false);
    assert!(
        recorder.take().is_empty(),
        "a required question has no answer yet"
    );

    press(&mut rt, "typed-frm_sync-0");
    type_text(&mut rt, "FULL, but only for the log");
    bare(&mut rt, Key::Enter, false);
    assert_eq!(
        recorder.take(),
        [answered(&[
            ("q0", &["FULL, but only for the log"]),
            ("q1", &["Busy timeout"])
        ])]
    );
}

#[test]
fn arrows_and_return_pick_an_option_and_submit() {
    let (mut rt, recorder) = runtime(scenes::question);
    assert!(rt.find("submit-frm_sync-hint").is_some(), "↵ submits");
    bare(&mut rt, Key::Down, false);
    assert!(
        rt.find("option-frm_sync-0-0").is_some() && rt.find("submit-frm_sync-hint").is_none(),
        "the first unanswered question's first option is highlighted"
    );
    bare(&mut rt, Key::Down, false);
    bare(&mut rt, Key::Up, false);
    bare(&mut rt, Key::Enter, false);
    assert!(recorder.take().is_empty(), "↵ picked, it didn't submit");
    bare(&mut rt, Key::Enter, false);
    assert_eq!(
        recorder.take(),
        [answered(&[
            ("q0", &["NORMAL (Recommended)"]),
            ("q1", &["Busy timeout"])
        ])]
    );
}

// Agent questions (U6)
/// Records reads instead of touching the disk.
#[derive(Default)]
struct Reads(Mutex<Vec<u64>>);

impl ftll_client::Device for Reads {
    fn read(&self, request: u64, _: std::path::PathBuf, _: ftll_client::Budget) {
        self.0.lock().unwrap().push(request);
    }

    fn save_prefs(&self, _: String) {}

    // Organize (N1)
    fn install_cli(&self) {}
}

/// A file dropped on a question that takes words is read on this machine, shows as a chip, holds
/// Submit until it's read, and goes with the answer; one dropped on an options-only question
/// isn't taken.
#[test]
fn a_file_dropped_on_a_question_goes_with_its_answer() {
    let (mut rt, recorder) = runtime(scenes::question);
    let reads = Arc::new(Reads::default());
    rt.state.device = Some(reads.clone());
    press(&mut rt, "option-frm_sync-0-1");
    let options_only = rt.find("question-frm_sync-1").unwrap();
    rt.drop_files(vec!["other.png".into()], Some(options_only));
    assert!(reads.0.lock().unwrap().is_empty(), "q1 takes options only");
    let at = rt.find("attach-answer-frm_sync-0").unwrap();
    rt.drop_files(vec!["trace.png".into()], Some(at));
    rt.frame(1.0 / 60.0);
    let read = reads.0.lock().unwrap().clone();
    assert_eq!(read.len(), 1);
    press(&mut rt, "submit-frm_sync");
    assert!(recorder.take().is_empty(), "held until the file is read");
    let request = read[0];
    rt.update(move |s: &mut State, _| {
        s.on_device(ftll_client::DeviceEvent::Read {
            request,
            path: "trace.png".into(),
            result: Ok(ftll_client::LocalFile::File {
                name: "trace.png".into(),
                mime: "image/png".into(),
                data: vec![1, 2, 3].into(),
            }),
        })
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.state.composer.attachments.is_empty(), "not the composer's");
    let chip = rt.state.approvals.drafts[&"frm_sync".into()].files["q0"][0].id;
    assert!(rt.find(&format!("answer-file-frm_sync-{chip}")).is_some());
    press(&mut rt, "submit-frm_sync");
    let Command::QuestionRespond { answers, files, .. } = &recorder.take()[0] else {
        panic!("an answer")
    };
    assert_eq!(answers.as_ref().unwrap()["q0"], ["FULL"]);
    assert_eq!(
        files["q0"],
        [ftll_protocol::Attachment::Inline {
            name: "trace.png".into(),
            mime: "image/png".into(),
            data: vec![1, 2, 3].into(),
        }]
    );
}

#[test]
fn a_rewritten_question_cannot_send_the_previous_answer_or_its_files() {
    let (mut rt, recorder) = runtime(scenes::question_files);
    let mut item = rt.state.pending().next().unwrap().clone();
    let ftll_protocol::TurnItemBody::UserInputRequest { questions, .. } = &mut item.body else {
        unreachable!();
    };
    questions[0].question = "Which database should we change?".into();
    rt.update(move |s, _| {
        s.apply(Update::Stream {
            topic: Topic::Thread(THREAD.into()),
            item: StreamItem::Event(EventRecord {
                seq: Seq(20),
                at: 0,
                event: ftll_protocol::Event::ItemUpserted { item },
            }),
        })
    });
    rt.frame(1. / 60.);
    let request = "frm_sync".into();
    assert!(!rt.state.can_submit(&request));
    assert!(rt.find("answer-file-frm_sync-901").is_none());
    press(&mut rt, "typed-frm_sync-0");
    type_text(&mut rt, "staging");
    bare(&mut rt, Key::Enter, false);
    assert_eq!(
        recorder.take(),
        [answered(&[("q0", &["staging"]), ("q1", &["Busy timeout"])])]
    );
}

#[test]
fn dismissing_a_question_sends_no_answers() {
    let (mut rt, recorder) = runtime(scenes::question);
    press(&mut rt, "dismiss-frm_sync");
    assert_eq!(
        recorder.take(),
        [Command::QuestionRespond {
            thread: THREAD.into(),
            request: "frm_sync".into(),
            answers: None,
            files: Default::default(),
        }]
    );
}

#[test]
fn the_mode_picker_opens_from_its_shortcut_and_sets_the_thread_mode() {
    let (mut rt, recorder) = runtime(scenes::approval_command);
    assert!(rt.find("runtime-mode-menu").is_none());
    chord(&mut rt, Key::Command('a'), true);
    assert!(rt.find("runtime-mode-menu").is_some(), "mod+shift+A opens it");
    press(&mut rt, "mode-full-access");
    assert_eq!(
        recorder.take(),
        [Command::ThreadRuntimeModeSet {
            thread: THREAD.into(),
            mode: RuntimeMode::FullAccess,
        }]
    );
    assert!(rt.find("runtime-mode-menu").is_none(), "picking closes it");

    press(&mut rt, "runtime-mode");
    type_text(&mut rt, "2");
    assert_eq!(
        recorder.take(),
        [Command::ThreadRuntimeModeSet {
            thread: THREAD.into(),
            mode: RuntimeMode::AutoAcceptEdits,
        }],
        "a number picks a mode in the open menu"
    );
}

#[test]
fn the_picker_makes_the_thread_mode_the_default_for_new_threads() {
    let (mut rt, recorder) = runtime(scenes::mode_picker);
    press(&mut rt, "use-as-default");
    assert_eq!(
        recorder.take(),
        [Command::DefaultRuntimeModeSet {
            mode: RuntimeMode::AutoAcceptEdits,
        }]
    );
}

// Review item 9.
#[test]
fn an_edit_shows_every_file_and_its_whole_diff_on_request() {
    let (mut rt, _) = runtime(scenes::approval_edit);
    rt.set_viewport((1180., 1650.), 2.);
    rt.frame(1. / 60.);
    assert!(
        rt.find("target-per_wal").is_some(),
        "the files it edits are listed"
    );
    assert!(rt.find("diff-per_wal-0-0-0").is_none());
    assert!(
        rt.find("diff-per_wal-1-0-15").is_none(),
        "a long diff starts folded"
    );
    press(&mut rt, "diff-more-per_wal");
    assert!(rt.find("patch-header-per_wal-1").is_some());
    let elements = rt.elements();
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("New file")));
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("+16")));
    assert!(!elements.iter().filter_map(|e| e.text.as_deref()).any(|line| {
        ["--- ", "+++ ", "@@ "]
            .iter()
            .any(|prefix| line.starts_with(prefix))
    }));
    assert!(
        rt.find("diff-per_wal-1-0-15").is_some(),
        "and unfolds to every line"
    );
    press(&mut rt, "diff-more-per_wal");
    assert!(rt.find("diff-per_wal-1-0-15").is_none());
}

#[test]
fn a_question_draft_survives_a_failed_answer_until_one_succeeds() {
    let (mut rt, recorder) = runtime(scenes::question);
    press(&mut rt, "typed-frm_sync-0");
    type_text(&mut rt, "FULL");
    press(&mut rt, "submit-frm_sync");
    assert_eq!(recorder.take().len(), 1);
    let request: ftll_protocol::ApprovalId = "frm_sync".into();
    rt.update(|s, _| {
        s.apply(Update::Failed {
            request: "r1".into(),
            command: None,
            error: ftll_protocol::RpcError::new(ftll_protocol::ErrorCode::Backend, "opencode timed out"),
        })
    });
    assert!(
        rt.state.can_submit(&request),
        "the typed answer is still there to send again"
    );
    press(&mut rt, "submit-frm_sync");
    rt.update(|s, _| {
        s.apply(Update::Replied {
            // The recorder numbers what it holds; the first was taken.
            request: "r1".into(),
            reply: ftll_protocol::Reply::Accepted,
        })
    });
    assert!(
        !rt.state.can_submit(&request),
        "the draft goes once the answer is taken"
    );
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

// Transcript rows are cached; the next card has to redraw to take the keys.
#[test]
fn the_keys_move_to_the_next_card_once_the_oldest_is_answered() {
    let (mut rt, recorder) = runtime(scenes::approval_command);
    upsert(&mut rt, 20, second_approval());
    assert!(rt.find("approve-per_child-hint").is_none());
    upsert(
        &mut rt,
        21,
        TurnItem {
            started_at: None,
            ended_at: None,
            parent: None,
            id: "a1".into(),
            thread: THREAD.into(),
            run: Some("r1".into()),
            ordinal: 2,
            status: ItemStatus::Completed,
            body: command_body(Some(ApprovalDecision::Once)),
        },
    );
    assert!(
        rt.find("approve-per_child-hint").is_some(),
        "the next card shows ↵ now"
    );
    bare(&mut rt, Key::Escape, false);
    assert!(matches!(
        recorder.take().as_slice(),
        [Command::ApprovalRespond { approval, decision: ApprovalDecision::Reject, .. }] if approval.0 == "per_child"
    ));
}

// Review 2, P2.
#[test]
fn stop_is_sent_when_only_a_subagents_request_is_left() {
    let (mut rt, recorder) = runtime(scenes::approval_command);
    let finished = Update::Stream {
        topic: Topic::Thread(THREAD.into()),
        item: StreamItem::Event(EventRecord {
            seq: Seq(21),
            at: 0,
            event: ftll_protocol::Event::RunFinished {
                thread: THREAD.into(),
                run: "r1".into(),
                outcome: ftll_protocol::RunOutcome::Completed,
            },
        }),
    };
    rt.update(move |s, _| s.apply(finished));
    upsert(&mut rt, 22, second_approval());
    let waiting = Update::Stream {
        topic: Topic::Thread(THREAD.into()),
        item: StreamItem::Event(EventRecord {
            seq: Seq(23),
            at: 0,
            event: ftll_protocol::Event::ThreadStatusChanged {
                activity: None,
                thread: THREAD.into(),
                status: ftll_protocol::ThreadStatus::NeedsApproval,
            },
        }),
    };
    rt.update(move |s, _| s.apply(waiting));
    rt.frame(3.0 / 60.0);
    press(&mut rt, "stop");
    assert_eq!(
        recorder.take(),
        [Command::RunInterrupt {
            thread: THREAD.into(),
            run: "r1".into()
        }]
    );
}

// Review 3 follow-up: the thread's grants, each with a way to take it back.
#[test]
fn the_picker_lists_the_thread_grants_and_removes_one() {
    let (mut rt, recorder) = runtime(scenes::mode_picker);
    assert!(rt.find("grant-0").is_none());
    press(&mut rt, "manage-grants");
    assert!(rt.find("grant-0").is_some() && rt.find("grant-1").is_some());
    press(&mut rt, "grant-0-revoke");
    let git_push = ftll_protocol::PermissionGrant {
        action: "shell".into(),
        pattern: "git push *".into(),
    };
    assert_eq!(
        recorder.take(),
        [Command::ThreadGrantRevoke {
            thread: THREAD.into(),
            grant: git_push.clone(),
        }]
    );
    assert!(rt.find("runtime-mode-menu").is_some(), "the menu stays open");

    let update = Update::Stream {
        topic: Topic::Thread(THREAD.into()),
        item: StreamItem::Event(EventRecord {
            seq: Seq(20),
            at: 0,
            event: ftll_protocol::Event::ThreadPermissionRevoked {
                thread: THREAD.into(),
                grant: git_push,
            },
        }),
    };
    rt.update(move |s, _| s.apply(update));
    rt.frame(2.0 / 60.0);
    assert!(
        rt.find("grant-0").is_some() && rt.find("grant-1").is_none(),
        "one left"
    );

    press(&mut rt, "grant-0-revoke");
    let update = Update::Stream {
        topic: Topic::Thread(THREAD.into()),
        item: StreamItem::Event(EventRecord {
            seq: Seq(21),
            at: 0,
            event: ftll_protocol::Event::ThreadPermissionRevoked {
                thread: THREAD.into(),
                grant: ftll_protocol::PermissionGrant {
                    action: "shell".into(),
                    pattern: "cargo test *".into(),
                },
            },
        }),
    };
    rt.update(move |s, _| s.apply(update));
    rt.frame(3.0 / 60.0);
    assert!(rt.find("grants").is_none(), "no list once nothing is granted");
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

// Review 5: the folder's choice can be changed for new threads, from the permissions menu.
#[test]
fn the_picker_changes_the_folders_config_choice_for_new_threads() {
    let (mut rt, recorder) = runtime(scenes::mode_picker);
    let project = rt
        .state
        .store
        .shell
        .thread(&THREAD.into())
        .unwrap()
        .project
        .clone();
    assert!(rt.find("folder-config").is_some());
    press(&mut rt, "folder-config-change");
    assert_eq!(
        recorder.take(),
        [Command::ProjectTrustSet {
            project,
            trust: ftll_protocol::ProjectTrust::WithoutProjectConfig,
        }]
    );
}

// A card that comes in from data, the commander's mirror included, animates its entrance: the
// commit that shows it is marked animated (`lib.rs` reads this flag in its update).
#[test]
fn a_request_arriving_waiting_marks_its_commit_animated() {
    let (mut rt, _) = runtime(scenes::approval_command);
    rt.state.approvals.take_arrival();
    upsert(&mut rt, 20, second_approval());
    assert!(rt.state.approvals.take_arrival(), "a waiting request arrived");
    assert!(!rt.state.approvals.take_arrival(), "once");
    let mut answered = second_approval();
    answered.status = ItemStatus::Completed;
    upsert(&mut rt, 21, answered);
    assert!(
        !rt.state.approvals.take_arrival(),
        "an answered one doesn't rise in"
    );
}

/// The approval thread's snapshot again, as the daemon sends it when a thread is watched anew.
fn reload(rt: &mut Runtime<State>) {
    rt.update(|s, _| scenes::approval_command(s));
    rt.frame(1.0 / 60.0);
}

fn focused(rt: &Runtime<State>) -> Option<String> {
    rt.elements()
        .iter()
        .find(|e| e.focused)
        .and_then(|e| e.key.clone())
}

/// Dogfood follow-ups (F3): however a thread opens (a sidebar row, ⌘K, a search hit, an Inbox
/// line, a notification), its composer has the keys, so the card's ↵ answers at once, without a
/// click in the composer first. T3 does the same.
#[test]
fn opening_a_thread_any_way_gives_its_composer_the_keys_so_the_card_answers_at_once() {
    let (mut rt, recorder) = runtime(scenes::approval_command);
    // The palette ranks its rows in the app's poll.
    rt.poll = Some(crate::app::poll);
    let away = |rt: &mut Runtime<State>| {
        rt.update(|s, _| s.open_thread("t-proto".into()));
        rt.frame(1.0 / 60.0);
        recorder.take();
    };
    let answers = |rt: &mut Runtime<State>, how: &str| {
        reload(rt);
        assert_eq!(focused(rt).as_deref(), Some("composer-input"), "{how}");
        bare(rt, Key::Enter, false);
        let answered: Vec<Command> = recorder
            .take()
            .into_iter()
            .filter(|c| matches!(c, Command::ApprovalRespond { .. }))
            .collect();
        assert_eq!(answered, [approval(ApprovalDecision::Once)], "↵ after {how}");
    };

    // A row in the sidebar: the press focuses the row, the opened thread's composer wins.
    away(&mut rt);
    press(&mut rt, &format!("thread-{THREAD}"));
    answers(&mut rt, "a sidebar row");

    // ⌘K, the title, ↵: the palette closes and hands focus back, the composer wins.
    away(&mut rt);
    chord(&mut rt, Key::Command('k'), false);
    type_text(&mut rt, "Event log in SQLite");
    bare(&mut rt, Key::Enter, false);
    assert_eq!(rt.state.selected.as_ref().map(|t| t.0.as_str()), Some(THREAD));
    answers(&mut rt, "⌘K");

    // A search hit, an Inbox line and a notification open it the same way.
    away(&mut rt);
    rt.update(|s, _| {
        s.open_hit(&ftll_protocol::SearchHit {
            thread: THREAD.into(),
            project: "p-ftll".into(),
            title: "Event log in SQLite".into(),
            snippet: None,
            item: None,
            field: Default::default(),
            title_marks: Vec::new(),
            marks: Vec::new(),
            machine: None,
        })
    });
    answers(&mut rt, "a search hit");
    away(&mut rt);
    rt.update(|s, _| {
        s.close_entry();
        s.open_thread(THREAD.into());
    });
    answers(&mut rt, "an Inbox line");
    away(&mut rt);
    rt.update(|s, _| s.open_notified(&crate::notify::note_id(&THREAD.into())));
    answers(&mut rt, "a notification");
}
