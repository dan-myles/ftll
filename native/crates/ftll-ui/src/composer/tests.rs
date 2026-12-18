//! The composer driven like a user would: keys into the field, presses on the toolbar.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Update};
use ftll_protocol::composer::Delivery;
use ftll_protocol::{Attachment, Command, DeliveryState, FileMatch, Reply, RequestId, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::prefs::SendKey;
use super::{Pending, Picker, Popover, scenes};
use crate::app::State;
use crate::view;

#[derive(Default)]
struct Recorder {
    sent: Mutex<Vec<(RequestId, Command)>>,
    watched: Mutex<Vec<ThreadId>>,
}

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.sent.lock().unwrap();
        let id = RequestId(format!("r{}", sent.len() + 1));
        sent.push((id.clone(), command));
        id
    }

    fn watch(&self, thread: ThreadId) {
        self.watched.lock().unwrap().push(thread);
    }

    fn unwatch(&self, _: ThreadId) {}
}

impl Recorder {
    fn commands(&self) -> Vec<Command> {
        self.sent.lock().unwrap().iter().map(|(_, c)| c.clone()).collect()
    }

    fn last(&self) -> (RequestId, Command) {
        self.sent
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("something was sent")
    }
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), env);
    // App-wide keys: the composer's actions are in the registry.
    rt.on_key = Some(crate::app::on_key);
    rt.frame(0.0);
    rt.click("composer-input");
    rt.frame(1.0 / 60.0);
    (rt, recorder)
}

fn press(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 60.0);
}

fn typed(rt: &mut Runtime<State>, text: &str) {
    for c in text.chars() {
        press(rt, Key::Text(c.to_string()), Mods::default());
    }
}

fn cmd() -> Mods {
    Mods {
        cmd: true,
        ..Mods::default()
    }
}

fn sends(recorder: &Recorder) -> Vec<(String, Delivery)> {
    recorder
        .commands()
        .into_iter()
        .filter_map(|c| match c {
            Command::MessageSend { text, delivery, .. } => Some((text, delivery)),
            _ => None,
        })
        .collect()
}

#[test]
fn return_sends_what_was_typed() {
    let (mut rt, recorder) = runtime(scenes::idle);
    typed(&mut rt, "hello");
    assert_eq!(rt.state.composer.draft.text, "hello");
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(sends(&recorder), [("hello".to_owned(), Delivery::Queue)]);
    assert!(rt.state.composer.draft.text.is_empty());
}

#[test]
fn return_queues_the_follow_up_during_a_commander_reconnect() {
    let (mut rt, recorder) = runtime(crate::scenes::states::disconnected);
    typed(&mut rt, "later");
    assert!(rt.find("offline-send-hint").is_some());
    assert!(super::input::send_help(&rt.state).contains("Iris"));
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(sends(&recorder), [("later".to_owned(), Delivery::Queue)]);
    assert!(rt.state.composer.draft.text.is_empty());
}

#[test]
fn with_mod_return_to_send_return_breaks_the_line() {
    let (mut rt, recorder) = runtime(scenes::idle);
    rt.update(|s: &mut State, _| s.composer.prefs.send_key = SendKey::ModEnter);
    rt.frame(1.0 / 60.0);
    typed(&mut rt, "one");
    press(&mut rt, Key::Enter, Mods::default());
    typed(&mut rt, "two");
    assert_eq!(rt.state.composer.draft.text, "one\ntwo");
    assert!(sends(&recorder).is_empty());
    press(&mut rt, Key::Enter, cmd());
    assert_eq!(sends(&recorder), [("one\ntwo".to_owned(), Delivery::Queue)]);
}

#[test]
fn while_running_return_queues_and_mod_return_steers() {
    let (mut rt, recorder) = runtime(scenes::queue);
    rt.update(|s: &mut State, _| s.composer.set_draft(""));
    rt.frame(1.0 / 60.0);
    typed(&mut rt, "later");
    press(&mut rt, Key::Enter, Mods::default());
    typed(&mut rt, "now");
    press(&mut rt, Key::Enter, cmd());
    assert_eq!(
        sends(&recorder),
        [
            ("later".to_owned(), Delivery::Queue),
            ("now".to_owned(), Delivery::Steer)
        ]
    );
}

#[test]
fn arrow_up_recalls_sent_prompts_and_down_comes_back() {
    let (mut rt, _) = runtime(scenes::idle);
    press(&mut rt, Key::Up, Mods::default());
    assert_eq!(
        rt.state.composer.draft.text,
        "Where does the daemon write events?"
    );
    press(&mut rt, Key::Down, Mods::default());
    assert!(rt.state.composer.draft.text.is_empty());
    press(&mut rt, Key::Up, Mods::default());
    typed(&mut rt, " Briefly.");
    assert_eq!(
        rt.state.composer.recall, None,
        "editing a recalled prompt makes it a draft"
    );
}

#[test]
fn mixed_mentions_show_the_file_below_the_local_results() {
    let (mut rt, _) = runtime(scenes::mixed_mentions);
    rt.settle_all();
    rt.frame(0.);
    let file = "mention-file-crates/ftll-opencode/src/openapi.rs";
    let [_, y, _, h] = rt.presented(file).unwrap().0;
    let [_, top, _, height] = rt.presented("composer-popover").unwrap().0;
    assert!(y >= top && y + h <= top + height);
    rt.click(file);
    rt.frame(0.);
    assert!(
        rt.state
            .composer
            .draft
            .text
            .ends_with("@crates/ftll-opencode/src/openapi.rs ")
    );
}

#[test]
fn at_opens_file_search_and_return_mentions_the_pick() {
    let (mut rt, recorder) = runtime(scenes::idle);
    // Use a path prefix that doesn't match a local thread, project or model.
    typed(&mut rt, "see @/");
    let (failed, _) = recorder.last();
    rt.update(move |s, tx| {
        crate::motion::apply(
            s,
            Update::Failed {
                request: failed,
                command: None,
                error: ftll_protocol::RpcError::new(ftll_protocol::ErrorCode::BadRequest, "Search failed"),
            },
            tx,
        )
    });
    rt.frame(1. / 60.);
    assert_eq!(rt.state.composer.popover, Popover::Closed);
    assert_eq!(rt.state.composer.draft.text, "see @/");
    typed(&mut rt, "s");
    let (earlier, _) = recorder.last();
    typed(&mut rt, "r");
    let (empty, _) = recorder.last();
    let no_matches = |request| Update::Replied {
        request,
        reply: Reply::Files { files: vec![] },
    };
    assert!(!crate::motion::ui_beat(&rt.state, &no_matches(earlier.clone())));
    rt.update(move |s, tx| crate::motion::apply(s, no_matches(earlier), tx));
    rt.frame(1.0 / 60.);
    assert!(rt.find("mention-searching").is_some());
    rt.update(move |s, tx| crate::motion::apply(s, no_matches(empty), tx));
    rt.frame(1.0 / 60.);
    assert!(rt.find("mention-empty").is_some());
    typed(&mut rt, "c");
    let (request, command) = recorder.last();
    assert_eq!(
        command,
        Command::FileSearch {
            project: "p-ftll".into(),
            query: "/src".into(),
            limit: super::popovers::FILE_RESULTS,
        }
    );
    let file = |path: &str| FileMatch {
        path: path.into(),
        directory: false,
        positions: Vec::new(),
    };
    let files = vec![
        file("apps/daemon/src/store/projections.rs"),
        file("apps/daemon/src/projects.rs"),
    ];
    let reply = Update::Replied {
        request,
        reply: Reply::Files { files },
    };
    assert!(crate::motion::ui_beat(&rt.state, &reply));
    rt.update(move |s, tx| crate::motion::apply(s, reply, tx));
    rt.frame(1.0 / 60.0);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("apps/daemon/src/projects.rs"))
    );
    let opacity = rt
        .presented("mention-file-apps/daemon/src/projects.rs")
        .unwrap()
        .1;
    assert!(opacity > 0. && opacity < 1., "the results fade in");
    press(&mut rt, Key::Down, Mods::default());
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.composer.draft.text, "see @apps/daemon/src/projects.rs ");
    assert_eq!(rt.state.composer.popover, Popover::Closed);
    typed(&mut rt, "please");
    press(&mut rt, Key::Enter, Mods::default());
    match recorder.last().1 {
        Command::MessageSend { attachments, .. } => assert_eq!(
            attachments,
            [ftll_protocol::Attachment::Path {
                path: "apps/daemon/src/projects.rs".into()
            }]
        ),
        other => panic!("expected a message, got {other:?}"),
    }
}

#[test]
fn slash_lists_commands_and_return_runs_one() {
    let (mut rt, recorder) = runtime(scenes::idle);
    typed(&mut rt, "/");
    let ([_, top, _, height], opacity) = rt.presented("composer-popover").unwrap();
    let ([_, field, _, _], _) = rt.presented("composer").unwrap();
    let gap = field - top - height;
    assert_eq!(opacity, 1.0);
    assert!(gap > 0. && gap < crate::theme::space::X2, "opening gap {gap}");
    typed(&mut rt, "cl");
    assert!(rt.find("slash-clear").is_some());
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(
        recorder.last().1,
        Command::ThreadClear {
            thread: "t-sqlite".into()
        }
    );
    assert!(rt.state.composer.draft.text.is_empty());
}

