//! Transcript frames with the sidebar open, a second pane, or speech controls.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_client::Update;
use ftll_protocol::{ForkOrigin, StreamItem};
use ftll_ui::speech::Recorder;
use rune::{Key, KeyEvent, Mods};

use super::super::{connected, shell, transcript};
use super::{Activity, FRAME, budget_alone, emit, emit_spread, page_budget, page_budget_at, rests, window};

const NARROW: (f32, f32) = (940., 760.);

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::thread:: -- --nocapture --test-threads=1"
)]
fn narrow_thread_pages_paint_and_rest() {
    let _alone = budget_alone();
    for (name, key, activity) in [
        ("thread-sent", "item-u1", Activity::Thread),
        ("tools-folded", "line-t7", Activity::Still),
        ("find", "find-input", Activity::Still),
        ("composer-models", "model-search", Activity::Still),
        ("composer-queue", "model-chip", Activity::Thread),
    ] {
        page_budget_at(name, key, activity, NARROW);
    }
    // Dock Details beside the thread, leaving less room for the toolbar.
    page_budget_at(
        "thread-details",
        "details-runs-on",
        Activity::Still,
        (1200., 800.),
    );
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::thread:: -- --nocapture --test-threads=1"
)]
fn folded_turns_scroll_and_accept_typing_within_a_frame() {
    const TURNS: usize = 5_000;
    let _alone = budget_alone();
    let mut scroll = [Duration::ZERO; 3];
    let mut typing = [Duration::ZERO; 3];
    for run in 0..3 {
        let mut rt = window(|s| {
            connected(s);
            s.apply(shell(100));
            s.select("t1".into());
            s.apply(transcript(1, TURNS));
        });
        rt.set_viewport(NARROW, 2.);
        rt.frame(0.);
        rests(&mut rt, "folded transcript");
        let mut frames = Vec::with_capacity(240);
        for step in 0..240 {
            let start = Instant::now();
            rt.wheel(650., 350., if step < 120 { 240. } else { -240. });
            rt.frame(FRAME);
            frames.push(start.elapsed());
            if step == 119 {
                assert!(rt.find("jump-latest").is_some(), "still at the tail");
            }
        }
        scroll[run] = emit_spread("thread.narrow.scroll", TURNS, &mut frames).1;
        rests(&mut rt, "after scrolling");
        // A tall Markdown reply can fill several screens. Land on a known
        // folded turn to check both labels without depending on wheel alignment.
        rt.update(|_, tx| {
            tx.instant();
            tx.scroll_center("head-r4900");
        });
        rt.frame(FRAME);
        rests(&mut rt, "folded turn");
        assert!(rt.find("byline-head-r4900").is_some());
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("3 tool calls") && e.visible[3] > 0.)
        );
        rt.click("composer-input");
        rt.frame(FRAME);
        frames.clear();
        let message = "Keep the toolbar on one line. ".repeat(4);
        for c in message.chars() {
            let start = Instant::now();
            rt.key(KeyEvent {
                key: Key::Text(c.to_string()),
                mods: Mods::default(),
            });
            rt.frame(FRAME);
            frames.push(start.elapsed());
        }
        assert_eq!(rt.state.composer.draft.text, message);
        typing[run] = emit_spread("thread.narrow.type", TURNS, &mut frames).1;
        rests(&mut rt, "after typing");
    }
    scroll.sort();
    typing.sort();
    assert!(scroll[1] < Duration::from_millis(2), "scroll p99 {scroll:?}");
    assert!(typing[1] < Duration::from_millis(8), "typing p99 {typing:?}");
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::thread:: -- --nocapture --test-threads=1"
)]
fn side_chats_quotes_and_thread_windows_paint_and_rest() {
    let _alone = budget_alone();
    for (name, key) in [
        ("side-chat", "side-history"),
        ("side-nested", "side-parent"),
        ("side-slash", "slash-side"),
        ("quote", "quote-selection"),
        ("quote-chip", "context-1"),
        ("focus-transcript", "transcript-focus"),
    ] {
        page_budget(name, key, Activity::Still);
    }
    page_budget("thread-window", "composer-input", Activity::Thread);
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::thread:: -- --nocapture --test-threads=1"
)]
fn read_aloud_only_wakes_while_playing() {
    let _alone = budget_alone();
    let mut runs = [Duration::ZERO; 3];
    for run in &mut runs {
        let recorder = Arc::new(Recorder::default());
        let mut rt = window(|s| {
            ftll_ui::thread::scenes::diagrams(s);
            s.speech.sink = Some(recorder.clone());
            s.read_aloud("r1".into());
        });
        let start = Instant::now();
        rt.frame(0.);
        let first = start.elapsed();
        emit("read-aloud.first", 1, first);
        assert!(rt.find("reading-transport").is_some());
        let mut frames = Vec::with_capacity(240);
        for _ in 0..240 {
            let start = Instant::now();
            rt.frame(FRAME);
            frames.push(start.elapsed());
        }
        *run = first.max(emit_spread("read-aloud", 1, &mut frames).1);
        assert!(rt.next_wake().is_some_and(|d| d <= Duration::from_millis(250)));
        for action in ["pause", "resume", "finish"] {
            let start = Instant::now();
            if action == "finish" {
                recorder.finish();
            } else {
                rt.click("reading-pause");
            }
            rt.frame(FRAME);
            let elapsed = start.elapsed();
            emit(&format!("read-aloud.{action}"), 1, elapsed);
            *run = (*run).max(elapsed);
            if action == "resume" {
                assert!(rt.next_wake().is_some_and(|d| d <= Duration::from_millis(250)));
            } else {
                rests(&mut rt, action);
            }
            assert_eq!(rt.find("reading-transport").is_some(), action != "finish");
            assert_eq!(rt.state.speech.reading.is_some(), action != "finish");
        }
    }
    runs.sort();
    assert!(runs[1] < Duration::from_millis(8), "Read aloud {runs:?}");
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::thread:: -- --nocapture --test-threads=1"
)]
fn scrolling_a_long_fork_history_leaves_the_conversation_in_place() {
    const COPIED: usize = 5_000;
    let _alone = budget_alone();
    let mut runs = [Duration::ZERO; 3];
    for run in &mut runs {
        let mut rt = window(|s| {
            connected(s);
            s.apply(shell(100));
            s.select("t1".into());
            let mut update = transcript(1, COPIED + 1);
            let Update::Stream {
                item: StreamItem::Thread(snapshot),
                ..
            } = &mut update
            else {
                unreachable!()
            };
            // A fork inherits items, but only the local turn has a RunStarted.
            snapshot.runs.drain(..COPIED);
            snapshot.thread.forked_from = Some(Box::new(ForkOrigin {
                side_chat: true,
                thread: "t0".into(),
                title: "Parent".into(),
                item: None,
            }));
            s.apply(update);
            s.sidebar.closed = true;
        });
        rt.frame(0.);
        rests(&mut rt, "split history");
        let [x, y, w, h] = rt.presented("side-history-scroll").unwrap().0;
        let answer = rt.presented("item-5000-6").unwrap().0;
        assert!(answer[0] > x + w);
        assert!(rt.find("item-4999-6").is_some());
        let mut frames = Vec::with_capacity(240);
        for step in 0..240 {
            let start = Instant::now();
            rt.wheel(x + w / 2., y + h / 2., if step < 120 { 240. } else { -240. });
            rt.frame(FRAME);
            frames.push(start.elapsed());
            if step == 119 {
                assert!(rt.find("item-4999-6").is_none(), "history did not scroll");
                assert_eq!(rt.presented("item-5000-6").unwrap().0, answer);
            }
        }
        *run = emit_spread("thread.split.scroll", COPIED, &mut frames).1;
        rests(&mut rt, "split history after scrolling");
    }
    runs.sort();
    assert!(runs[1] < Duration::from_millis(2), "split scroll p99 {runs:?}");
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::thread::sent_images -- --nocapture --test-threads=1"
)]
fn sent_images_and_the_viewer_rest_between_actions() {
    let _alone = budget_alone();
    for (name, key) in [
        ("sent-images", "thumb-u1-0"),
        ("sent-image-loading", "thumb-status-u1-1"),
        ("sent-image-missing", "thumb-retry-u1-1"),
        ("image-zoom", "image-scale"),
        ("image-pixels", "zoomed-image"),
    ] {
        page_budget(name, key, Activity::Still);
    }

    // The second zoom covers enough of this window to require a solid sheet.
    let mut runs = [Duration::ZERO; 3];
    for run in &mut runs {
        let mut rt = window(ftll_ui::thread::scenes::sent_images);
        rt.set_viewport((900., 700.), 2.);
        rt.frame(0.);
        rests(&mut rt, "image thumbnails");
        for (key, width) in [
            ("thumb-u1-0", 128.),
            ("image-scale", 256.),
            ("image-scale", 512.),
            ("image-next", 128.),
            ("image-previous", 128.),
            ("image-close", 0.),
        ] {
            let start = Instant::now();
            rt.click(key);
            rt.frame(FRAME);
            let elapsed = start.elapsed();
            emit(key, width as usize, elapsed);
            *run = (*run).max(elapsed);
            rt.state.transcript.images.wait();
            rests(&mut rt, key);
            if width == 0. {
                assert!(rt.find("image-sheet").is_none());
                continue;
            }
            assert_eq!(rt.presented("zoomed-image").unwrap().0[2], width);
            if width == 512. {
                let sheet = rt
                    .elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some("image-sheet"))
                    .unwrap();
                assert_eq!(sheet.backdrop_blur, 0.);
            }
        }
    }
    runs.sort();
    assert!(runs[1] < Duration::from_millis(8), "image viewer {runs:?}");
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::thread::composer_ -- --nocapture --test-threads=1"
)]
fn composer_choices_and_previews_rest_between_edits() {
    let _alone = budget_alone();
    for (name, key) in [
        ("composer-suggestion", "use-suggestion"),
        ("composer-goal", "thread-goal"),
        ("composer-compare", "compare-send"),
        ("composer-pr", "reference-96"),
        ("composer-pr-history", "reference-94"),
        ("composer-mention", "mention-file-apps/daemon/src/projects.rs"),
        (
            "composer-mentions",
            "mention-file-crates/ftll-opencode/src/openapi.rs",
        ),
        ("composer-skills", "skill-perf-profile"),
        ("composer-context", "composer-terminal-preview"),
        ("host-picker", "host-menu"),
        ("composer-attachments", "attachment-1"),
    ] {
        page_budget(name, key, Activity::Still);
    }
}

/// The goal can be thousands of turns behind the current plan. Only the
/// plan changes while an agent works through it.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::thread::composer_ -- --nocapture --test-threads=1"
)]
fn composer_goal_progress_in_a_long_thread_stays_within_a_frame() {
    use ftll_client::Topic;
    use ftll_protocol::{Event, Todo, TodoStatus, TurnItemBody};
    use ftll_ui::motion;
    const TURNS: usize = 5_000;
    let _alone = budget_alone();
    let mut runs = [Duration::ZERO; 3];
    for run in &mut runs {
        let mut update = transcript(1, TURNS);
        let Update::Stream {
            item: StreamItem::Thread(snapshot),
            ..
        } = &mut update
        else {
            unreachable!()
        };
        snapshot.items[0].body = ftll_ui::thread::scenes::user("/goal Check every revision");
        let plan = |done| TurnItemBody::TodoList {
            todos: (0..4)
                .map(|i| Todo {
                    content: format!("Check revision {i}"),
                    status: if i < done {
                        TodoStatus::Completed
                    } else {
                        TodoStatus::Pending
                    },
                })
                .collect(),
        };
        let at = snapshot.items.len() - 2;
        snapshot.items[at].body = plan(0);
        let mut item = snapshot.items[at].clone();
        let mut rt = window(|s| {
            connected(s);
            s.apply(shell(100));
            s.select("t1".into());
            s.apply(update);
        });
        rt.set_viewport(NARROW, 2.);
        rt.frame(0.);
        rests(&mut rt, "active goal");
        assert!(rt.find("thread-goal").is_some());
        let mut frames = Vec::with_capacity(120);
        for step in 1..=120 {
            let done = step % 5;
            item.body = plan(done);
            let change = motion::event(
                Topic::Thread(item.thread.clone()),
                100 + step,
                Event::ItemUpserted { item: item.clone() },
            );
            let start = Instant::now();
            rt.update(move |s, tx| motion::apply(s, change, tx));
            rt.frame(FRAME);
            frames.push(start.elapsed());
            if step <= 5 || step == 120 {
                let label = format!("Active goal · {done} of 4 steps");
                assert!(rt.elements().iter().any(|e| e.text.as_ref() == Some(&label)));
            }
        }
        *run = emit_spread("composer.goal.progress", TURNS, &mut frames).1;
        rests(&mut rt, "goal progress");
    }
    runs.sort();
    assert!(runs[1] < Duration::from_millis(8), "goal progress {runs:?}");
}