#[test]
fn an_empty_catalog_is_distinct_from_a_filter_and_a_pending_request() {
    let (mut rt, _) = runtime(crate::scenes::states::model_none);
    rt.update(|s, _| s.open_model_picker());
    rt.frame(1. / 60.);
    assert!(rt.find("model-providers-empty").is_some());
    rt.click("model-search");
    typed(&mut rt, "xyz");
    assert!(rt.find("model-search-empty").is_some());
    rt.update(|s: &mut State, _| s.composer.models.clear());
    rt.frame(1. / 60.);
    assert!(rt.find("model-search-empty").is_none() && rt.find("model-providers-empty").is_none());
}

#[test]
fn mod_shift_m_opens_the_model_picker_and_return_picks() {
    let (mut rt, recorder) = runtime(scenes::idle);
    let shift_cmd = Mods {
        cmd: true,
        shift: true,
        ..Mods::default()
    };
    press(&mut rt, Key::Command('m'), shift_cmd);
    assert!(matches!(rt.state.composer.picker, Some(Picker::Model { .. })));
    assert!(rt.find("model-opencode/big-pickle").is_some());
    typed(&mut rt, "zzz");
    assert!(rt.find("model-search-empty").is_some());
    rt.click("model-search-clear");
    rt.frame(1.0 / 60.0);
    assert!(rt.find("model-opencode/big-pickle").is_some());
    typed(&mut rt, "muse");
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.composer.picker, None);
    assert_eq!(
        recorder.last().1,
        Command::ThreadConfigure {
            thread: "t-sqlite".into(),
            model: Some("opencode/muse-ember-1.1-free".into()),
            variant: Some("high".into()),
        },
        "the effort carries over when the new model has it"
    );
    assert_eq!(
        rt.state.composer.prefs.default_model.as_deref(),
        Some("opencode/muse-ember-1.1-free"),
        "new threads start on it"
    );
}

#[test]
fn model_picker_reveals_wrapped_selection_and_accepts_the_filtered_row() {
    let (mut rt, recorder) = runtime(scenes::idle);
    rt.update(|s, _| {
        s.store.threads.get_mut(&"t-sqlite".into()).unwrap().thread.model = Some("opencode/test-127".into());
        let catalog = s.composer.models.get_mut(&"p-ftll".into()).unwrap();
        let sample = catalog.models[0].clone();
        catalog.models = (0..128)
            .map(|i| ftll_protocol::ModelInfo {
                id: format!("opencode/test-{i}"),
                name: format!("Test {i}"),
                ..sample.clone()
            })
            .collect();
    });
    press(
        &mut rt,
        Key::Command('m'),
        Mods {
            cmd: true,
            shift: true,
            ..Mods::default()
        },
    );
    let visible = |rt: &mut Runtime<State>, id: usize| {
        for _ in 0..60 {
            rt.frame(1.0 / 60.0);
        }
        let ([_, top, _, height], _) = rt.presented("picker").unwrap();
        let (_, y) = rt.find(&format!("model-opencode/test-{id}")).unwrap();
        assert!(
            (top..top + height).contains(&y),
            "row {id} at {y}, picker {top} + {height}"
        );
    };
    visible(&mut rt, 127);
    press(&mut rt, Key::Down, Mods::default());
    visible(&mut rt, 0);
    press(&mut rt, Key::Up, Mods::default());
    visible(&mut rt, 127);
    typed(&mut rt, "test-123");
    visible(&mut rt, 123);
    rt.click("model-opencode/test-123");
    rt.frame(1.0 / 60.0);
    assert!(
        matches!(recorder.last().1, Command::ThreadConfigure { model: Some(id), .. } if id == "opencode/test-123")
    );
}

#[test]
fn the_model_picker_offers_models_added_in_settings_and_hides_providers_turned_off() {
    use ftll_protocol::settings::{Level, Values};
    let (mut rt, _) = runtime(scenes::idle);
    let mut values = Values::default();
    values.put(
        "models.custom",
        Level::Global,
        Some(serde_json::json!([
            {"provider": "opencode", "id": "big-pickle-long", "name": "Big Pickle, long context"},
            {"provider": "local", "id": "qwen"},
        ])),
    );
    let first = values.clone();
    rt.update(move |s: &mut State, _| {
        s.settings.commander = Some(first.clone());
        s.open_model_picker();
    });
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("model-opencode/big-pickle-long").is_some(),
        "with OpenCode's models"
    );
    assert!(
        rt.find("model-local/qwen").is_some(),
        "a provider the machine doesn't list"
    );
    values.put(
        "providers.disabled",
        Level::Global,
        Some(serde_json::json!(["opencode"])),
    );
    rt.update(move |s: &mut State, _| s.settings.commander = Some(values.clone()));
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("model-opencode/big-pickle").is_none(),
        "a provider turned off"
    );
    assert!(rt.find("model-local/qwen").is_some());
}

#[test]
fn mod_shift_e_picks_an_effort() {
    let (mut rt, recorder) = runtime(scenes::idle);
    let shift_cmd = Mods {
        cmd: true,
        shift: true,
        ..Mods::default()
    };
    press(&mut rt, Key::Command('e'), shift_cmd);
    assert!(rt.find("effort-max").is_some());
    rt.click("effort-max");
    rt.frame(1.0 / 60.0);
    assert!(matches!(
        recorder.last().1,
        Command::ThreadConfigure { variant: Some(v), .. } if v == "max"
    ));
}

#[test]
fn mod_s_stashes_the_draft_and_brings_it_back() {
    let (mut rt, _) = runtime(scenes::idle);
    typed(&mut rt, "half a thought");
    press(&mut rt, Key::Command('s'), cmd());
    assert!(rt.state.composer.draft.text.is_empty());
    assert_eq!(rt.state.composer.prefs.stash, ["half a thought"]);
    press(&mut rt, Key::Command('s'), cmd());
    assert_eq!(rt.state.composer.draft.text, "half a thought");
}

#[test]
fn the_queue_list_sends_now_edits_and_moves() {
    let (mut rt, recorder) = runtime(scenes::queue);
    let elements = rt.elements();
    for (key, label) in [("queued-state-q1", "Next"), ("queued-state-q2", "Waiting")] {
        assert!(
            elements
                .iter()
                .any(|e| e.key.as_deref() == Some(key) && e.text.as_deref() == Some(label))
        );
    }
    rt.click("queued-send-q2");
    rt.frame(1.0 / 60.0);
    rt.click("queued-up-q2");
    rt.frame(1.0 / 60.0);
    rt.click("queued-edit-q1");
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.composer.draft.text,
        "Then add a test for a failed batch."
    );
    rt.click("send");
    rt.frame(1.0 / 60.0);
    let thread: ThreadId = "t-sqlite".into();
    let tail: Vec<Command> = recorder
        .commands()
        .into_iter()
        .filter(|c| !matches!(c, Command::ModelList { .. } | Command::SlashCommandList { .. }))
        .collect();
    assert_eq!(
        tail,
        [
            Command::QueueSendNow {
                thread: thread.clone(),
                id: "q2".into()
            },
            Command::QueueMove {
                thread: thread.clone(),
                id: "q2".into(),
                to: 0
            },
            Command::QueueUpdate {
                thread,
                id: "q1".into(),
                text: "Then add a test for a failed batch.".into()
            },
        ]
    );
}

#[test]
fn a_long_paste_becomes_a_removable_file() {
    let (mut rt, _) = runtime(scenes::idle);
    rt.paste_content(rune::ClipboardContent::new(
        "x".repeat(super::attachments::LONG_PASTE_BYTES),
    ));
    rt.frame(1.0 / 60.0);
    assert!(rt.state.composer.draft.text.is_empty());
    assert_eq!(rt.state.composer.attachments.len(), 1);
    assert_eq!(
        rt.state.composer.attachments[0].kind,
        ftll_protocol::AttachmentKind::File
    );
    rt.click("remove-attachment-1");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.composer.attachments.is_empty());
}

#[test]
fn pasted_and_dropped_images_keep_their_previews_until_removed_or_sent() {
    let (mut rt, recorder) = runtime(scenes::idle);
    let reads = Arc::new(Reads::default());
    rt.state.device = Some(reads.clone());
    rt.state.images = Some(Arc::new(rune::ImageCache::new(Arc::new(|| {}))));
    let pasted = rune::ClipboardImage::from_png(crate::thread::scenes::header_png(true)).unwrap();
    rt.paste_content(rune::ClipboardContent::new("").with_image(pasted));
    rt.frame(0.);
    let [x, y, w, h] = rt.presented("composer-input").unwrap().0;
    rt.drop_files(vec!["header.png".into()], Some((x + w / 2., y + h / 2.)));
    rt.frame(0.);
    let request = reads.0.lock().unwrap()[0];
    let png = crate::thread::scenes::header_png(false);
    let data = bytes::Bytes::copy_from_slice(&png);
    rt.update(move |s, _| {
        s.on_device(ftll_client::DeviceEvent::Read {
            request,
            path: "header.png".into(),
            result: Ok(ftll_client::LocalFile::File {
                name: "header.png".into(),
                mime: "image/png".into(),
                data,
            }),
        })
    });
    let files = &rt.state.composer.attachments;
    assert_eq!(files.len(), 2);
    let [first, second] = [0, 1].map(|i| {
        let image = files[i].preview.as_ref().unwrap();
        assert_eq!(image.wait().unwrap(), [128, 128]);
        assert_eq!(image.frame_count(), 1);
        image.id()
    });
    assert_ne!(first, second);
    // The desktop image waker requests the same refresh after decoding.
    rt.update(|_, _| {});
    rt.frame(0.);
    rt.settle_all();
    rt.frame(0.);
    assert_eq!(rt.presented("attachment-preview-1").unwrap().0[2..], [112., 112.]);
    assert!(rt.find("attachment-preview-3").is_some());
    rt.click("remove-attachment-1");
    rt.frame(0.);
    assert!(rt.find("attachment-preview-1").is_none());
    assert_eq!(
        rt.state.composer.attachments[0].preview.as_ref().unwrap().id(),
        second
    );
    rt.update(|s, _| s.composer.set_draft("Check this header"));
    rt.state.send_message();
    let (request, command) = recorder.last();
    let Command::MessageSend { attachments, .. } = command else {
        panic!("a message")
    };
    assert!(matches!(attachments.as_slice(), [Attachment::Inline { data, .. }] if data.as_ref() == png));
    assert!(rt.state.composer.attachments.is_empty());
    rt.update(move |s, _| s.composer_reply(&request, None));
    assert_eq!(
        rt.state.composer.attachments[0].preview.as_ref().unwrap().id(),
        second
    );
}

#[test]
fn a_message_over_the_limit_is_held_back() {
    let (mut rt, recorder) = runtime(scenes::idle);
    let long = "x".repeat(ftll_protocol::composer::MAX_PROMPT_CHARS + 1);
    rt.update(move |s: &mut State, _| s.composer.set_draft(long));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("composer-length").is_some());
    rt.state.send_message();
    assert!(sends(&recorder).is_empty());
    assert!(rt.state.notice.is_some());
}

#[test]
fn edit_from_here_rewinds_and_returns_the_text() {
    let (mut rt, recorder) = runtime(scenes::idle);
    rt.click("edit-from-u1");
    rt.frame(1.0 / 60.0);
    assert_eq!(
        recorder.last().1,
        Command::ThreadRewind {
            thread: "t-sqlite".into(),
            item: "u1".into()
        }
    );
    assert_eq!(
        rt.state.composer.draft.text,
        "Where does the daemon write events?"
    );
}

// Usage limits (U6)
/// Opening a thread asks for its project's allowance; used up, the toolbar says when it resets,
/// and a thread stopped on it resumes then (once, with the run count it stopped at).
#[test]
fn a_thread_stopped_on_a_used_up_limit_resumes_when_it_resets() {
    let (mut rt, recorder) = runtime(scenes::idle);
    rt.update(|s: &mut State, _| s.select("t-proto".into()));
    rt.frame(2.0 / 60.0);
    assert!(
        recorder.sent.lock().unwrap().iter().any(|(_, c)| *c
            == Command::UsageLimits {
                project: "p-ftll".into()
            }),
        "asked on opening"
    );
    // Resume at reset (U6): the machine holds the time; the app sets it and shows it.
    let (mut rt, recorder) = runtime(scenes::limits);
    assert!(rt.find("usage-limit").is_some());
    rt.click("resume-at-reset");
    rt.frame(2.0 / 60.0);
    let Command::ThreadResumeAt { thread, resume } = recorder.last().1 else {
        panic!("thread.resume_at")
    };
    let resume = resume.expect("set");
    assert_eq!((thread.as_str(), resume.after), ("t-sqlite", 1));
    assert!(resume.at > rt.state.sidebar.now(), "at the reset");
    // Once the machine says so, the bar and the row say when, not Failed.
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Stream {
            topic: ftll_client::Topic::Shell,
            item: ftll_protocol::StreamItem::Event(ftll_protocol::EventRecord {
                seq: ftll_protocol::Seq(10_000),
                at: 0,
                event: ftll_protocol::Event::ThreadResumeSet {
                    thread,
                    resume: Some(resume),
                },
            }),
        })
    });
    rt.frame(3.0 / 60.0);
    let words = |rt: &Runtime<State>, key: &str| {
        rt.elements()
            .into_iter()
            .filter(|e| e.key.as_deref() == Some(key))
            .flat_map(|e| e.label.or(e.text))
            .collect::<Vec<_>>()
    };
    assert!(rt.find("thread-state").is_some());
    let row = words(&rt, "thread-t-sqlite");
    assert!(row.iter().any(|l| l.contains("resumes at")), "{row:?}");

    // With a gateway error the card takes over. The meter is status only.
    let (mut rt, recorder) = runtime(crate::scenes::states::limited);
    assert_eq!(words(&rt, "resume-at-reset").len(), 1);
    assert!(words(&rt, "thread-t-stream").iter().any(|l| l.contains("paused")));
    rt.click("resume-at-reset");
    rt.frame(2.0 / 60.0);
    let Command::ThreadResumeAt {
        thread,
        resume: Some(at),
    } = recorder.last().1
    else {
        panic!("the card schedules this turn")
    };
    assert_eq!(Some(at.at), rt.state.reset_at());
    assert_eq!((thread.as_str(), at.after), ("t-stream", 1));
    let (mut rt, recorder) = runtime(crate::scenes::states::resuming);
    rt.click("resume-at-reset");
    rt.frame(2.0 / 60.0);
    assert_eq!(
        recorder.last().1,
        Command::ThreadResumeAt { thread, resume: None }
    );
}

// Rewind with files (U6)
/// "Edit with files" asks what restoring the message's turn would change; once the user confirms
/// and the files are back, the conversation rewinds and the text returns to the field.
#[test]
fn edit_with_files_restores_the_files_then_rewinds() {
    use ftll_protocol::repo;
    let (mut rt, recorder) = runtime(scenes::idle);
    rt.click("edit-with-files-u1");
    rt.frame(1.0 / 60.0);
    let (asked, command) = recorder.last();
    assert_eq!(
        command,
        Command::Repo(repo::Command::GitRestorePlan {
            thread: "t-sqlite".into(),
            run: "r1".into()
        })
    );
    let reply = |request: RequestId, reply: repo::Reply| {
        move |s: &mut State, _: &mut rune::Tx| {
            s.apply(Update::Replied {
                request,
                reply: Reply::Repo(reply),
            })
        }
    };
    let plan = repo::RestorePlan {
        run: "r1".into(),
        now: "4b825dc".into(),
        files: ["src/lib.rs", "src/db.rs"]
            .into_iter()
            .map(|path| repo::RestoreFile {
                path: path.into(),
                change: ftll_protocol::git::FileChange::Modified,
                yours: false,
            })
            .collect(),
        more: 0,
        yours: 0,
        later_turns: 0,
    };
    rt.update(reply(asked, repo::Reply::RestorePlan { plan }));
    rt.frame(2.0 / 60.0);
    assert_eq!(
        rt.state.composer.draft.text, "",
        "nothing rewinds before the files are back"
    );
    rt.click("restore-yes");
    rt.frame(1. / 60.);
    let (restoring, command) = recorder.last();
    let Command::Repo(repo::Command::GitRestore {
        paths: Some(paths), ..
    }) = command
    else {
        panic!("expected a restore with the selected files");
    };
    assert_eq!(paths, ["src/lib.rs", "src/db.rs"]);
    let restored = repo::Restored {
        files: 2,
        kept: "refs/ftll/restores/t-sqlite/1".into(),
    };
    rt.update(reply(restoring, repo::Reply::Restored { restored }));
    rt.frame(3.0 / 60.0);
    assert_eq!(
        recorder.last().1,
        Command::ThreadRewind {
            thread: "t-sqlite".into(),
            item: "u1".into()
        }
    );
    assert_eq!(
        rt.state.composer.draft.text,
        "Where does the daemon write events?"
    );
}

/// Records reads instead of touching the disk.
#[derive(Default)]
struct Reads(Mutex<Vec<u64>>, Mutex<Vec<ftll_client::Budget>>);

impl ftll_client::Device for Reads {
    fn read(&self, request: u64, _: std::path::PathBuf, budget: ftll_client::Budget) {
        self.0.lock().unwrap().push(request);
        self.1.lock().unwrap().push(budget);
    }

    fn save_prefs(&self, _: String) {}

    // Organize (N1)
    fn install_cli(&self) {}
}

fn with_device(scene: fn(&mut State)) -> (State, Arc<Reads>, Arc<Recorder>) {
    let mut state = State::default();
    scene(&mut state);
    let reads = Arc::new(Reads::default());
    let recorder = Arc::new(Recorder::default());
    state.device = Some(reads.clone());
    state.outbox = Some(recorder.clone());
    (state, reads, recorder)
}

fn read_done(request: u64, data: &[u8]) -> ftll_client::DeviceEvent {
    ftll_client::DeviceEvent::Read {
        request,
        path: "notes.txt".into(),
        result: Ok(ftll_client::LocalFile::File {
            name: "notes.txt".into(),
            mime: "text/plain".into(),
            data: data.to_vec().into(),
        }),
    }
}