/// Only a pending subscription and a real continuation have live indicators.
/// Waiting for the next allowance should cost no frames.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::thread::recovery_ -- --nocapture --test-threads=1"
)]
fn recovery_actions_rest_after_loading_or_continuing() {
    let _alone = budget_alone();
    for (name, key) in [
        ("state-thread-unreachable", "retry-load"),
        ("state-thread-missing", "back-to-threads"),
        ("state-no-threads", "first-thread"),
        ("state-stopped", "recover-e1"),
        ("state-unauthorized", "recover-e1"),
        ("state-limited", "resume-at-reset"),
        ("state-limited-unknown", "recover-e1"),
        ("state-resuming", "resume-at-reset"),
        ("state-sign-in-required", "recover-e1"),
        ("state-error-details", "error-message-e1"),
        ("state-model-empty", "model-search-empty"),
        ("state-model-none", "model-providers-empty"),
    ] {
        page_budget(name, key, Activity::Still);
    }
    page_budget("state-thread-loading", "transcript-empty", Activity::Loading);
    page_budget("state-resume-started", "live-resuming", Activity::Resuming);
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::thread::composer_queue -- --nocapture --test-threads=1"
)]
fn composer_queue_and_delivery_rest_until_the_next_update() {
    use ftll_client::Topic;
    use ftll_protocol::Event;
    use ftll_ui::motion;

    let _alone = budget_alone();
    for (name, key) in [
        ("composer-queue-paused", "queued-error-q2"),
        ("composer-undelivered", "undelivered-u1"),
        ("composer-limits", "usage-limit"),
        ("composer-limits-resuming", "resume-at-reset"),
    ] {
        page_budget(name, key, Activity::Still);
    }
    page_budget("composer-queue-returned", "queue-next", Activity::Thread);

    let mut runs = [Duration::ZERO; 3];
    for run in &mut runs {
        let mut rt = window(ftll_ui::composer::scenes::queue);
        rt.frame(0.);
        let draft = rt.state.composer.draft.text.clone();
        let view = rt.state.thread().unwrap();
        let seq = view.seq.0;
        let reply = view.items.last().unwrap();
        let thread = reply.thread.clone();
        let item = reply.id.clone();
        let mut frames = Vec::with_capacity(120);
        for step in 1..=120 {
            let change = motion::event(
                Topic::Thread(thread.clone()),
                seq + step,
                Event::ItemTextAppended {
                    thread: thread.clone(),
                    item: item.clone(),
                    text: format!(" Batch {step}."),
                },
            );
            let start = Instant::now();
            rt.update(move |s, tx| motion::apply(s, change, tx));
            rt.frame(FRAME);
            frames.push(start.elapsed());
            if step == 1 || step == 120 {
                let tail = format!("Batch {step}.");
                assert!(
                    rt.elements().iter().any(|e| !e.exiting
                        && e.visible[3] > 0.
                        && e.text.as_ref().is_some_and(|t| t.ends_with(&tail))),
                    "missing {tail}"
                );
                assert!(rt.find("queued-down-q1").is_some() && rt.find("queued-up-q2").is_some());
                assert_eq!(rt.state.composer.draft.text, draft);
            }
        }
        *run = emit_spread("composer.queue.stream", 2, &mut frames).1;
        super::finish_thread(&mut rt);
        rests(&mut rt, "queue after streaming");
        assert_eq!(rt.state.thread().unwrap().queue.len(), 2);
        assert!(rt.find("queue-next").is_some());
    }
    runs.sort();
    assert!(runs[1] < Duration::from_millis(8), "queue stream {runs:?}");
}