/// Regression: a read finishing after a thread switch attached to the new thread.
#[test]
fn a_file_read_for_one_thread_never_lands_in_another() {
    let (mut s, reads, _) = with_device(scenes::idle);
    s.attach_paths(&["notes.txt".into()]);
    let request = reads.0.lock().unwrap()[0];
    s.select("t-proto".into());
    s.on_device(read_done(request, b"meant for t-sqlite"));
    assert!(s.composer.attachments.is_empty());
}

#[test]
fn a_message_waits_for_its_files_to_be_read() {
    let (mut s, reads, recorder) = with_device(scenes::idle);
    s.composer.set_draft("see the notes");
    s.attach_paths(&["notes.txt".into()]);
    s.send_message();
    assert!(sends(&recorder).is_empty(), "held while the file is read");
    assert!(s.notice.as_deref().is_some_and(|n| n.contains("Wait")));
    let request = reads.0.lock().unwrap()[0];
    s.on_device(read_done(request, b"notes"));
    s.send_message();
    assert_eq!(sends(&recorder).len(), 1);
    match &recorder.last().1 {
        Command::MessageSend { attachments, .. } => assert_eq!(attachments.len(), 1, "it went with its file"),
        other => panic!("expected a message, got {other:?}"),
    }
}

/// Regression: limits were only checked by the daemon, after the copy and send.
#[test]
fn oversized_pastes_and_too_many_files_are_refused_before_copying() {
    let (mut s, _, _) = with_device(scenes::idle);
    let huge = "x".repeat(ftll_protocol::composer::MAX_ATTACHMENT_BYTES + 1);
    assert!(
        s.paste(&rune::ClipboardContent::new(huge)),
        "the paste doesn't fall through into the field"
    );
    assert!(s.composer.attachments.is_empty());
    assert!(s.notice.as_deref().is_some_and(|n| n.contains("at most 20 MB")));
    let many: Vec<std::path::PathBuf> = (0..=ftll_protocol::composer::MAX_ATTACHMENTS)
        .map(|n| format!("{n}.txt").into())
        .collect();
    s.attach_paths(&many);
    assert!(!s.composer.reading(), "nothing read");
    assert!(
        s.notice
            .as_deref()
            .is_some_and(|n| n.contains("at most 20 attachments"))
    );
}

/// Regression: a refused message was gone from the field.
#[test]
fn a_refused_message_comes_back_to_the_field() {
    let (mut s, _, recorder) = with_device(scenes::idle);
    s.composer.set_draft("too much");
    s.send_message();
    assert!(s.composer.draft.text.is_empty());
    let (request, _) = recorder.last();
    s.apply(Update::Failed {
        request,
        command: None,
        error: ftll_protocol::RpcError::new(ftll_protocol::ErrorCode::BadRequest, "too big"),
    });
    assert_eq!(s.composer.draft.text, "too much");
}

#[test]
fn an_offline_offer_holds_the_refused_draft_until_cancel() {
    let (mut rt, recorder) = runtime(scenes::idle);
    for replacement in ["", "A different draft"] {
        rt.update(|s, _| {
            s.composer.set_draft("Ship it");
            s.send_message();
        });
        let (request, command) = recorder.last();
        rt.update(move |s, _| {
            s.apply(Update::Failed {
                request,
                command: Some(command),
                error: ftll_protocol::RpcError::new(ftll_protocol::ErrorCode::Unreachable, "Offline."),
            });
        });
        rt.frame(0.);
        assert!(rt.state.composer.draft.text.is_empty());
        assert!(rt.find("send-when-back").is_some() && rt.state.store.last_error.is_none());
        rt.update(move |s, _| s.composer.set_draft(replacement));
        rt.click("cancel-offline");
        rt.frame(0.);
        assert!(rt.state.offline.unsent.is_none());
        assert_eq!(
            rt.state.composer.draft.text,
            if replacement.is_empty() {
                "Ship it"
            } else {
                replacement
            }
        );
    }
}

#[test]
fn clear_queue_only_removes_confirmed_messages_and_removes_the_head_last() {
    let (mut rt, recorder) = runtime(scenes::queue_paused);
    let before = recorder.commands();
    // Cancel while the controls are still appearing, then reopen without
    // waiting for the exit. Neither click can send a removal.
    rt.click("queue-clear");
    rt.frame(1. / 60.);
    rt.click("queue-keep");
    rt.frame(1. / 60.);
    assert!(rt.state.composer.clear_queue.is_empty());
    rt.click("queue-clear");
    rt.settle_all();
    rt.frame(0.);
    assert_eq!(recorder.commands(), before);
    rt.update(|s, _| {
        let view = s.store.threads.get_mut(&"t-sqlite".into()).unwrap();
        let mut later = view.queue[0].clone();
        later.id = "later".into();
        view.queue.push(later);
    });
    rt.settle_all();
    rt.frame(0.);
    rt.click("queue-confirm");
    rt.frame(0.);
    for expected in ["q2", "q1"] {
        let (request, command) = recorder.last();
        assert!(matches!(command, Command::QueueRemove { id, .. } if id.as_str() == expected));
        rt.update(move |s, _| s.composer_reply(&request, Some(&Reply::Accepted)));
    }
    assert_eq!(recorder.commands().len(), before.len() + 2);
}

#[test]
fn a_stopped_queue_says_it_is_paused_and_how_to_go_on() {
    let mut s = State::default();
    scenes::queue(&mut s);
    let view = s.store.threads.get_mut(&"t-sqlite".into()).unwrap();
    view.thread.status = ftll_protocol::ThreadStatus::Idle;
    view.runs[0].status = ftll_protocol::RunStatus::Interrupted;
    let queue = s.thread().unwrap().queue.clone();
    assert_eq!(
        super::queue::status(&s, &queue),
        "2 queued, paused after Stop. Send now to go on."
    );
}

#[test]
fn a_slot_wait_offers_cancellation_but_cannot_skip_the_line() {
    let (mut rt, recorder) = runtime(scenes::queue_slot);
    assert!(rt.find("waiting-slot-t-sqlite").is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Waiting for a free slot on studio"))
    );
    assert!(rt.find("queue-next").is_none() && rt.find("queued-send-q1").is_none());
    rt.click("queued-remove-q1");
    rt.frame(0.);
    assert!(matches!(recorder.last().1, Command::QueueRemove { id, .. } if id.as_str() == "q1"));
}

#[test]
fn messages_from_before_a_clear_offer_no_edit() {
    let (mut rt, _) = runtime(scenes::idle);
    assert!(rt.find("edit-from-u1").is_some());
    rt.update(|s: &mut State, _| {
        s.store.threads.get_mut(&"t-sqlite".into()).unwrap().session_from = Some(5);
    });
    rt.frame(2.0 / 60.0);
    assert!(rt.find("edit-from-u1").is_none());
}

/// A message that may not have reached the agent says so, with Retry and Discard.
#[test]
fn an_undelivered_message_offers_retry_and_discard() {
    let (mut rt, recorder) = runtime(scenes::idle);
    rt.update(|s: &mut State, _| {
        s.store.threads.get_mut(&"t-sqlite".into()).unwrap().undelivered = vec![ftll_protocol::Undelivered {
            item: "u1".into(),
            error: "connection reset".into(),
            state: DeliveryState::Unconfirmed,
        }];
    });
    rt.frame(2.0 / 60.0);
    assert!(rt.find("undelivered-u1").is_some());
    assert!(
        rt.find("edit-from-u1").is_none(),
        "no rewind while it may not have arrived"
    );
    rt.click("retry-u1");
    rt.frame(3.0 / 60.0);
    assert_eq!(
        recorder.last().1,
        Command::DeliveryRetry {
            thread: "t-sqlite".into(),
            item: "u1".into()
        }
    );
    rt.click("discard-u1");
    rt.frame(4.0 / 60.0);
    assert_eq!(
        recorder.last().1,
        Command::DeliveryDiscard {
            thread: "t-sqlite".into(),
            item: "u1".into()
        }
    );
}

/// Regression: every failure said "Not delivered", even when the agent may
/// have it, and a discarded message went back to offering "Edit from here".
#[test]
fn an_undelivered_message_says_what_is_known_and_never_offers_a_rewind() {
    use super::delivery_line;
    assert_eq!(
        delivery_line(
            crate::theme::Language::English,
            DeliveryState::Refused,
            "400 Bad Request"
        ),
        ("Not delivered: 400 Bad Request".to_owned(), true)
    );
    assert_eq!(
        delivery_line(
            crate::theme::Language::English,
            DeliveryState::Unconfirmed,
            "connection reset"
        ),
        ("Delivery unconfirmed: connection reset".to_owned(), true)
    );
    assert_eq!(
        delivery_line(
            crate::theme::Language::English,
            DeliveryState::Discarded {
                maybe_received: false
            },
            "x"
        ),
        ("Not sent".to_owned(), false)
    );
    assert_eq!(
        delivery_line(
            crate::theme::Language::English,
            DeliveryState::Discarded { maybe_received: true },
            "x"
        ),
        (
            "Discarded. It may still have reached the agent.".to_owned(),
            false
        )
    );
    for state in [
        DeliveryState::Refused,
        DeliveryState::Unconfirmed,
        DeliveryState::Discarded {
            maybe_received: false,
        },
        DeliveryState::Discarded { maybe_received: true },
    ] {
        let line = delivery_line(crate::theme::Language::English, state, "e").0;
        assert!(!line.contains('\u{2014}'), "no em dashes: {line}");
    }

    let (mut rt, _) = runtime(scenes::idle);
    for (frame, maybe_received) in [(2.0, false), (3.0, true)] {
        rt.update(move |s: &mut State, _| {
            s.store.threads.get_mut(&"t-sqlite".into()).unwrap().undelivered =
                vec![ftll_protocol::Undelivered {
                    item: "u1".into(),
                    error: "connection reset".into(),
                    state: DeliveryState::Discarded { maybe_received },
                }];
        });
        rt.frame(frame / 60.0);
        assert!(rt.find("undelivered-u1").is_some());
        assert!(rt.find("retry-u1").is_none(), "nothing left to retry");
        assert!(rt.find("discard-u1").is_none());
        assert!(
            rt.find("edit-from-u1").is_none(),
            "no rewind to a message the agent may lack"
        );
    }
}

/// Regression: each read was bounded on its own, so files read together could
/// overfill the message. Every read for a draft shares one budget, net of what's attached.
#[test]
fn files_read_together_share_the_drafts_room() {
    let (mut s, reads, _) = with_device(scenes::idle);
    s.composer.attachments.push(Pending::bytes(
        1,
        "a.bin".into(),
        "application/octet-stream".into(),
        vec![0u8; 1000],
    ));
    s.attach_paths(&["one.txt".into(), "two.txt".into()]);
    let budgets = reads.1.lock().unwrap().clone();
    assert_eq!(budgets.len(), 2);
    let room = ftll_protocol::composer::MAX_MESSAGE_BYTES - 1000;
    assert_eq!(budgets[0].left(), room, "net of what's attached");
    assert!(
        budgets[0].claim(room - 10),
        "the first read takes nearly all of it"
    );
    assert_eq!(
        budgets[1].left(),
        10,
        "the second read sees only what the first left"
    );
    s.attach_paths(&["three.txt".into()]);
    assert_eq!(
        reads.1.lock().unwrap()[2].left(),
        10,
        "a later drop while they read shares it too"
    );
    s.remove_attachment(1);
    assert_eq!(
        budgets[1].left(),
        1010,
        "removing an attachment gives its room back"
    );
}

// `$` skills (U6)
/// `$` opens the project's skills (not in the `/` menu), Return writes the pick as `$name`, and the
/// message loads each skill its text names.
#[test]
fn dollar_picks_a_skill_and_the_message_loads_it() {
    let (mut rt, recorder) = runtime(scenes::with_skills);
    typed(&mut rt, "/");
    assert!(rt.find("slash-review").is_some() && rt.find("slash-pdf").is_none());
    press(&mut rt, Key::Escape, Mods::default());
    rt.update(|s: &mut State, _| s.composer.set_draft(""));
    rt.frame(2.0 / 60.0);
    typed(&mut rt, "Profile it with $pe");
    assert!(
        rt.find("skill-perf-profile").is_some(),
        "names containing the query"
    );
    assert!(rt.find("skill-pdf").is_none());
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.composer.draft.text, "Profile it with $perf-profile ");
    typed(&mut rt, "and $pdf.");
    press(&mut rt, Key::Escape, Mods::default());
    press(&mut rt, Key::Enter, Mods::default());
    let Command::MessageSend { attachments, .. } = recorder.last().1 else {
        panic!("a message")
    };
    assert_eq!(
        attachments,
        [
            Attachment::Skill {
                id: "skl_pdf".into(),
                name: "pdf".into()
            },
            Attachment::Skill {
                id: "skl_perf".into(),
                name: "perf-profile".into()
            },
        ]
    );
}

// Context chips (U6)
/// A terminal excerpt waits as a chip, can be removed, and otherwise goes after the text, fenced;
/// it alone is enough to send.
#[test]
fn a_context_chip_goes_with_the_message_and_can_be_removed() {
    use super::context::Source;
    let (mut rt, recorder) = runtime(scenes::idle);
    rt.update(|s: &mut State, _| {
        s.add_context(Source::Terminal, "dropped".into());
        s.add_context(Source::Terminal, "error: linker `cc` not found".into());
    });
    rt.frame(2.0 / 60.0);
    assert!(rt.find("composer-terminal-preview").is_some());
    let dropped = rt.state.composer.contexts[0].id;
    rt.click(&format!("remove-context-{dropped}"));
    rt.frame(3.0 / 60.0);
    rt.click("composer-input");
    press(&mut rt, Key::Enter, Mods::default());
    let Command::MessageSend { text, .. } = recorder.last().1 else {
        panic!("a message")
    };
    assert_eq!(text, "Terminal output:\n```\nerror: linker `cc` not found\n```");
    assert!(rt.state.composer.contexts.is_empty());
}

/// Images in messages: a sent image shows as a thumbnail whose
/// bytes the app asks the machine for once, when its row is first drawn; they land as the
/// thumbnail's source, and a press opens it full size. One that can't be read says so.
#[test]
fn a_sent_image_is_read_once_when_drawn_and_opens_full_size() {
    let (mut rt, recorder) = runtime(|s| {
        scenes::image_loading(s);
        s.transcript
            .set_image_cache(rune::ImageCache::new(Arc::new(|| {})));
    });
    let png = crate::thread::scenes::header_png(false);
    let size = png.len();
    rt.poll = Some(crate::app::poll);
    rt.frame(2.0 / 60.0);
    rt.frame(3.0 / 60.0);
    let reads: Vec<_> = recorder
        .sent
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, c)| matches!(c, Command::AttachmentRead { .. }))
        .cloned()
        .collect();
    assert_eq!(
        reads.iter().map(|(_, c)| c.clone()).collect::<Vec<_>>(),
        [Command::AttachmentRead {
            thread: "t-sqlite".into(),
            item: "u1".into(),
            position: 1
        }],
        "only the image, once"
    );
    assert!(rt.find("thumb-name-u1-1").is_some());
    let request = reads[0].0.clone();
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Replied {
            request,
            reply: Reply::Attachment {
                attachment: ftll_protocol::AttachmentBytes {
                    name: "schema.png".into(),
                    mime: "image/png".into(),
                    data: png.into(),
                },
            },
        });
    });
    rt.frame(4.0 / 60.0);
    assert_eq!(rt.state.transcript.images.sent_bytes(), size);
    assert_eq!(
        rt.state.transcript.images.thumbnails(),
        1,
        "the reply started decoding"
    );
    rt.state.transcript.images.wait();
    rt.frame(4.5 / 60.0);
    assert!(
        rt.find("thumb-name-u1-1").is_none(),
        "the image replaced the name"
    );
    rt.click("thumb-u1-1");
    rt.frame(5.0 / 60.0);
    assert_eq!(rt.state.transcript.zoomed.as_deref(), Some("sent:u1:1"));
    assert!(rt.find("image-zoom").is_some());
}

#[test]
fn a_missing_sent_image_explains_why_in_place_without_a_banner() {
    let (mut rt, recorder) = runtime(scenes::image_loading);
    let shows =
        |rt: &Runtime<State>, text: &str| rt.elements().iter().any(|e| e.text.as_deref() == Some(text));
    assert!(shows(&rt, "Loading…"));
    rt.update(|s, _| assert!(s.ask_sent_images()));
    let (request, command) = recorder.last();
    let first = request.clone();
    rt.update(move |s, _| {
        s.apply(Update::Failed {
            request,
            command: Some(command),
            error: ftll_protocol::RpcError::new(ftll_protocol::ErrorCode::NotFound, "attachment 1 of u1"),
        })
    });
    rt.frame(0.);
    rt.settle_all();
    assert!(shows(&rt, "File not found"));
    let (_, name_y) = rt.find("thumb-name-u1-1").unwrap();
    let (_, status_y) = rt.find("thumb-status-u1-1").unwrap();
    assert!(name_y < status_y, "the reason fits below the filename");
    assert!(!shows(&rt, "Loading…"));
    assert!(rt.state.store.last_error.is_none());
    assert!(!rt.state.ask_sent_images());
    rt.click("thumb-retry-u1-1");
    rt.frame(0.);
    assert!(rt.state.ask_sent_images());
    let (again, command) = recorder.last();
    assert!(matches!(command, Command::AttachmentRead { position: 1, .. }));
    assert!(!rt.state.ask_sent_images());
    assert!(shows(&rt, "Loading…"));
    assert_ne!(again, first);
}

/// A thread the daemon couldn't send offers Try again, which asks for it
/// once more; choosing the same thread again did nothing.
#[test]
fn an_unavailable_thread_can_be_asked_for_again() {
    let (mut rt, recorder) = runtime(scenes::idle);
    rt.update(|s: &mut State, _| {
        let thread: ThreadId = "t-sqlite".into();
        s.store.threads.remove(&thread);
        s.store.unavailable.insert(
            thread,
            ftll_protocol::RpcError::new(
                ftll_protocol::ErrorCode::Internal,
                "the satellite sent more than 80 MB at once",
            ),
        );
    });
    rt.frame(2.0 / 60.0);
    let button = rt.presented("retry-load").unwrap().0;
    let status = rt.presented("transcript-status").unwrap().0;
    assert!(button[2] < status[2] / 2.0, "the action should fit its label");
    let before = recorder.watched.lock().unwrap().len();
    rt.click("retry-load");
    rt.frame(3.0 / 60.0);
    assert_eq!(
        recorder.watched.lock().unwrap()[before..],
        [ThreadId::from("t-sqlite")],
        "watched again"
    );
    assert!(rt.find("retry-load").is_none(), "loading again, not failed");
    assert!(rt.state.live(), "Loading moves even for an idle thread");
}

/// A message the agent was too busy for is back in the queue, saying why,
/// with Send now and Remove; Edit too, unless it may already have reached the agent.
#[test]
fn a_returned_message_shows_in_the_queue_with_why_it_waits() {
    let (mut rt, _) = runtime(scenes::queue_returned);
    assert!(rt.find("queued-note-q1").is_some());
    assert!(rt.find("item-u1").is_none(), "its transcript item waits hidden");
    assert!(rt.find("queued-note-q2").is_none());
    for key in ["queued-send-q1", "queued-edit-q1", "queued-remove-q1"] {
        assert!(rt.find(key).is_some(), "{key}");
    }
    let first = rt.state.thread().unwrap().queue[0].clone();
    assert_eq!(
        super::queue::note(crate::theme::Language::English, &first, true).as_deref(),
        Some("Waiting for the agent to finish its own work.")
    );
    assert_eq!(
        super::queue::note(crate::theme::Language::English, &first, false),
        None,
        "idle, the queue's own line says why"
    );
    rt.update(|s: &mut State, _| {
        s.store.threads.get_mut(&"t-sqlite".into()).unwrap().queue[0].maybe_received = true;
    });
    rt.frame(2.0 / 60.0);
    assert!(rt.find("queued-edit-q1").is_none(), "it goes as it is");
    assert!(rt.find("queued-send-q1").is_some() && rt.find("queued-remove-q1").is_some());
    let first = rt.state.thread().unwrap().queue[0].clone();
    assert_eq!(
        super::queue::note(crate::theme::Language::English, &first, true).as_deref(),
        Some(
            "Waiting for the agent to finish its own work. Delivery unconfirmed. It may already have reached the agent."
        )
    );
}

/// Removed from the queue, a message that may have arrived shows again in the
/// transcript, discarded, with no rewind offered.
#[test]
fn a_removed_message_that_may_have_arrived_shows_discarded_in_place() {
    let (mut rt, _) = runtime(scenes::queue_returned);
    rt.update(|s: &mut State, _| {
        let view = s.store.threads.get_mut(&"t-sqlite".into()).unwrap();
        view.queue.remove(0);
        view.undelivered = vec![ftll_protocol::Undelivered {
            item: "u1".into(),
            error: String::new(),
            state: DeliveryState::Discarded { maybe_received: true },
        }];
        // Changed in place, so the transcript is told, as an update would.
        s.transcript.sync(s.store.threads.get(&"t-sqlite".into()));
    });
    rt.frame(2.0 / 60.0);
    assert!(rt.find("item-u1").is_some());
    assert!(rt.find("undelivered-u1").is_some());
    assert!(rt.find("edit-from-u1").is_none());
}

/// The toolbar gives way in order as the window narrows (DESIGN §11.1): the context meter first,
/// then the effort; the model's name stays whole and both of a run's discs stay.
#[test]
fn a_narrowing_toolbar_drops_the_meter_then_the_effort_and_keeps_the_model_whole() {
    let mut seen = Vec::new();
    for window in [1180.0, 1060.0, 1020.0, 980.0, 940.0] {
        let mut state = State::default();
        scenes::queue(&mut state);
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(state, view, (window, 760.0), env);
        for _ in 0..3 {
            rt.frame(1.0 / 60.0);
        }
        let at = |key: &str| rt.find(key).is_some();
        let (meter, effort) = (at("context-usage"), at("effort-chip"));
        assert!(!meter || effort, "at {window} the effort went before the meter");
        assert!(at("stop") && at("send"), "both discs at {window}");
        let chip = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("model-chip"))
            .unwrap();
        let name = rt.state.current_model().map(|m| m.name.clone()).unwrap();
        let natural = rune::text::measure(
            &name,
            &[],
            crate::theme::Theme::new(true).text(crate::theme::text::UI),
            None,
        )
        .0;
        assert!(
            chip.rect[2] >= natural,
            "{name} is cut at {window}: {:.0} < {natural:.0}",
            chip.rect[2]
        );
        seen.push((meter, effort));
    }
    assert_eq!(seen.first(), Some(&(true, true)), "wide, all of it shows");
    assert_eq!(
        seen.last(),
        Some(&(false, false)),
        "narrow, both gave way: {seen:?}"
    );
}

/// While a run goes, the send disc says which Return does: queue or steer, by its glyph and its
/// accessible name.
#[test]
fn the_running_send_disc_says_whether_return_queues_or_steers() {
    let (mut rt, _) = runtime(scenes::queue);
    let label = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("send"))
            .and_then(|e| e.label)
    };
    rt.update(|s, _| s.composer.prefs.follow_up = super::prefs::FollowUp::Queue);
    rt.frame(1.0 / 60.0);
    assert_eq!(label(&rt).as_deref(), Some("Queue"));
    rt.update(|s, _| s.composer.prefs.follow_up = super::prefs::FollowUp::Steer);
    rt.frame(1.0 / 60.0);
    assert_eq!(label(&rt).as_deref(), Some("Steer"));
}

#[test]
fn goal_commands_use_the_session_instead_of_sending_chat_text() {
    let (mut rt, recorder) = runtime(scenes::goal);
    assert!(rt.find("thread-goal").is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Active goal · 2 of 4 steps"))
    );
    rt.update(|s, _| s.composer.set_draft("Keep this draft"));
    rt.frame(1. / 60.);
    rt.click("edit-goal");
    assert_eq!(rt.state.composer.draft.text, "Keep this draft");
    rt.update(|s, _| s.composer.set_draft(""));
    rt.frame(1. / 60.);
    rt.click("edit-goal");
    rt.frame(1. / 60.);
    assert_eq!(
        rt.state.composer.draft.text,
        "/goal Keep the cursor visible at every width"
    );
    assert!(recorder.commands().is_empty());
    for argument in [
        "Keep the cursor visible at every width",
        "",
        "pause",
        "resume",
        "clear",
    ] {
        if rt.state.composer.draft.text.is_empty() {
            typed(&mut rt, format!("/goal {argument}").trim_end());
        }
        press(&mut rt, Key::Enter, Mods::default());
        assert_eq!(
            recorder.last().1,
            Command::SlashCommandRun {
                thread: "t-stream".into(),
                name: "goal".into(),
                arguments: argument.into(),
            }
        );
    }
    assert!(sends(&recorder).is_empty());
}

#[test]
fn send_and_move_waits_for_acceptance_and_respects_a_new_draft() {
    let (mut rt, recorder) = runtime(scenes::idle);
    let next = crate::sidebar::Layout::new(&rt.state.store.shell, &rt.state.sidebar)
        .step(rt.state.selected.as_ref(), 1)
        .unwrap()
        .clone();
    let accepted = |rt: &mut Runtime<State>, request| {
        rt.update(move |s: &mut State, tx| {
            crate::motion::apply(
                s,
                Update::Replied {
                    request,
                    reply: Reply::MessageSent {
                        run: "r2".into(),
                        item: "u2".into(),
                    },
                },
                tx,
            )
        })
    };
    typed(&mut rt, "Review");
    press(&mut rt, Key::Enter, cmd());
    assert_eq!(rt.state.selected, Some("t-sqlite".into()));
    let (request, _) = recorder.last();
    typed(&mut rt, "Still writing");
    accepted(&mut rt, request);
    assert_eq!(rt.state.composer.draft.text, "Still writing");
    press(&mut rt, Key::Enter, cmd());
    accepted(&mut rt, recorder.last().0);
    assert_eq!(rt.state.selected, Some(next));

    let (mut rt, recorder) = runtime(scenes::idle);
    typed(&mut rt, "Check the release");
    rt.update(|s, _| s.send_and_move(true));
    accepted(&mut rt, recorder.last().0);
    let (request, command) = recorder.last();
    assert!(matches!(command, Command::ThreadCreate { .. }));
    typed(&mut rt, "One more thing");
    let mut thread = rt.state.current_thread().unwrap().clone();
    thread.id = "new".into();
    rt.update(move |s, _| {
        s.apply(Update::Replied {
            request,
            reply: Reply::Thread { thread },
        })
    });
    assert_eq!(rt.state.selected, Some("t-sqlite".into()));
    assert_eq!(rt.state.composer.draft.text, "One more thing");

    // An accepted send can open the placement picker before it creates a thread.
    let (mut rt, recorder) = runtime(|s| {
        crate::machines::scenes::host_picker(s);
        s.machines.host_menu = false;
    });
    typed(&mut rt, "Review");
    rt.update(|s, _| s.send_and_move(true));
    rt.frame(1. / 60.);
    assert!(rt.state.machines.picker.is_none());
    accepted(&mut rt, recorder.last().0);
    rt.frame(1. / 60.);
    let (opening, opacity) = rt.presented("picker-panel").unwrap();
    assert_eq!(opacity, 1.);
    rt.settle_all();
    rt.frame(0.);
    assert_ne!(opening, rt.presented("picker-panel").unwrap().0);
}

#[test]
fn compare_launches_one_batch_with_the_literal_draft_and_separate_worktrees() {
    let (mut rt, recorder) = runtime(|s| {
        scenes::idle(s);
        crate::hub::scenes::with_hubs(s, vec![crate::hub::scenes::hub()]);
    });
    typed(&mut rt, "Review {key}");
    rt.update(|s: &mut State, _| s.open_comparison());
    rt.frame(1. / 60.);
    rt.settle_all();
    rt.frame(0.);
    let button = rt.presented("compare-send").unwrap().0;
    for key in [
        "model-opencode/big-pickle",
        "model-opencode/deepseek-v4.1-flash-free",
        "compare-send",
    ] {
        assert_eq!(rt.presented("compare-send").unwrap().0, button);
        assert!(rt.find(key).is_some(), "{key}");
        rt.click(key);
        rt.frame(1. / 60.);
        if let Some(id) = key.strip_prefix("model-") {
            let fade = rt.presented(&format!("chosen-{id}")).unwrap().1;
            assert!(fade > 0. && fade < 1., "the selection fades in");
        }
    }
    let Command::Swarm(ftll_protocol::swarm::Command::Launch(launch)) = recorder.last().1 else {
        panic!("batch launch")
    };
    assert!(launch.worktree);
    let items = launch.planned().unwrap();
    assert_eq!(items.len(), 2);
    assert_ne!(items[0].model, items[1].model);
    assert!(items.iter().all(|i| i.brief == "Review {key}"));
    let request = recorder.last().0;
    rt.click("composer-input");
    press(&mut rt, Key::Enter, Mods::default());
    assert!(sends(&recorder).is_empty());
    typed(&mut rt, "!");
    let draft = rt.state.composer.draft.text.clone();
    rt.update(move |s, _| {
        s.apply(Update::Replied {
            request,
            reply: Reply::Accepted,
        })
    });
    assert_ne!(draft, "Review {key}");
    assert_eq!(rt.state.composer.draft.text, draft);
}

#[test]
fn hash_filters_recent_pulls_without_sending_on_pick() {
    use ftll_protocol::pulls;
    let (mut rt, recorder) = runtime(scenes::idle);
    typed(&mut rt, "Review #");
    let (request, command) = recorder.last();
    assert!(matches!(command,Command::Pulls(pulls::Command::List { project, .. }) if project.0 == "p-ftll"));
    typed(&mut rt, "hub");
    assert_eq!(recorder.last().0, request);
    let reply = |request, rows| Update::Replied {
        request,
        reply: Reply::Pulls(pulls::Reply::List { rows, me: None }),
    };
    let open = reply(request, vec![]);
    rt.update(move |s, tx| crate::motion::apply(s, open, tx));
    let (request, command) = recorder.last();
    assert!(matches!(
        command,
        Command::Pulls(pulls::Command::List {
            filter: pulls::Filter::Closed,
            ..
        })
    ));
    let mut rows = crate::pulls::scenes::rows();
    for row in &mut rows {
        row.state = ftll_protocol::git::PrState::Merged;
    }
    assert!(!crate::motion::ui_beat(
        &rt.state,
        &reply("old-list".into(), vec![])
    ));
    let recent = reply(request, rows);
    assert!(crate::motion::ui_beat(&rt.state, &recent));
    rt.update(move |s, tx| crate::motion::apply(s, recent, tx));
    rt.frame(1. / 60.);
    let opacity = rt.presented("reference-96").unwrap().1;
    assert!(opacity > 0. && opacity < 1., "the results fade in");
    let check_inset = |rt: &Runtime<State>| {
        let ([_, y, _, h], _) = rt.presented("composer-popover").unwrap();
        let ([_, top, _, height], _) = rt.presented("reference-list").unwrap();
        assert!(
            (y + h - top - height - crate::theme::space::X3).abs() <= 0.5,
            "the last result stays inside the menu as it grows"
        );
    };
    check_inset(&rt);
    assert!(rt.find("reference-94").is_none());
    press(&mut rt, Key::Down, Mods::default());
    check_inset(&rt);
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(rt.state.composer.draft.text, "Review #95 ");
    assert!(sends(&recorder).is_empty());
    press(&mut rt, Key::Enter, Mods::default());
    assert_eq!(sends(&recorder), [("Review #95".into(), Delivery::Queue)]);
}

#[test]
fn past_pulls_can_be_browsed_while_open_pulls_match() {
    use ftll_protocol::pulls;
    let (mut rt, recorder) = runtime(scenes::pull_reference);
    rt.click("reference-history");
    rt.frame(1. / 60.);
    assert!(matches!(recorder.last().1, Command::Pulls(pulls::Command::List {
        filter: pulls::Filter::Closed, query, ..
    }) if query.is_empty()));
    assert_eq!(rt.state.composer.draft.text, "Check the release notes against #9");
    assert!(sends(&recorder).is_empty());
}

#[test]
fn a_suggestion_waits_for_acceptance_and_cannot_replace_typing() {
    use ftll_client::Topic;
    use ftll_protocol::{Event, EventRecord, RunOutcome, Seq, StreamItem};
    let (mut rt, recorder) = runtime(scenes::idle);
    let finish = |s: &mut State, seq| {
        s.apply(Update::Stream {
            topic: Topic::Thread("t-sqlite".into()),
            item: StreamItem::Event(EventRecord {
                seq: Seq(seq),
                at: 0,
                event: Event::RunFinished {
                    thread: "t-sqlite".into(),
                    run: "r1".into(),
                    outcome: RunOutcome::Completed,
                },
            }),
        })
    };
    let answer = |s: &mut State, tx: &mut rune::Tx| {
        crate::motion::apply(
            s,
            Update::Replied {
                request: "suggest-r1".into(),
                reply: Reply::Suggestion {
                    text: Some("Add a recovery test.".into()),
                },
            },
            tx,
        )
    };
    rt.update(move |s: &mut State, _| finish(s, 10));
    assert!(
        !recorder
            .commands()
            .iter()
            .any(|c| matches!(c, Command::ThreadSuggest { .. }))
    );
    rt.update(move |s: &mut State, _| {
        s.toggle_suggestions();
        finish(s, 11);
    });
    assert!(matches!(recorder.last().1, Command::ThreadSuggest { .. }));
    rt.update(answer);
    rt.frame(1. / 60.);
    assert!(rt.state.composer.draft.text.is_empty());
    let hint = rt.presented("use-suggestion").unwrap().1;
    assert!(hint > 0. && hint < 1., "the hint fades in");
    assert_eq!(rt.presented("composer-input").unwrap().1, 1.);
    assert_eq!(rt.presented_focus_key(), Some("composer-input"));
    typed(&mut rt, "x");
    assert_eq!(rt.state.composer.draft.text, "x");
    assert!(rt.find("use-suggestion").is_none());
    rt.update(move |s: &mut State, _| {
        s.composer.set_draft("");
        finish(s, 12);
    });
    rt.update(answer);
    rt.frame(1. / 60.);
    press(&mut rt, Key::Tab, Mods::default());
    assert_eq!(rt.state.composer.draft.text, "Add a recovery test.");
    assert!(rt.find("use-suggestion").is_none());
    assert!(sends(&recorder).is_empty());
    rt.update(move |s: &mut State, _| {
        s.composer.set_draft("");
        finish(s, 13);
    });
    typed(&mut rt, "mine");
    rt.update(answer);
    assert_eq!(rt.state.suggested_text(), None);
    assert_eq!(rt.state.composer.draft.text, "mine");
}

#[test]
fn typing_retargets_the_composer_while_the_toolbar_stays_put() {
    for reduced in [false, true] {
        let (mut rt, _) = runtime(scenes::idle);
        rt.set_system_reduced_motion(reduced);
        typed(&mut rt, "one");
        rt.settle_all();
        let top = |rt: &Runtime<State>| rt.presented("draft-viewport").unwrap().0[1];
        let send = rt.presented("send").unwrap().0;
        let check_caret = |rt: &Runtime<State>| {
            // ElementInfo.caret is the layout target. The IME area follows the drawn caret.
            let caret = rt.ime_area.unwrap();
            let viewport = rt.presented("draft-viewport").unwrap().0;
            assert!(
                caret[1] >= viewport[1] - 0.5 && caret[1] + caret[3] <= viewport[1] + viewport[3] + 0.5,
                "caret {caret:?} outside {viewport:?}"
            );
        };
        let start = top(&rt);
        let newline = Mods {
            shift: true,
            ..Mods::default()
        };
        press(&mut rt, Key::Enter, newline);
        check_caret(&rt);
        typed(&mut rt, "two");
        let mid = top(&rt);
        press(&mut rt, Key::Enter, newline);
        check_caret(&rt);
        typed(&mut rt, "three");
        assert_eq!(rt.state.composer.draft.text, "one\ntwo\nthree");
        assert!(rt.state.composer.draft.focused);
        let next = top(&rt);
        for _ in 0..60 {
            rt.frame(1. / 60.);
            assert_eq!(rt.presented("send").unwrap().0, send);
        }
        let end = top(&rt);
        let line = (start - end) / 2.;
        assert!(line > 0.);
        if reduced {
            assert_eq!(mid, start - line);
            assert_eq!(next, end);
        } else {
            assert!(
                mid < start && mid > start - line && next < mid && next > end,
                "composer top {start} -> {mid} -> {next} -> {end}"
            );
        }

        rt.paste("\nAnother line".repeat(15));
        for _ in 0..60 {
            rt.frame(1. / 60.);
            check_caret(&rt);
        }
    }
}

#[test]
fn a_missed_mention_tracks_edits_renames_and_same_sequence_reconnects() {
    use ftll_client::Topic;
    use ftll_protocol::{Event, EventRecord, Seq, ShellSnapshot, StreamItem};

    let (mut rt, _) = runtime(scenes::idle);
    rt.poll = Some(crate::app::poll);
    rt.frame(0.0);
    assert!(rt.state.palette.indexed_threads() > 0);
    typed(&mut rt, "@protox");
    let has_proto = |rt: &Runtime<State>| {
        matches!(&rt.state.composer.popover, Popover::Files { local, .. }
            if local.iter().any(|m| m.key() == "mention-thread-t-proto"))
    };
    assert!(!has_proto(&rt));
    press(&mut rt, Key::Backspace, Mods::default());
    assert!(has_proto(&rt));
    typed(&mut rt, "xy");
    assert!(!has_proto(&rt));
    rt.update(|s, _| {
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(EventRecord {
                seq: Seq(10),
                at: 10,
                event: Event::ThreadRenamed {
                    thread: "t-proto".into(),
                    title: "ProtoXYZ".into(),
                },
            }),
        })
    });
    typed(&mut rt, "z");
    assert!(has_proto(&rt));
    typed(&mut rt, "/");
    assert!(!has_proto(&rt));
    rt.update(|s, _| {
        let shell = &s.store.shell;
        let mut threads = shell.threads.clone();
        threads
            .iter_mut()
            .find(|t| t.id.as_str() == "t-proto")
            .unwrap()
            .title = "ProtoXYZ/src".into();
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Shell(ShellSnapshot {
                seq: shell.seq.unwrap(),
                projects: shell.projects.clone(),
                threads,
                default_runtime_mode: shell.default_runtime_mode,
                agents: vec![],
            }),
        });
    });
    typed(&mut rt, "s");
    assert!(has_proto(&rt));
    press(&mut rt, Key::Enter, Mods::default());
    assert!(rt.state.composer.draft.text.contains("ftll://thread/t-proto"));
}

#[test]
fn at_picks_a_thread_and_keeps_a_late_file_reply_out() {
    let (mut rt, recorder) = runtime(scenes::idle);
    typed(&mut rt, "See @proto");
    assert!(rt.find("mention-thread-t-proto").is_some());
    let (request, _) = recorder.last();
    rt.click("mention-thread-t-proto");
    rt.frame(1. / 60.);
    assert!(rt.state.composer.draft.text.contains("ftll://thread/t-proto"));
    rt.update(move |s, _| {
        s.apply(Update::Replied {
            request,
            reply: Reply::Files {
                files: vec![FileMatch {
                    path: "wrong.rs".into(),
                    directory: false,
                    positions: vec![],
                }],
            },
        })
    });
    rt.frame(1. / 60.);
    assert!(rt.state.composer.draft.text.contains("ftll://thread/t-proto"));
}

#[test]
fn project_and_model_mentions_are_text_without_switching_or_attaching_files() {
    let (mut rt, recorder) = runtime(scenes::idle);
    typed(&mut rt, "Use @web");
    assert!(rt.find("mention-project-/Users/you/src/website").is_some());
    press(&mut rt, Key::Tab, Mods::default());
    let project = rt.state.current_project().unwrap();
    let catalog = rt.state.composer.models.remove(&project).unwrap();
    let request = RequestId("delayed-model-list".into());
    rt.state
        .composer
        .asked
        .insert(request.clone(), super::Asked::Models(project));
    typed(&mut rt, "@big:pi");
    assert!(rt.find("mention-model-opencode/big-pickle").is_none());
    rt.update(move |s, _| {
        s.apply(Update::Replied {
            request,
            reply: Reply::Models {
                models: catalog.models,
                default: catalog.default,
            },
        })
    });
    rt.frame(1. / 60.);
    assert!(rt.find("mention-model-opencode/big-pickle").is_some());
    press(&mut rt, Key::Enter, Mods::default());
    assert!(sends(&recorder).is_empty());
    assert!(
        !recorder
            .commands()
            .iter()
            .any(|c| matches!(c, Command::ThreadConfigure { .. }))
    );
    press(&mut rt, Key::Enter, Mods::default());
    let Command::MessageSend {
        text, attachments, ..
    } = recorder.last().1
    else {
        panic!("message")
    };
    assert_eq!(text, r#"Use @"/Users/you/src/website" model:opencode/big-pickle"#);
    assert!(attachments.is_empty());
}

#[test]
fn thread_login_waits_for_confirmation_and_ignores_stale_choices() {
    use ftll_protocol::credential::{Pin, Selection, ThreadLogin};
    use ftll_protocol::{Event, EventRecord, Seq, StreamItem};
    for reduced in [false, true] {
        let (mut rt, recorder) = runtime(scenes::logins);
        rt.set_system_reduced_motion(reduced);
        rt.update(|s, _| s.composer.picker = None);
        rt.frame(0.25);
        let choices = rt.state.composer.logins.choices.clone();
        let thread = ThreadId::from("t-sqlite");
        let work = choices[0].pin.clone();
        let reveal = |rt: &mut Runtime<State>| {
            rt.click("login-chip");
            rt.frame(0.25);
            assert!(rt.find("login-acc_personal").is_some());
        };
        reveal(&mut rt);
        press(&mut rt, Key::Escape, Mods::default());
        assert!(rt.state.composer.picker.is_none());
        assert_eq!(
            recorder.commands(),
            [Command::ThreadLogins {
                thread: thread.clone()
            }]
        );
        reveal(&mut rt);
        press(&mut rt, Key::Up, Mods::default());
        press(&mut rt, Key::Enter, Mods::default());
        let (request, command) = recorder.last();
        assert_eq!(
            command,
            Command::ThreadLoginSet {
                thread: thread.clone(),
                revision: 3,
                selection: Selection::Pin(work.clone()),
            }
        );
        rt.update(|s, _| {
            s.apply(Update::Replied {
                request,
                reply: Reply::Accepted,
            });
            s.composer.set_draft("keep until confirmed");
            s.submit(false);
        });
        assert_eq!(recorder.commands().len(), 3);
        assert_eq!(
            rt.state.current_thread().unwrap().login.pin.as_ref(),
            Some(&choices[1].pin)
        );
        let changed = |seq, pin: Option<Pin>| Update::Stream {
            topic: ftll_client::Topic::Thread(thread.clone()),
            item: StreamItem::Event(EventRecord {
                seq: Seq(seq),
                at: 0,
                event: Event::ThreadLoginChanged {
                    thread: thread.clone(),
                    login: ThreadLogin {
                        revision: seq - 6,
                        pin,
                    },
                },
            }),
        };
        rt.update(|s, _| s.apply(changed(10, Some(work.clone()))));
        let (first, read) = recorder.last();
        assert_eq!(
            read,
            Command::ThreadLogins {
                thread: thread.clone()
            }
        );
        rt.update(|s, _| s.load_thread_logins());
        let latest = recorder.last().0;
        let current = ThreadLogin {
            revision: 4,
            pin: Some(work.clone()),
        };
        rt.update(|s, _| {
            s.apply(Update::Replied {
                request: latest,
                reply: Reply::ThreadLogins {
                    current: current.clone(),
                    choices,
                },
            });
            s.apply(Update::Replied {
                request: first,
                reply: Reply::ThreadLogins {
                    current,
                    choices: Vec::new(),
                },
            });
        });
        rt.frame(0.25);
        reveal(&mut rt);
        rt.click("login-default");
        rt.frame(0.25);
        assert_eq!(
            recorder.last().1,
            Command::ThreadLoginSet {
                thread: thread.clone(),
                revision: 4,
                selection: Selection::Default,
            }
        );
        rt.update(|s, _| s.apply(changed(11, None)));
        assert_eq!(rt.state.composer.draft.text, "keep until confirmed");
        assert!(rt.state.current_thread().unwrap().login.pin.is_none());
        let read = recorder.last().0;
        rt.update(|s, _| {
            let stale = s.composer.logins.choices.clone();
            s.select("t-other".into());
            s.apply(Update::Replied {
                request: read,
                reply: Reply::ThreadLogins {
                    current: ThreadLogin {
                        revision: 5,
                        pin: None,
                    },
                    choices: stale,
                },
            });
        });
        assert!(rt.state.composer.logins.choices.is_empty());
    }

    let (mut rt, recorder) = runtime(scenes::login_running);
    assert!(rt.find("login-chip").is_none());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Personal"))
    );
    rt.click("login-current");
    assert!(
        !recorder
            .commands()
            .iter()
            .any(|c| matches!(c, Command::ThreadLoginSet { .. }))
    );
}
