//! The transcript driven through Rune's `Runtime`: presses, keys and streaming, the paths users take.

use std::time::Instant;

use ftll_client::{Topic, Update};
use ftll_protocol::{Event, EventRecord, ItemStatus, Seq, StreamItem, TurnItem, TurnItemBody};
use rune::{Env, Key, KeyEvent, Mods, Runtime, TextEdit};

use super::scenes;
use super::{Intent, ToolVisibility};
use crate::app::State;
use crate::view;

/// One frame at 60 Hz: `Runtime::frame` takes the time step, not the clock.
const FRAME: f64 = 1.0 / 60.0;

fn runtime(scene: fn(&mut State)) -> Runtime<State> {
    let mut state = State::default();
    scene(&mut state);
    runtime_with(state)
}

fn runtime_with(state: State) -> Runtime<State> {
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1180.0, 760.0), env);
    rt.on_key = Some(crate::app::on_key);
    rt.poll = Some(super::poll);
    rt.frame(0.0);
    rt
}

fn step(rt: &mut Runtime<State>) {
    rt.frame(FRAME);
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    step(rt);
}

/// Picks a tool visibility from the bar's filter menu.
fn pick_tools(rt: &mut Runtime<State>, key: &str) {
    press(rt, "tool-visibility");
    press(rt, key);
}

fn event(seq: u64, event: Event) -> Update {
    Update::Stream {
        topic: Topic::Thread("t-stream".into()),
        item: StreamItem::Event(EventRecord {
            seq: Seq(seq),
            at: 0,
            event,
        }),
    }
}

#[test]
fn a_tool_call_expands_to_its_output_and_a_long_group_unfolds() {
    let mut rt = runtime(scenes::tools_folded);
    assert!(rt.find("line-t1").is_none(), "the oldest calls are folded");
    press(&mut rt, "fold-tools-t1");
    press(&mut rt, "line-t2");
    assert!(rt.find("item-t2").is_some());
    let shown = rt.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|t| t.contains("Line 2:     println!"))
    });
    assert!(shown, "the grep's output shows once expanded");
}

#[test]
fn visibility_modes_hide_successful_then_all_tool_calls() {
    let mut rt = runtime(scenes::tools_folded);
    pick_tools(&mut rt, "tools-HideSuccessful");
    assert_eq!(
        rt.state.transcript.timeline.mode(),
        ToolVisibility::HideSuccessful
    );
    assert!(rt.find("line-t5").is_some(), "the failed read stays");
    assert!(rt.find("line-t6").is_none(), "a successful command hides");
    pick_tools(&mut rt, "tools-None");
    assert!(rt.find("line-t5").is_none());
    assert!(rt.find("item-a1").is_some(), "the reply stays");
    pick_tools(&mut rt, "tools-All");
    assert!(rt.find("line-t7").is_some());
}

#[test]
fn reasoning_folds_and_unfolds() {
    // Both reasoning summaries stay in view while the first one expands.
    let mut rt = scroll_window(scenes::reasoning, (1180., 1120.));
    assert!(
        rt.find("thinking-tail").is_some(),
        "streaming reasoning shows its last lines"
    );
    assert!(!rt.state.transcript.is_expanded("reasoning-r1a"));
    press(&mut rt, "reasoning-toggle-r1a");
    assert!(rt.state.transcript.is_expanded("reasoning-r1a"));
    press(&mut rt, "reasoning-toggle-r1a");
    assert!(!rt.state.transcript.is_expanded("reasoning-r1a"));
}

#[test]
fn a_subagent_card_opens_to_its_child_session_s_work() {
    let mut rt = runtime(scenes::subagent);
    let open = &rt.state.thread().unwrap().thread;
    assert_eq!(rt.state.selected.as_ref(), Some(&open.id));
    assert_eq!(rt.state.store.shell.thread(&open.id), Some(open));
    assert!(rt.find(&format!("thread-{}", open.id)).is_some());
    assert!(
        rt.find("line-c1").is_some(),
        "the open card shows the child's read"
    );
    assert!(rt.find("line-c3").is_none(), "the closed card hides its work");
    press(&mut rt, "subagent-header-s2");
    assert!(rt.find("line-c3").is_some());
    assert!(rt.find("todo-2").is_some(), "the plan is drawn");
}

#[test]
fn open_diff_raises_an_intent_and_a_file_link_opens_the_changed_file() {
    let mut rt = runtime(scenes::diff);
    press(&mut rt, "open-diff-f1-0");
    assert_eq!(
        rt.state.transcript.intents,
        [Intent::OpenDiff {
            item: "f1".into(),
            path: "src/main.rs".into()
        }]
    );
    assert!(rt.find("toast").is_some());

    rt.update(|s, tx| s.open_link("ftll-file:src/main.rs:4", tx));
    step(&mut rt);
    assert!(
        matches!(&rt.state.transcript.intents[1], Intent::OpenFile(file) if file.path == "src/main.rs" && file.line == Some(4))
    );
    assert_eq!(
        rt.state.transcript.toast.as_deref(),
        Some("Changed in this thread: src/main.rs:4")
    );
    assert!(rt.state.transcript.is_expanded("diff-f1-0"));

    rt.update(|s, tx| s.open_link("crates/elsewhere/lib.rs", tx));
    step(&mut rt);
    assert_eq!(
        rt.state.transcript.toast.as_deref(),
        Some("Copied crates/elsewhere/lib.rs")
    );
    assert!(rt.take_copy_request().is_some(), "the path went to the clipboard");
}

#[test]
fn mod_f_opens_find_return_searches_and_escape_closes_it() {
    let mut rt = runtime(scenes::markdown);
    rt.key(KeyEvent {
        key: Key::Command('f'),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    step(&mut rt);
    assert!(rt.find("find-bar").is_some());
    if let Some(find) = &mut rt.state.transcript.find {
        find.query = TextEdit::new("COALESCE");
    }
    step(&mut rt);
    press(&mut rt, "find-next");
    let find = rt.state.transcript.find.as_ref().unwrap();
    assert_eq!(
        find.hits,
        [ftll_protocol::TurnItemId::from("a1")],
        "the reply mentions it; the question doesn't"
    );
    rt.settle_all();
    step(&mut rt);
    let marked = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("find-current"))
        .unwrap();
    let paragraph = marked.path.split_once("#mark-").unwrap().0;
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    step(&mut rt);
    assert!(rt.find("find-bar").is_none());
    // The highlight belongs to the text. Escape clears it in the same frame
    // without replacing or fading the paragraph underneath.
    let elements = rt.elements();
    assert!(elements.iter().all(|e| e.key.as_deref() != Some("find-current")));
    assert!(
        elements
            .iter()
            .any(|e| e.path == paragraph && e.opacity == 1. && !e.exiting)
    );
}

#[test]
fn a_thumbnail_opens_full_size_and_escape_closes_it() {
    let mut rt = runtime(scenes::images);
    press(&mut rt, "thumb-i1-0");
    assert!(
        rt.find("zoomed-image").is_some(),
        "the decoded image shows full size"
    );
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    step(&mut rt);
    assert!(rt.find("image-zoom").is_none());
}

fn scroll_window(scene: fn(&mut State), size: (f32, f32)) -> Runtime<State> {
    // The window requires a cause for motion. Runtime::new alone would animate
    // even an unsolicited scroll observer report.
    let mut rt = crate::window_app(size)
        .init(move || {
            let mut state = State::default();
            scene(&mut state);
            state
        })
        .headless_runtime(size, Env::default());
    rt.frame(0.);
    for _ in 0..20 {
        step(&mut rt);
    }
    rt
}

#[test]
fn scrolled_up_offers_jump_to_latest() {
    let mut rt = scroll_window(scenes::stress, (1180., 760.));
    assert!(
        rt.find("jump-latest").is_none(),
        "a new thread opens at the latest"
    );
    let viewport = rt.presented("transcript").unwrap().0;
    let mut first = None;
    rt.wheel(900.0, 300.0, 340.0);
    for frame in 0..40 {
        // Reverse before the entrance settles, then interrupt the exit too.
        // Wheel over the pinned row, just outside the button.
        match frame {
            6 => {
                let [_, y, _, height] = rt.presented("jump-backing").unwrap().0;
                rt.wheel(930., y + height * 0.5, -700.);
            }
            12 => rt.wheel(900., 300., 340.),
            _ => {}
        }
        step(&mut rt);
        if frame == 11 {
            assert!(rt.state.transcript.at_bottom);
        }
        assert_eq!(rt.presented("transcript").unwrap().0, viewport);
        if let Some((rect, opacity)) = rt.presented("jump-backing") {
            assert_eq!(opacity, 1.0);
            first.get_or_insert(rect[1]);
        }
    }
    let [x, settled, ..] = rt.presented("jump-backing").unwrap().0;
    assert!(first.unwrap() > settled, "Jump to latest lifts off the composer");
    assert!(!rt.state.transcript.at_bottom);
    rt.click("jump-latest");
    for _ in 0..30 {
        step(&mut rt);
        if let Some((rect, _)) = rt.presented("jump-backing") {
            assert!((rect[0] - x).abs() < 0.5, "the backing stays centred on exit");
        }
    }
    assert!(rt.find("jump-latest").is_none());
    assert!(rt.state.transcript.at_bottom);
}

#[test]
fn reading_older_code_frosts_only_the_controls_and_keeps_attachment_labels_solid() {
    use ftll_design::theme::{Theme, blur, glass};

    let mut rt = scroll_window(scenes::stress, (1180., 760.));
    rt.wheel(700., 350., 335.);
    for _ in 0..40 {
        step(&mut rt);
    }
    for dark in [true, false] {
        rt.set_system_dark(dark);
        for solid in [false, true, false] {
            rt.set_system_reduced_transparency(solid);
            rt.frame(0.);
            rt.settle_all();
            let els = rt.elements();
            let find = |key: &str| {
                els.iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap_or_else(|| panic!("missing {key} dark={dark} solid={solid}"))
            };
            let jump = find("jump-backing");
            let card = find("composer");
            assert_eq!(find("composer-toolbar").fill.a, 1.);
            if solid {
                assert_eq!(jump.fill.a, 1.);
                assert_eq!(card.fill.a, 1.);
                assert!(els.iter().all(|e| e.backdrop_blur == 0.));
            } else {
                let strip = find("composer-frost");
                let th = Theme::new(dark);
                let problems = ftll_design::audit::render::lint(&th, &els, (1180., 760.), false);
                assert!(problems.is_empty(), "{problems:?}");
                for control in [strip, jump] {
                    assert_eq!(control.backdrop_blur, blur::SCROLL);
                    assert_eq!(control.fill, glass::scroll_tint(&th));
                }
                let [_, top, _, h] = find("transcript").rect;
                assert!((top + h - card.rect[1] - glass::OVERLAP).abs() < 1.);
                assert_eq!(strip.rect[3], glass::OVERLAP);
            }
        }
    }
    rt.update(|s, tx| {
        tx.animated();
        s.composer.attachments.push(crate::composer::Pending::bytes(
            1,
            "screen.png".into(),
            "image/png".into(),
            vec![0; 128],
        ));
    });
    rt.frame(1. / 120.);
    assert!(rt.find("attachment-1").is_some());
    assert!(rt.presented("composer-frost").is_none());
    assert!(rt.find("jump-latest").is_some());

    // A sent image under either control has no predictable contrast.
    let mut rt = scroll_window(scenes::sent_images, (970., 380.));
    rt.wheel(650., 175., 180.);
    for _ in 0..40 {
        step(&mut rt);
    }
    assert!(rt.find("jump-latest").is_some());
    assert!(rt.elements().iter().all(|e| e.backdrop_blur == 0.));
}

/// An exit still draws until Rune drops it. Inspect the first frame over a
/// picture, before settling, with and without the window's input policy.
#[test]
fn scrolling_onto_a_picture_removes_both_blurs_on_the_first_frame() {
    fn replies(s: &mut State) {
        s.appearance.look = crate::APP_LOOK;
        let mut script = scenes::Script::default();
        for n in 0..5 {
            script.run(&format!("r{n}"), ftll_protocol::RunStatus::Completed);
            script.item(
                &format!("u{n}"),
                ItemStatus::Completed,
                scenes::user("Check this layout"),
            );
            if n == 2 {
                script.item(
                    "chart",
                    ItemStatus::Completed,
                    crate::visual::scenes::visual(crate::visual::scenes::bar_chart()),
                );
            }
            script.item(
                &format!("a{n}"),
                ItemStatus::Completed,
                scenes::reply(scenes::MARKDOWN),
            );
        }
        script.apply(s, "Layout");
    }
    for mut rt in [runtime(replies), scroll_window(replies, (1180., 760.))] {
        rt.poll = Some(crate::app::poll);
        rt.wheel(700., 350., 335.);
        for _ in 0..40 {
            step(&mut rt);
        }
        assert!(rt.presented("composer-frost").is_some());
        let mut crossed = false;
        for _ in 0..50 {
            rt.wheel(700., 350., 120.);
            rt.frame(1. / 120.);
            if rt.state.transcript.media_at_foot {
                assert!(rt.presented("composer-frost").is_none());
                assert!(rt.elements().iter().all(|e| e.backdrop_blur == 0.));
                crossed = true;
            } else if crossed {
                assert!(rt.presented("composer-frost").is_some());
                break;
            }
        }
        assert!(crossed && !rt.state.transcript.media_at_foot);
    }
}

#[test]
fn streamed_command_output_grows_the_running_command() {
    let mut rt = runtime(scenes::tools);
    assert!(rt.find("nested-0").is_some() && rt.find("nested-1").is_some());
    assert!(!text_shown(&rt, "completed"), "nested calls use status marks");
    rt.update(|s, _| {
        s.apply(event(
            101,
            Event::ItemTextAppended {
                thread: "t-stream".into(),
                item: "t7".into(),
                text: "\ntest thread::find ... ok".into(),
            },
        ))
    });
    step(&mut rt);
    let tail = rt.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|t| t.ends_with("thread::find ... ok"))
    });
    assert!(tail, "the live tail shows the new line");
}

#[test]
fn two_thousand_items_scroll_and_stream_without_rebuilding_the_timeline() {
    scroll_and_stream_two_thousand_items(false);
}

fn scroll_and_stream_two_thousand_items(timed: bool) -> (Vec<f64>, Vec<f64>) {
    let mut rt = runtime(scenes::stress);
    assert_eq!(rt.state.thread().unwrap().items.len(), 2_000);
    let mounted = mounted_items(&rt);
    assert!(
        mounted < 200,
        "only the rows near the viewport are built, not 2,000 ({mounted})"
    );

    let mut scroll = Vec::new();
    for n in 0..120 {
        let dy = if n < 60 { 240.0 } else { -240.0 };
        rt.wheel(900.0, 300.0, dy);
        let started = timed.then(Instant::now);
        rt.frame(FRAME);
        if let Some(started) = started {
            scroll.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        if n == 59 {
            assert!(!rt.state.transcript.at_bottom, "the wheel moved off the bottom");
        }
    }

    rt.update(|s, _| {
        s.apply(event(
            101,
            Event::ItemUpserted {
                item: TurnItem {
                    id: "live".into(),
                    thread: "t-stream".into(),
                    run: Some("r249".into()),
                    ordinal: 2_000,
                    status: ItemStatus::Running,
                    body: TurnItemBody::AssistantMessage {
                        text: scenes::MARKDOWN.into(),
                        streaming: true,
                    },
                    parent: None,
                    started_at: None,
                    ended_at: None,
                },
            },
        ))
    });
    rt.state.transcript.at_bottom = true;
    rt.update(|_, tx| tx.scroll_to_bottom("transcript"));
    for _ in 0..30 {
        step(&mut rt);
    }
    let rebuilds = rt.state.transcript.timeline.rebuilds;
    let mut stream = Vec::new();
    for n in 0..120u64 {
        let started = timed.then(Instant::now);
        let delta = event(
            102 + n,
            Event::ItemTextAppended {
                thread: "t-stream".into(),
                item: "live".into(),
                text: format!(" word{n}"),
            },
        );
        rt.update(move |s, _| s.apply(delta));
        rt.frame(FRAME);
        if let Some(started) = started {
            stream.push(started.elapsed().as_secs_f64() * 1000.0);
        }
    }
    assert_eq!(
        rt.state.transcript.timeline.rebuilds, rebuilds,
        "deltas never rebuild the rows"
    );
    let drawn = rt
        .elements()
        .iter()
        .any(|e| e.text.as_deref().is_some_and(|t| t.contains("word119")));
    assert!(drawn, "the last delta is on screen");
    (scroll, stream)
}

/// Layout, build and paint preparation for a 2,000-item transcript.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --lib thread::tests::two_thousand_items_scroll_and_stream_within_the_frame_budget -- --exact --nocapture"
)]
fn two_thousand_items_scroll_and_stream_within_the_frame_budget() {
    const BUDGET_MS: f64 = 4.0;
    let (mut scroll, mut stream) = scroll_and_stream_two_thousand_items(true);
    let report = |name: &str, samples: &mut [f64]| {
        samples.sort_by(f64::total_cmp);
        let p50 = samples[samples.len() / 2];
        let p95 = samples[samples.len() * 95 / 100];
        let p99 = samples[samples.len() * 99 / 100];
        let max = samples[samples.len() - 1];
        println!(
            "{name}: p50 {p50:.3} ms, p95 {p95:.3} ms, p99 {p99:.3} ms, max {max:.3} ms over {} frames",
            samples.len()
        );
        p95
    };
    let scroll_p95 = report("scroll", &mut scroll);
    let stream_p95 = report("stream", &mut stream);
    assert!(
        scroll_p95 < BUDGET_MS,
        "scrolling p95 {scroll_p95:.3} ms is over {BUDGET_MS} ms"
    );
    assert!(
        stream_p95 < BUDGET_MS,
        "streaming p95 {stream_p95:.3} ms is over {BUDGET_MS} ms"
    );
}

#[test]
fn every_item_of_a_real_opencode_run_draws_as_its_kind() {
    let rt = runtime(scenes::real_run);
    assert_every_item_draws(&rt);
    let texts: Vec<String> = rt.elements().iter().filter_map(|e| e.text.clone()).collect();
    for expected in ["Ran", "ls -la", "Read", "Thought", "edition = \"2024\""] {
        assert!(
            texts.iter().any(|t| t.contains(expected)),
            "{expected} is on screen"
        );
    }
    assert!(
        texts.iter().any(|t| t.contains(" in · ") && t.contains(" out")),
        "the turn's usage shows"
    );
}

/// The snapshot `scripts/e2e-transcript.sh` just wrote (`FTLL_E2E_SNAPSHOT`), drawn item by item.
#[test]
#[ignore = "reads the snapshot a real OpenCode run wrote; run by scripts/e2e-transcript.sh"]
fn the_fresh_e2e_run_draws_every_item() {
    let path = std::env::var("FTLL_E2E_SNAPSHOT").expect("FTLL_E2E_SNAPSHOT names the run's snapshot");
    let json = std::fs::read_to_string(&path).expect("the e2e run wrote its snapshot");
    let snapshot = serde_json::from_str(&json).expect("a thread snapshot");
    let mut state = State::default();
    scenes::open_snapshot(&mut state, snapshot);
    // A finished run folds its work behind its head; open it, as `real_run` does.
    scenes::open_turns(&mut state);
    let mut rt = runtime_with(state);
    for _ in 0..10 {
        step(&mut rt);
    }
    assert_every_item_draws(&rt);
    println!(
        "drew all {} items of {path}",
        rt.state.thread().unwrap().items.len()
    );
}

/// Every item but usage has its own element, so none fell back to a generic drawing. Approvals
/// and questions draw as their cards.
fn assert_every_item_draws(rt: &Runtime<State>) {
    let view = rt.state.thread().unwrap();
    for item in &view.items {
        let key = match &item.body {
            TurnItemBody::Usage { .. } => continue,
            TurnItemBody::ApprovalRequest { approval, .. } => format!("approval-{approval}"),
            TurnItemBody::UserInputRequest { request, .. } => format!("questions-{request}"),
            _ => format!("item-{}", item.id),
        };
        // Motion (A1): an answered card is its own form, `<key>.settled`.
        let drawn = rt.find(&key).is_some() || rt.find(&format!("{key}.settled")).is_some();
        assert!(drawn, "{:?} is drawn", item.body);
    }
}

fn apply(s: &mut State, seq: u64, event_: Event) {
    s.apply(event(seq, event_));
}

/// Review item 11: a row growing above the viewport leaves what the reader sees where it was. It
/// held only at some offsets (S2-BACKLOG): the space under each row was part of its box, so a row
/// whose words were all above the view still counted as on screen. Every phase of a row's pitch,
/// at several heights.
#[test]
fn a_row_growing_above_the_viewport_keeps_the_reader_in_place() {
    for height in [700.0, 737.0, 760.0, 851.0] {
        for phase in (0..38).step_by(6) {
            reader_stays_put(height, 1500.0 + phase as f32);
        }
    }
}

fn reader_stays_put(height: f32, offset: f32) {
    let mut state = State::default();
    let mut script = scenes::Script::default();
    script.run("r", ftll_protocol::RunStatus::Running);
    for n in 0..100 {
        script.item(
            &format!("a{n}"),
            ItemStatus::Running,
            TurnItemBody::AssistantMessage {
                text: format!("Reply {n}."),
                streaming: true,
            },
        );
    }
    script.apply(&mut state, "anchor");
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1180.0, height), env);
    rt.frame(0.0);
    rt.settle_all();
    rt.update(move |_, tx| tx.scroll_to_y("transcript", offset));
    for _ in 0..10 {
        step(&mut rt);
    }
    rt.settle_all();
    step(&mut rt);
    let rows = |rt: &Runtime<State>| {
        let mut rows: Vec<_> = rt
            .elements()
            .into_iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("item-a")))
            .map(|e| (e.key.unwrap(), e.rect[1], e.rect[1] + e.rect[3]))
            .collect();
        rows.sort_by(|a, b| a.1.total_cmp(&b.1));
        rows
    };
    let top = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("transcript"))
        .unwrap()
        .rect[1];
    let before = rows(&rt);
    // The reader's row: the first that starts in the view. The one that grows: the last whose
    // words end above it.
    let (key, y, _) = before.iter().find(|r| r.1 >= top).cloned().unwrap();
    let first_seen = &before.iter().find(|r| r.2 >= top).unwrap().0;
    let n: usize = first_seen.strip_prefix("item-a").unwrap().parse().unwrap();
    let above = format!("a{}", n - 1);
    rt.update(move |s, _| {
        apply(
            s,
            101,
            Event::ItemTextAppended {
                thread: "t-stream".into(),
                item: above.as_str().into(),
                text: "\n\nAdded paragraph.\n\nAnother paragraph.".into(),
            },
        )
    });
    for _ in 0..150 {
        step(&mut rt);
    }
    rt.settle_all();
    step(&mut rt);
    let after = rows(&rt).into_iter().find(|r| r.0 == key).unwrap().1;
    assert!(
        (after - y).abs() < 2.0,
        "{height} pt tall at {offset}: {key} moved from {y:.1} to {after:.1}"
    );
}

fn mounted_items(rt: &Runtime<State>) -> usize {
    rt.elements()
        .iter()
        .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("item-")))
        .count()
}

/// Review item 13: opening 2,000 tool calls mounts only the rows near the viewport.
#[test]
fn opening_two_thousand_tool_calls_mounts_only_what_is_on_screen() {
    let mut state = State::default();
    let mut script = scenes::Script::default();
    script.run("r", ftll_protocol::RunStatus::Completed);
    for n in 0..2000 {
        script.item(
            &format!("tool{n}"),
            ItemStatus::Completed,
            scenes::tool(
                "read",
                serde_json::json!({"path": format!("src/file{n}.rs")}),
                "contents",
            ),
        );
    }
    script.apply(&mut state, "many tools");
    let mut rt = runtime_with(state);
    let started = Instant::now();
    press(&mut rt, "fold-tools-tool0");
    let took = started.elapsed().as_secs_f64() * 1000.0;
    for _ in 0..10 {
        step(&mut rt);
    }
    let mounted = mounted_items(&rt);
    println!(
        "opening 2,000 calls: {took:.3} ms; {mounted} mounted, {} elements",
        rt.elements().len()
    );
    let viewport = rect_of(&rt, "transcript");
    let line = rect_of(&rt, "line-tool1999");
    assert!(inside(line, viewport), "the latest call is on screen");
    let screen = (viewport[3] / line[3]).ceil() as usize;
    assert!(
        mounted <= 2 * screen,
        "{mounted} calls mounted for {screen} visible lines"
    );
}

/// Review item 13, for subagents: an open card's work is rows too.
#[test]
fn an_open_card_with_two_thousand_steps_mounts_only_what_is_on_screen() {
    let mut state = State::default();
    let mut script = scenes::Script::default();
    script.run("r", ftll_protocol::RunStatus::Running).item(
        "card",
        ItemStatus::Running,
        TurnItemBody::Subagent {
            session: "child".into(),
            agent: "explore".into(),
            description: "Look everywhere".into(),
            prompt: "go".into(),
            result: None,
        },
    );
    for n in 0..2000 {
        script.child(
            &format!("step{n}"),
            Some("card"),
            ItemStatus::Completed,
            TurnItemBody::AssistantMessage {
                text: format!("Step {n}."),
                streaming: false,
            },
        );
    }
    script.apply(&mut state, "busy subagent");
    let mut rt = runtime_with(state);
    press(&mut rt, "subagent-header-card");
    for _ in 0..10 {
        step(&mut rt);
    }
    let mounted = mounted_items(&rt);
    assert!(mounted < 200, "{mounted} steps mounted");
}

/// Review item 7: a delta deep inside open cards redraws the visible step.
#[test]
fn a_grandchild_delta_redraws_inside_open_cards() {
    let card = |id: &str| TurnItemBody::Subagent {
        session: id.into(),
        agent: "test".into(),
        description: "review".into(),
        prompt: "read".into(),
        result: None,
    };
    let mut state = State::default();
    scenes::Script::default()
        .run("r", ftll_protocol::RunStatus::Running)
        .item("parent", ItemStatus::Running, card("p"))
        .child("child", Some("parent"), ItemStatus::Running, card("c"))
        .child(
            "grandchild",
            Some("child"),
            ItemStatus::Running,
            TurnItemBody::AssistantMessage {
                text: "Before".into(),
                streaming: true,
            },
        )
        .apply(&mut state, "nested");
    state.toggle("subagent-parent");
    state.toggle("subagent-child");
    let mut rt = runtime_with(state);
    rt.update(|s, _| {
        apply(
            s,
            101,
            Event::ItemTextAppended {
                thread: "t-stream".into(),
                item: "grandchild".into(),
                text: " after".into(),
            },
        )
    });
    step(&mut rt);
    let shown = rt
        .elements()
        .iter()
        .any(|e| e.text.as_deref().is_some_and(|t| t.contains("Before after")));
    assert!(shown, "the visible step shows the delta");
}

/// Review item 6: an expanded call's whole output is reachable, and Copy takes all of it.
#[test]
fn an_expanded_call_shows_its_whole_output_and_copies_it() {
    let output: String = (0..50).map(|n| format!("line {n}\n")).collect();
    let mut state = State::default();
    scenes::Script::default()
        .run("r", ftll_protocol::RunStatus::Completed)
        .item(
            "t",
            ItemStatus::Completed,
            scenes::command("test", &output, Some(0)),
        )
        .apply(&mut state, "output");
    let mut rt = runtime_with(state);
    press(&mut rt, "line-t");
    let shown = rt
        .elements()
        .iter()
        .any(|e| e.text.as_deref().is_some_and(|t| t.contains("line 49")));
    assert!(shown, "the output's last line is there to scroll to");
    press(&mut rt, "copy-output");
    let copied = rt.take_copy_request().expect("Copy output wrote the clipboard");
    assert_eq!(copied.content().text(), output);
}

/// Six different 8x8 PNGs as `data:` URIs.
const PNGS: [&str; 6] = [
    "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAEElEQVR42mNgSDmBHQ0tCQAce0sB+pu5AgAAAABJRU5ErkJggg==",
    "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAEUlEQVR42mPQSFmFFTEMLQkAKApNgbWocv4AAAAASUVORK5CYII=",
    "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAEUlEQVR42mMISOnBihiGlgQAM5lQARiKND8AAAAASUVORK5CYII=",
    "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAEUlEQVR42mOoSMnDihiGlgQAPyhSgUcECwEAAAAASUVORK5CYII=",
    "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAEUlEQVR42mNYkBKAFTEMLQkASrdVAfXNtC8AAAAASUVORK5CYII=",
    "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAEUlEQVR42mM4kWKEFTEMLQkAVkZXgUFSAJcAAAAASUVORK5CYII=",
];

fn image_tool(id: &str, uri: &str) -> TurnItemBody {
    TurnItemBody::Tool {
        name: "read".into(),
        input: serde_json::json!({"path": format!("{id}.png")}),
        output: Some("Image read successfully".into()),
        images: vec![ftll_protocol::ImagePart {
            mime: "image/png".into(),
            uri: uri.into(),
            name: Some(format!("{id} thumbnail")),
            size: None,
        }],
        metadata: serde_json::Value::Null,
    }
}

fn with_cache(state: &mut State) {
    state
        .transcript
        .set_image_cache(rune::ImageCache::new(std::sync::Arc::new(|| {})));
}

fn shows_text(rt: &Runtime<State>, wanted: &str) -> bool {
    rt.elements().iter().any(|e| e.text.as_deref() == Some(wanted))
}

/// Review item 8: a thumbnail drawn before its decode finished redraws once it has.
#[test]
fn a_thumbnail_redraws_when_its_decode_finishes() {
    let mut state = State::default();
    with_cache(&mut state);
    scenes::Script::default()
        .run("r", ftll_protocol::RunStatus::Completed)
        .item("u", ItemStatus::Completed, scenes::user("Show me the picture"))
        .apply(&mut state, "images");
    // Decodes wait until released: the first frame comes before this one finishes, however fast
    // the decoder is or slow the frame.
    state.transcript.images.hold();
    let mut rt = runtime_with(state);
    rt.update(|s, _| {
        apply(
            s,
            101,
            Event::ItemUpserted {
                item: TurnItem {
                    id: "img".into(),
                    thread: "t-stream".into(),
                    run: Some("r".into()),
                    ordinal: 1,
                    status: ItemStatus::Completed,
                    body: image_tool("pic", PNGS[0]),
                    parent: None,
                    started_at: None,
                    ended_at: None,
                },
            },
        )
    });
    step(&mut rt);
    assert!(
        shows_text(&rt, "pic thumbnail"),
        "the first frame draws before the decode is done"
    );
    rt.state.transcript.images.release();
    rt.state.transcript.images.wait();
    assert!(rt.state.transcript.images.poll(), "poll says a decode finished");
    rt.update(|_, _| {});
    step(&mut rt);
    assert!(
        !shows_text(&rt, "pic thumbnail"),
        "the placeholder gave way to the image"
    );
}

/// Review item 12: images decode only when their row is drawn, and at most a budget's worth stay.
#[test]
fn images_decode_only_when_drawn_and_within_a_budget() {
    let mut state = State::default();
    with_cache(&mut state);
    let mut script = scenes::Script::default();
    script.run("r", ftll_protocol::RunStatus::Completed);
    for (n, uri) in PNGS.iter().enumerate() {
        script.item(
            &format!("img{n}"),
            ItemStatus::Completed,
            image_tool(&format!("pic{n}"), uri),
        );
    }
    script.apply(&mut state, "images");
    state.set_tool_visibility(ToolVisibility::None);
    let mut rt = runtime_with(state);
    for _ in 0..5 {
        step(&mut rt);
    }
    assert_eq!(
        rt.state.transcript.images.thumbnails(),
        0,
        "hidden images decode nothing"
    );

    rt.state.transcript.images.set_budget(2 * 8 * 8 * 4);
    rt.update(|s, _| s.set_tool_visibility(ToolVisibility::All));
    for _ in 0..5 {
        step(&mut rt);
        rt.state.transcript.images.wait();
        rt.update(|s, _| {
            s.transcript.images.poll();
        });
    }
    let images = &rt.state.transcript.images;
    assert!(
        images.decoded_bytes() <= 2 * 8 * 8 * 4,
        "{} bytes kept",
        images.decoded_bytes()
    );
    assert!(images.thumbnails() < PNGS.len(), "older thumbnails were evicted");
}

/// Types `query` into the find bar the way a user does, then presses Return.
fn find_typed(rt: &mut Runtime<State>, query: &str) {
    rt.click("find-open");
    step(rt);
    rt.click("find-input");
    rt.paste(query);
    step(rt);
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    step(rt);
}

fn hits(rt: &Runtime<State>) -> Vec<String> {
    rt.state
        .transcript
        .find
        .as_ref()
        .map(|f| f.hits.iter().map(|h| h.to_string()).collect())
        .unwrap_or_default()
}

/// Review item 9: text that streams in after a search is found on the next Return.
#[test]
fn return_searches_again_after_the_transcript_changed() {
    let mut state = State::default();
    scenes::Script::default()
        .run("r", ftll_protocol::RunStatus::Running)
        .item(
            "a",
            ItemStatus::Running,
            TurnItemBody::AssistantMessage {
                text: "Hello".into(),
                streaming: true,
            },
        )
        .apply(&mut state, "find");
    let mut rt = runtime_with(state);
    find_typed(&mut rt, "newword");
    assert!(hits(&rt).is_empty());
    rt.update(|s, _| {
        apply(
            s,
            101,
            Event::ItemTextAppended {
                thread: "t-stream".into(),
                item: "a".into(),
                text: " newword".into(),
            },
        )
    });
    step(&mut rt);
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Mods::default(),
    });
    step(&mut rt);
    assert_eq!(hits(&rt), ["a"]);
    rt.click("find-input-clear");
    step(&mut rt);
    assert!(hits(&rt).is_empty() && rt.find("find-input").is_some());
}

/// Review item 10: a hit in a folded run of calls is unfolded and shown.
#[test]
fn find_unfolds_the_run_hiding_a_call() {
    let mut rt = runtime(scenes::tools_folded);
    assert!(rt.find("line-t1").is_none());
    find_typed(&mut rt, "resolver = \"3\"");
    assert_eq!(hits(&rt), ["t1"]);
    for _ in 0..5 {
        step(&mut rt);
    }
    assert!(rt.find("line-t1").is_some(), "the found call is on screen");
}

/// Review item 10: a hit hidden by the visibility mode, or deep in closed cards, is shown.
#[test]
fn find_shows_hits_hidden_by_mode_or_inside_closed_cards() {
    let mut rt = runtime(scenes::tools_folded);
    pick_tools(&mut rt, "tools-None");
    find_typed(&mut rt, "Found 1 matches");
    for _ in 0..5 {
        step(&mut rt);
    }
    assert_eq!(rt.state.transcript.timeline.mode(), ToolVisibility::All);
    assert!(rt.find("line-t2").is_some());

    let mut rt = runtime(scenes::subagent);
    press(&mut rt, "subagent-header-s1");
    assert!(rt.find("line-c1").is_none(), "the card is closed");
    find_typed(&mut rt, "1: # demo");
    for _ in 0..5 {
        step(&mut rt);
    }
    assert!(rt.find("line-c1").is_some(), "the card opened to show its step");
}

/// The composer must never cost the transcript: typing rebuilds no rows.
#[test]
fn typing_in_the_composer_rebuilds_no_transcript_rows() {
    let mut rt = runtime(scenes::stress);
    for _ in 0..5 {
        step(&mut rt);
    }
    rt.click("composer-input");
    step(&mut rt);
    let before = rt.state.transcript.row_builds.get();
    let mut times = Vec::new();
    for c in "the quick brown fox jumps over the lazy dog, twice"
        .chars()
        .take(50)
    {
        let started = Instant::now();
        rt.paste(c.to_string());
        step(&mut rt);
        times.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    assert_eq!(rt.state.composer.draft.text.chars().count(), 50);
    assert_eq!(rt.state.transcript.row_builds.get(), before, "no row was rebuilt");
    times.sort_by(f64::total_cmp);
    println!(
        "keystroke: p50 {:.3} ms, p95 {:.3} ms, p99 {:.3} ms over {} keys",
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        times[times.len() * 99 / 100],
        times.len()
    );
}

/// A file reference outside the thread's project raises no intent.
#[test]
fn a_link_outside_the_project_opens_nothing() {
    let mut rt = runtime(scenes::diff);
    for url in [
        "/etc/passwd",
        "ftll-file:../../secret.rs",
        "file:///Users/someone/.ssh/id_rsa",
    ] {
        let url = url.to_owned();
        rt.update(move |s, tx| s.open_link(&url, tx));
        step(&mut rt);
        assert!(
            rt.state.transcript.intents.is_empty(),
            "{:?}",
            rt.state.transcript.intents
        );
        assert_eq!(
            rt.state.transcript.toast.as_deref(),
            Some("That file is outside this project")
        );
    }
    rt.update(|s, tx| s.open_link("/Users/you/src/ftll/src/main.rs", tx));
    step(&mut rt);
    assert!(
        matches!(&rt.state.transcript.intents[..], [Intent::OpenFile(file)] if file.path == "src/main.rs"),
        "an absolute path in the project becomes relative to it"
    );
}

/// Review M3: a running item that gains (or changes) its parent moves under that card.
#[test]
fn an_item_that_gains_a_parent_moves_into_its_card() {
    let card = TurnItemBody::Subagent {
        session: "child".into(),
        agent: "test".into(),
        description: "review".into(),
        prompt: "read".into(),
        result: None,
    };
    let mut state = State::default();
    scenes::Script::default()
        .run("r", ftll_protocol::RunStatus::Running)
        .item("parent", ItemStatus::Running, card)
        .item(
            "work",
            ItemStatus::Running,
            scenes::command("test", "hello", None),
        )
        .apply(&mut state, "late parent");
    let mut item = state.thread().unwrap().items[1].clone();
    item.parent = Some("parent".into());
    apply(&mut state, 101, Event::ItemUpserted { item });
    let timeline = &state.transcript.timeline;
    assert!(
        !timeline.row_of.contains_key(&1),
        "the work left the top level for its closed card"
    );
    assert_eq!(timeline.children[&"parent".into()], [1]);
}

/// Review M5: an expanded command streaming into ~290 KB of output stays within the frame
/// budget, because only the chunks on screen are laid out.
#[test]
fn expanded_live_output_streams_within_the_frame_budget() {
    const BUDGET_MS: f64 = if cfg!(debug_assertions) { 40.0 } else { 4.0 };
    let output = "test module::test_name ... ok\n".repeat(10_000);
    let mut state = State::default();
    scenes::Script::default()
        .run("r", ftll_protocol::RunStatus::Running)
        .item(
            "cmd",
            ItemStatus::Running,
            scenes::command("cargo test", &output, None),
        )
        .apply(&mut state, "large live output");
    let mut rt = runtime_with(state);
    press(&mut rt, "line-cmd");
    for _ in 0..30 {
        step(&mut rt);
    }
    let mut times = Vec::new();
    for n in 0..60u64 {
        let started = Instant::now();
        rt.update(move |s, _| {
            apply(
                s,
                101 + n,
                Event::ItemTextAppended {
                    thread: "t-stream".into(),
                    item: "cmd".into(),
                    text: format!("test module::test_{n} ... ok\n"),
                },
            )
        });
        rt.frame(FRAME);
        times.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    let shown = rt
        .elements()
        .iter()
        .any(|e| e.text.as_deref().is_some_and(|t| t.ends_with("test_59 ... ok")));
    assert!(shown, "the live end of the output is on screen");
    times.sort_by(f64::total_cmp);
    let (p50, p95) = (times[times.len() / 2], times[times.len() * 95 / 100]);
    println!(
        "expanded output delta: p50 {p50:.3} ms, p95 {p95:.3} ms, p99 {:.3} ms, max {:.3} ms",
        times[times.len() * 99 / 100],
        times[times.len() - 1]
    );
    assert!(p95 < BUDGET_MS, "p95 {p95:.3} ms is over {BUDGET_MS} ms");
}

/// Review M6: the zoomed image's full-resolution decode finishing redraws the overlay once.
#[test]
fn the_zoomed_image_redraws_once_its_full_decode_finishes() {
    let mut state = State::default();
    with_cache(&mut state);
    let images = &mut state.transcript.images;
    images
        .thumbnail(PNGS[0])
        .expect("a thumbnail")
        .wait()
        .expect("it decodes");
    assert!(images.poll());
    assert!(!images.poll(), "nothing new");
    state.transcript.zoom(Some(PNGS[0].into()));
    state.transcript.images.wait();
    assert!(
        state.transcript.images.poll(),
        "the full decode finishing asks for a redraw"
    );
    assert!(!state.transcript.images.poll(), "once");
}

/// Review F1: a thumbnail still on screen outlives an older one that scrolled away.
#[test]
fn a_visible_thumbnail_outlives_an_offscreen_one() {
    let mut state = State::default();
    with_cache(&mut state);
    let images = &mut state.transcript.images;
    let (a, b, c) = (PNGS[0], PNGS[1], PNGS[2]);
    images.thumbnail(a).unwrap().wait().unwrap();
    images.poll();
    let one = images.decoded_bytes();
    images.thumbnail(b).unwrap().wait().unwrap();
    images.poll();
    images.set_budget(one * 2);
    let visible = ftll_protocol::ImagePart {
        mime: "image/png".into(),
        uri: a.into(),
        name: None,
        size: None,
    };
    for _ in 0..20 {
        assert_eq!(
            images.ready(std::slice::from_ref(&visible)),
            1,
            "a memoised row checks readiness"
        );
    }
    images.thumbnail(c).unwrap().wait().unwrap();
    images.poll();
    assert_eq!(
        images.ready(&[visible]),
        1,
        "the visible thumbnail was kept, the offscreen one dropped"
    );
}

fn text_shown(rt: &Runtime<State>, wanted: &str) -> bool {
    rt.elements().iter().any(|e| {
        e.key.as_deref() != Some("find-input") && e.text.as_deref().is_some_and(|t| t.contains(wanted))
    })
}

/// Review M7: a hit in a closed card's prompt opens the card to show it.
#[test]
fn find_opens_the_card_whose_prompt_matched() {
    let mut state = State::default();
    scenes::Script::default()
        .run("r", ftll_protocol::RunStatus::Completed)
        .item(
            "card",
            ItemStatus::Completed,
            TurnItemBody::Subagent {
                session: "child".into(),
                agent: "test".into(),
                description: "review".into(),
                prompt: "unique_prompt_marker".into(),
                result: None,
            },
        )
        .apply(&mut state, "find prompt");
    let mut rt = runtime_with(state);
    find_typed(&mut rt, "unique_prompt_marker");
    assert_eq!(hits(&rt), ["card"]);
    assert!(rt.find("subagent-prompt").is_some(), "the prompt is shown");
}

/// Review M7: a hit beyond a diff's preview opens the whole patch.
#[test]
fn find_opens_the_patch_whose_hidden_line_matched() {
    let mut patch = String::from("@@ -1,20 +1,21 @@\n");
    for n in 0..20 {
        patch.push_str(&format!(" unchanged {n}\n"));
    }
    patch.push_str("+unique_diff_marker\n");
    let mut state = State::default();
    scenes::Script::default()
        .run("r", ftll_protocol::RunStatus::Completed)
        .item(
            "diff",
            ItemStatus::Completed,
            TurnItemBody::FileChange {
                path: "src/a.rs".into(),
                diffs: vec![ftll_protocol::FilePatch {
                    path: "src/a.rs".into(),
                    patch,
                    additions: 1,
                    deletions: 0,
                }],
            },
        )
        .apply(&mut state, "find diff");
    let mut rt = runtime_with(state);
    assert!(
        !text_shown(&rt, "unique_diff_marker"),
        "the line is past the preview"
    );
    find_typed(&mut rt, "unique_diff_marker");
    assert!(
        text_shown(&rt, "unique_diff_marker"),
        "the matching line is shown"
    );
}

/// Review M7: a hit early in a long running command's output scrolls its box to it.
#[test]
fn find_scrolls_long_output_to_an_early_match() {
    let output = format!(
        "unique_old_output_marker\n{}",
        "ordinary output line\n".repeat(14_000)
    );
    let mut state = State::default();
    scenes::Script::default()
        .run("r", ftll_protocol::RunStatus::Running)
        .item("cmd", ItemStatus::Running, scenes::command("test", &output, None))
        .apply(&mut state, "find old output");
    let mut rt = runtime_with(state);
    press(&mut rt, "line-cmd");
    for _ in 0..30 {
        step(&mut rt);
    }
    assert!(
        !text_shown(&rt, "unique_old_output_marker"),
        "a running command shows its end"
    );
    find_typed(&mut rt, "unique_old_output_marker");
    for _ in 0..30 {
        step(&mut rt);
    }
    assert!(
        text_shown(&rt, "unique_old_output_marker"),
        "the early match is scrolled into view"
    );
}

/// Review F2: one huge code line is cut where it is drawn, so its first frame stays short, and
/// Copy still gives all of it.
#[test]
fn a_huge_code_line_draws_quickly_and_copies_whole() {
    const BUDGET_MS: f64 = if cfg!(debug_assertions) { 400.0 } else { 16.0 };
    let line = format!("const text = \"{}\";", "a".repeat(262_144));
    let mut state = State::default();
    scenes::Script::default()
        .run("r", ftll_protocol::RunStatus::Completed)
        .item(
            "a",
            ItemStatus::Completed,
            scenes::reply(&format!("```js\n{line}\n```")),
        )
        .apply(&mut state, "long line");
    // The first runtime in a process pays for fonts and caches once; time the line, not that.
    drop(runtime(scenes::markdown));
    let started = Instant::now();
    let mut rt = runtime_with(state);
    let took = started.elapsed().as_secs_f64() * 1000.0;
    println!("a 256 KiB code line, first frame: {took:.3} ms");
    assert!(text_shown(&rt, "more characters"), "the line is cut where drawn");
    let copy = rt
        .elements()
        .into_iter()
        .find(|e| e.label.as_deref() == Some("Copy code"))
        .expect("the code block's Copy")
        .path;
    rt.click(&copy);
    let copied = rt.take_copy_request().expect("Copy wrote the clipboard");
    assert_eq!(copied.content().text(), line, "Copy gives the whole line");
    assert!(
        took < BUDGET_MS,
        "first frame {took:.3} ms is over {BUDGET_MS} ms"
    );
}

fn output_runtime(output: &str, running: bool) -> Runtime<State> {
    let (run, status, exit) = match running {
        true => (ftll_protocol::RunStatus::Running, ItemStatus::Running, None),
        false => (
            ftll_protocol::RunStatus::Completed,
            ItemStatus::Completed,
            Some(0),
        ),
    };
    let mut state = State::default();
    scenes::Script::default()
        .run("r", run)
        .item("cmd", status, scenes::command("test", output, exit))
        .apply(&mut state, "output");
    let mut rt = runtime_with(state);
    press(&mut rt, "line-cmd");
    for _ in 0..60 {
        step(&mut rt);
    }
    rt
}

fn replace_output(rt: &mut Runtime<State>, output: &str) {
    let mut item = rt.state.thread().unwrap().items[0].clone();
    item.body = scenes::command("test", output, None);
    rt.update(move |s, _| apply(s, 150, Event::ItemUpserted { item }));
    for _ in 0..60 {
        step(rt);
    }
}

/// Re-review 3, item 1: output replaced by text of the same length draws the new text.
#[test]
fn replaced_output_of_the_same_length_draws_the_new_text() {
    let header = "header\n".repeat(10);
    let mut rt = output_runtime(&format!("{header}old result\n"), true);
    assert!(text_shown(&rt, "old result"));
    replace_output(&mut rt, &format!("{header}new result\n"));
    assert!(text_shown(&rt, "new result"));
    assert!(!text_shown(&rt, "old result"));

    let mut rt = output_runtime(&"line\n".repeat(200), true);
    replace_output(&mut rt, "replacement tail\n");
    assert!(text_shown(&rt, "replacement tail"));
    press(&mut rt, "copy-output");
    assert_eq!(
        rt.take_copy_request().unwrap().content().text(),
        "replacement tail\n"
    );
}

/// Review 4, item 6: a full snapshot that replaces an output with text of the same length draws
/// the new text, as an upsert does.
#[test]
fn a_snapshot_replacing_an_output_draws_the_new_text() {
    let header = "header\n".repeat(10);
    let mut rt = output_runtime(&format!("{header}old result\n"), true);
    assert!(text_shown(&rt, "old result"));
    let topic = rt.state.selected.clone().unwrap();
    let view = rt.state.thread().unwrap();
    let mut snapshot = ftll_protocol::ThreadSnapshot {
        seq: view.seq,
        thread: view.thread.clone(),
        runs: view.runs.clone(),
        items: view.items.clone(),
        log: None,
        queue: view.queue.clone(),
        usage: view.usage,
        session_from: view.session_from,
        undelivered: view.undelivered.clone(),
    };
    snapshot.items[0].body = scenes::command("test", &format!("{header}new result\n"), None);
    rt.update(move |s, _| {
        s.apply(Update::Stream {
            topic: Topic::Thread(topic),
            item: StreamItem::Thread(snapshot),
        })
    });
    for _ in 0..60 {
        step(&mut rt);
    }
    assert!(text_shown(&rt, "new result"));
    assert!(!text_shown(&rt, "old result"));
}

/// CRLF and multibyte output copies back byte for byte.
#[test]
fn crlf_output_copies_back_exactly() {
    let output = "é🙂\r\nnext line\r\n".repeat(100);
    let mut rt = output_runtime(&output, false);
    press(&mut rt, "copy-output");
    assert_eq!(rt.take_copy_request().unwrap().content().text(), output);
}

/// Copies the code block at `n` (0-based, in drawing order) of a reply.
fn copy_code_block(rt: &mut Runtime<State>, n: usize) -> String {
    let path = rt
        .elements()
        .into_iter()
        .filter(|e| e.label.as_deref() == Some("Copy code"))
        .nth(n)
        .expect("the code block's Copy")
        .path;
    rt.click(&path);
    rt.take_copy_request()
        .expect("Copy wrote the clipboard")
        .content()
        .text()
        .to_owned()
}

/// Re-review 3, item 2: two cut lines that start alike each copy back as written, in a block
/// that follows a diff fence (which is not a code frame).
#[test]
fn cut_lines_that_start_alike_copy_back_exactly() {
    let prefix = "x".repeat(2000);
    let code = format!("{prefix}first\n{prefix}other");
    let reply = format!("```diff\n-a\n+b\n```\n\n```text\nshort\n```\n\n```text\n{code}\n```");
    let mut state = State::default();
    scenes::Script::default()
        .run("r", ftll_protocol::RunStatus::Completed)
        .item("a", ItemStatus::Completed, scenes::reply(&reply))
        .apply(&mut state, "copy lines");
    let mut rt = runtime_with(state);
    assert_eq!(copy_code_block(&mut rt, 0), "short");
    assert_eq!(copy_code_block(&mut rt, 1), code);
}

/// Re-review 3, item 4: a match past where a long line is cut is shown, in a window around it.
#[test]
fn find_shows_a_match_past_a_cut_line() {
    let mut state = State::default();
    scenes::Script::default()
        .run("r", ftll_protocol::RunStatus::Completed)
        .item(
            "a",
            ItemStatus::Completed,
            scenes::reply(&format!("```text\n{}unique_cut_marker\n```", "x".repeat(2100))),
        )
        .apply(&mut state, "find cut line");
    let mut rt = runtime_with(state);
    assert!(!text_shown(&rt, "unique_cut_marker"), "the match is past the cut");
    find_typed(&mut rt, "unique_cut_marker");
    for _ in 0..30 {
        step(&mut rt);
    }
    assert!(
        text_shown(&rt, "unique_cut_marker"),
        "the line shows a window around the match"
    );
}

fn rect_of(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements()
        .iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("{key} is mounted"))
        .rect
}

fn inside(inner: [f32; 4], outer: [f32; 4]) -> bool {
    inner[1] >= outer[1] - 1.0 && inner[1] + inner[3] <= outer[1] + outer[3] + 1.0
}

/// Re-review 3, item 4: a match in the middle of a long output chunk is scrolled into the
/// output box, on its own highlighted line.
#[test]
fn find_scrolls_the_matching_output_line_into_its_box() {
    let output: String = (0..200)
        .map(|n| match n {
            35 => "unique_mid_chunk_marker\n".to_owned(),
            n => format!("line {n}\n"),
        })
        .collect();
    let mut rt = output_runtime(&output, true);
    find_typed(&mut rt, "unique_mid_chunk_marker");
    for _ in 0..120 {
        step(&mut rt);
    }
    let line = rect_of(&rt, crate::thread::markdown::CURRENT_MATCH);
    let window = rect_of(&rt, "output-scroll");
    assert!(
        inside(line, window),
        "line {line:?} is in the output box {window:?}"
    );
}

/// Re-review 3, item 4: a match deep in a long patch is scrolled into the transcript.
#[test]
fn find_scrolls_a_deep_patch_line_into_view() {
    let mut patch = String::from("@@ -1,200 +1,201 @@\n");
    for n in 0..200 {
        patch.push_str(&format!(" unchanged {n}\n"));
    }
    patch.push_str("+unique_deep_diff_match\n");
    let mut state = State::default();
    scenes::Script::default()
        .run("r", ftll_protocol::RunStatus::Completed)
        .item(
            "diff",
            ItemStatus::Completed,
            TurnItemBody::FileChange {
                path: "src/a.rs".into(),
                diffs: vec![ftll_protocol::FilePatch {
                    path: "src/a.rs".into(),
                    patch,
                    additions: 1,
                    deletions: 0,
                }],
            },
        )
        .apply(&mut state, "deep diff");
    let mut rt = runtime_with(state);
    find_typed(&mut rt, "unique_deep_diff_match");
    for _ in 0..120 {
        step(&mut rt);
    }
    let line = rect_of(&rt, crate::thread::markdown::CURRENT_MATCH);
    let window = rect_of(&rt, "transcript");
    assert!(
        inside(line, window),
        "line {line:?} is in the transcript {window:?}"
    );
}

fn card_with(result: &str, work: TurnItemBody) -> Runtime<State> {
    let mut state = State::default();
    scenes::Script::default()
        .run("r", ftll_protocol::RunStatus::Completed)
        .item(
            "card",
            ItemStatus::Completed,
            TurnItemBody::Subagent {
                session: "child".into(),
                agent: "review".into(),
                description: "read".into(),
                prompt: "check".into(),
                result: Some(result.into()),
            },
        )
        .child("step", Some("card"), ItemStatus::Completed, work)
        .apply(&mut state, "card result");
    let mut rt = runtime_with(state);
    press(&mut rt, "subagent-header-card");
    for _ in 0..30 {
        step(&mut rt);
    }
    rt
}

/// Re-review 3, item 5: an open card keeps a result its work doesn't already say, and drops one
/// its final reply does.
#[test]
fn an_open_card_hides_its_result_only_when_a_reply_says_it() {
    let rt = card_with(
        "unique_final_result",
        scenes::command("read", "some intermediate work", Some(0)),
    );
    assert!(
        rt.find("subagent-result").is_some(),
        "no reply says it, so the result stays"
    );
    assert!(text_shown(&rt, "unique_final_result"));

    let rt = card_with("The README is short.", scenes::reply("The README is short."));
    assert!(
        rt.find("subagent-result").is_none(),
        "the final reply already says it"
    );
}

// Design hill-climb: folded turns, the changes card, fork from here, the tool menu.

fn hill() -> Runtime<State> {
    let mut state = State::default();
    crate::scenes::hill::hill(&mut state);
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, crate::scenes::hill::WINDOW, env);
    rt.on_key = Some(crate::app::on_key);
    rt.poll = Some(super::poll);
    rt.frame(0.0);
    rt
}

#[test]
fn a_finished_turn_opens_from_its_head_and_folds_again() {
    // Keep the head and the running turn visible together, including the expanded work.
    let mut rt = scroll_window(crate::scenes::hill::hill, (1440., 1600.));
    assert!(rt.find("head-r1").is_some(), "the finished turn has a head");
    assert!(rt.find("byline-head-r1").is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("4 tool calls"))
    );
    assert!(rt.find("line-x1").is_none(), "its tool calls are folded away");
    assert!(rt.find("item-a1").is_some(), "its last reply stays");
    assert!(rt.find("line-x5").is_some(), "the running turn shows its work");
    press(&mut rt, "toggle-turn-r1");
    assert!(rt.find("line-x1").is_some(), "opened, the calls show");
    assert!(rt.find("item-k1").is_some(), "and the reasoning");
    assert!(rt.find("byline-head-r1").is_some());
    assert!(
        rt.find("byline-row-k1").is_none(),
        "expanding does not repeat the author"
    );
    press(&mut rt, "toggle-turn-r1");
    assert!(rt.find("line-x1").is_none(), "and fold away again");
}

#[test]
fn the_changes_card_opens_a_file_and_folds() {
    let mut rt = hill();
    assert!(rt.find("changes-r1").is_some());
    assert!(rt.find("diff-card-f1-0").is_none(), "files start closed");
    press(&mut rt, "row-file-f1-0");
    assert!(rt.find("diff-card-f1-0").is_some(), "a file row opens its patch");
    press(&mut rt, "open-diff-f2-0");
    assert_eq!(
        rt.state.transcript.intents,
        [Intent::OpenDiff {
            item: "f2".into(),
            path: "crates/ftll-design/src/theme/icon.rs".into()
        }]
    );
    press(&mut rt, "changes-head");
    assert!(rt.find("row-file-f1-0").is_none(), "the head folds the rows away");
    // A file link opens the folded card and the file's row.
    rt.update(|s, tx| s.open_link("ftll-file:docs/DESIGN.md", tx));
    step(&mut rt);
    assert!(rt.find("diff-card-f4-0").is_some());
}

#[test]
fn find_opens_the_folded_turn_its_hit_is_in() {
    let mut rt = hill();
    assert!(rt.find("line-x2").is_none());
    find_typed(&mut rt, "size::ROW");
    for _ in 0..5 {
        step(&mut rt);
    }
    assert!(
        rt.state
            .transcript
            .is_expanded(&super::timeline::turn_key(&"r1".into())),
        "the turn opened"
    );
    assert!(rt.find("line-x2").is_some(), "the grep that matched is on screen");
}

#[test]
fn fork_from_here_forks_at_the_turns_last_item() {
    use std::sync::{Arc, Mutex};
    #[derive(Default)]
    struct Sent(Mutex<Vec<ftll_protocol::Command>>);
    impl ftll_client::Outbox for Sent {
        fn send(&self, command: ftll_protocol::Command) -> ftll_protocol::RequestId {
            self.0.lock().unwrap().push(command);
            ftll_protocol::RequestId("r".into())
        }
        fn watch(&self, _: ftll_protocol::ThreadId) {}
        fn unwatch(&self, _: ftll_protocol::ThreadId) {}
    }
    let mut rt = hill();
    let sent = Arc::new(Sent::default());
    rt.state.outbox = Some(sent.clone());
    press(&mut rt, "fork-r1");
    assert_eq!(
        *sent.0.lock().unwrap(),
        [ftll_protocol::Command::ThreadFork {
            thread: "t-hill".into(),
            item: Some("a1".into()),
        }]
    );
}

#[test]
fn the_tool_filter_is_a_menu_in_the_bar() {
    let mut rt = runtime(scenes::tools_folded);
    assert!(rt.find("tools-None").is_none(), "closed, the menu draws nothing");
    press(&mut rt, "tool-visibility");
    assert!(rt.find("tools-All").is_some());
    press(&mut rt, "tools-None");
    assert_eq!(rt.state.transcript.timeline.mode(), ToolVisibility::None);
    assert!(rt.find("tools-All").is_none(), "picking closes it");
}

/// Frame times in the benchmark window: streaming a reply, scrolling, typing in the composer,
/// and frames at rest. Run in release: `cargo test --release -p ftll-ui hill_frame_times -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, run in release"]
fn hill_frame_times() {
    let mut state = State::default();
    crate::scenes::hill::hill(&mut state);
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, crate::scenes::hill::WINDOW, env);
    rt.on_key = Some(crate::app::on_key);
    rt.poll = Some(super::poll);
    rt.frame(0.0);
    for _ in 0..30 {
        rt.frame(FRAME);
    }
    let time = |rt: &mut Runtime<State>, f: &mut dyn FnMut(&mut Runtime<State>, u64)| {
        let mut out = Vec::new();
        for n in 0..240u64 {
            f(rt, n);
            let started = Instant::now();
            rt.frame(FRAME);
            out.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        out.sort_by(f64::total_cmp);
        (
            out[out.len() / 2],
            out[out.len() * 95 / 100],
            out[out.len() * 99 / 100],
        )
    };
    let stream = time(&mut rt, &mut |rt, n| {
        let delta = Update::Stream {
            topic: Topic::Thread("t-hill".into()),
            item: StreamItem::Event(EventRecord {
                seq: Seq(1000 + n),
                at: 0,
                event: Event::ItemTextAppended {
                    thread: "t-hill".into(),
                    item: "a2".into(),
                    text: format!(" word{n}"),
                },
            }),
        };
        rt.update(move |s, _| s.apply(delta));
    });
    let scroll = time(&mut rt, &mut |rt, n| {
        rt.wheel(900.0, 400.0, if n % 40 < 20 { 120.0 } else { -120.0 });
    });
    for _ in 0..30 {
        rt.frame(FRAME);
    }
    let mut drawn = 0;
    for _ in 0..240 {
        if rt.frame(FRAME) {
            drawn += 1;
        }
    }
    rt.click("composer-input");
    rt.frame(FRAME);
    let typing = time(&mut rt, &mut |rt, _| {
        rt.key(KeyEvent {
            key: Key::Text("a".into()),
            mods: Mods::default(),
        });
    });
    for (name, (p50, p95, p99)) in [("stream", stream), ("scroll", scroll), ("typing", typing)] {
        println!("hill {name}: p50 {p50:.3} ms, p95 {p95:.3} ms, p99 {p99:.3} ms over 240 frames");
    }
    println!("hill at rest: {drawn} of 240 frames animating (the live dither steps at 12 fps)");
}

#[test]
fn a_filename_wraps_below_the_prompt_and_copies_without_line_breaks() {
    let mut rt = scroll_window(scenes::long_message, (900., 720.));
    let elements = rt.elements();
    let rect = |key: &str| {
        elements
            .iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap()
            .rect
    };
    let [x, y, w, _] = rect("filename-u1");
    let [bx, by, bw, bh] = rect("bubble-u1");
    assert!(y >= by + bh && x < bx && w > bw);
    let [left, _, width, height] = elements
        .iter()
        .find(|e| e.text.as_deref() == Some(scenes::GENERATED_NAME))
        .unwrap()
        .rect;
    assert!(height > 20. && left >= x && left + width <= x + w + 0.5);
    press(&mut rt, "copy-filename-u1");
    assert_eq!(
        rt.take_copy_request().unwrap().content().text(),
        scenes::GENERATED_NAME
    );
}

/// H1: a very long line with no break opportunity (a hash, a URL, a log line) breaks anywhere and
/// stays inside the user's bubble.
#[test]
fn a_long_unbroken_line_stays_inside_its_bubble() {
    let long = "x".repeat(3_000);
    let mut state = State::default();
    scenes::Script::default()
        .run("r", ftll_protocol::RunStatus::Completed)
        .item("u", ItemStatus::Completed, scenes::user(&long))
        .apply(&mut state, "long");
    let mut rt = runtime_with(state);
    step(&mut rt);
    let elements = rt.elements();
    let rect = |key: &str| {
        elements
            .iter()
            .find(|e| e.key.as_deref() == Some(key))
            .map(|e| e.rect)
            .unwrap_or_else(|| panic!("{key} is drawn"))
    };
    let (row, bubble) = (rect("item-u"), rect("bubble-u"));
    let text = elements
        .iter()
        .find(|e| e.text.as_deref() == Some(long.as_str()))
        .map(|e| e.rect)
        .expect("the line is drawn");
    let right = |r: [f32; 4]| r[0] + r[2];
    assert!(
        right(bubble) <= right(row) + 0.5,
        "bubble {bubble:?} in row {row:?}"
    );
    assert!(
        right(text) <= right(bubble) + 0.5,
        "text {text:?} in bubble {bubble:?}"
    );
    assert!(text[3] > 100.0, "it wrapped onto many lines: {text:?}");
}

// N2: diagrams and math
#[test]
fn a_mermaid_fence_draws_as_a_diagram_and_math_replaces_its_source_once_rendered() {
    let mut rt = runtime(scenes::diagrams);
    let says = |rt: &Runtime<State>, s: &str| rt.elements().iter().any(|e| e.text.as_deref() == Some(s));
    assert!(says(&rt, "Resume from cursor"), "the flowchart's nodes are drawn");
    assert!(!says(&rt, "flowchart LR"), "the diagram's source is not shown");
    // Math renders off the UI thread, into a cache the whole process shares (another test may
    // have drawn it already); until then its source shows. A real hang alone reaches the limit.
    let source = r"\text{folds} = \left\lceil \frac{T}{t_c} \right\rceil \ll n";
    let limit = Instant::now() + std::time::Duration::from_secs(60);
    while says(&rt, source) {
        assert!(Instant::now() < limit, "display math rendered within 60 s");
        std::thread::yield_now();
        step(&mut rt);
    }
    assert!(rt.find("math").is_some(), "the rendered formula took its place");
}

/// At the transcript's reading width the literal TeX needs two lines, the equation one.
/// A distinct source ensures that another test can't have warmed this bitmap.
#[test]
fn a_cold_inline_formula_keeps_its_paragraph_on_one_line() {
    let mut state = State::default();
    let formula = r"$t_c = 37\,\mathrm{ms}$";
    let reply = format!(
        "Coalescing waits at most {formula}, two frames at 60 Hz, so a burst of $k$ deltas costs us\n\n\
         Literal `$x_i$`, invalid $y_2_3$ and $5 to $10."
    );
    scenes::Script::default()
        .run("r", ftll_protocol::RunStatus::Completed)
        .item("a", ItemStatus::Completed, scenes::reply(&reply))
        .apply(&mut state, "Inline math");
    state.sidebar.closed = true;
    let mut rt = runtime_with(state);
    let limit = Instant::now() + std::time::Duration::from_secs(60);
    let mut cold = true;
    loop {
        let elements = rt.elements();
        let line = elements
            .iter()
            .find(|e| {
                e.text
                    .as_deref()
                    .is_some_and(|t| t.starts_with("Coalescing waits"))
            })
            .unwrap();
        let shown = line.text.as_deref().unwrap();
        assert_eq!(
            line.rect[3],
            crate::theme::text::REPLY.line_height,
            "{shown} {:?}",
            line.rect
        );
        if cold {
            assert!(shown.contains("37") && !shown.contains(formula), "{shown}");
            let literal = elements
                .iter()
                .filter_map(|e| e.text.as_deref())
                .find(|t| t.starts_with("Literal"))
                .unwrap();
            assert!(
                literal.contains("$x_i$")
                    && literal.contains("$5")
                    && literal.contains("$10")
                    && literal.contains("$y_2_3$"),
                "{literal:?}"
            );
            cold = false;
        } else if shown.contains(formula) && shown.contains("$k$") {
            break;
        }
        assert!(Instant::now() < limit, "the inline formulas rendered");
        std::thread::yield_now();
        step(&mut rt);
    }
}

/// Distinct sources keep this a cold render even if another test has drawn the diagrams scene.
#[test]
fn a_display_formula_keeps_the_next_paragraph_in_place_as_it_renders() {
    for tex in [r"E = m c^2", r"\sum_{j=1}^k j", r"\frac{a+b}{c+d}"] {
        let mut state = State::default();
        let invalid = r"\frac{unfinished";
        let reply = format!("Before\n\n$$\n{tex}\n$$\n\nAfter\n\n$$\n{invalid}\n$$");
        scenes::Script::default()
            .run("r", ftll_protocol::RunStatus::Completed)
            .item("a", ItemStatus::Completed, scenes::reply(&reply))
            .apply(&mut state, "Display math");
        let mut rt = runtime_with(state);
        // Measure within the reply so scrolling the whole transcript doesn't count as reflow.
        let spacing = |rt: &Runtime<State>| {
            let elements = rt.elements();
            let y = |line: &str| {
                elements
                    .iter()
                    .find(|e| e.text.as_deref() == Some(line))
                    .unwrap()
                    .rect[1]
            };
            y("After") - y("Before")
        };
        let initial = spacing(&rt);
        assert!(text_shown(&rt, tex), "the first frame shows the source");
        let limit = Instant::now() + std::time::Duration::from_secs(60);
        while rt.find("math").is_none() {
            assert!(Instant::now() < limit, "rendering {tex}");
            std::thread::yield_now();
            step(&mut rt);
        }
        let shift = spacing(&rt) - initial;
        assert!(shift.abs() < 8.0, "{tex} shifted the paragraph {shift} pt");
        assert_eq!(copy_code_block(&mut rt, 0), invalid);
    }
}

// N2: cite a selection
#[test]
fn a_settled_selection_offers_quote_which_brings_it_to_the_composer() {
    let mut rt = runtime(scenes::diagrams);
    rt.poll = Some(crate::app::poll);
    let paragraph = rt
        .elements()
        .iter()
        .find(|e| e.text.as_deref() == Some("instead of one fold per delta."))
        .map(|e| e.path.clone())
        .expect("the reply's last paragraph is drawn");
    assert!(
        rt.find("quote-selection").is_none(),
        "no toolbar without a selection"
    );
    rt.update(move |_: &mut State, tx| tx.select_text(paragraph.as_str(), 0.."instead of one fold".len()));
    step(&mut rt);
    step(&mut rt);
    assert!(
        rt.find("quote-selection").is_some(),
        "the toolbar shows over the selection"
    );
    press(&mut rt, "copy-selection");
    assert_eq!(
        rt.take_copy_request().unwrap().content().text(),
        "instead of one fold"
    );
    assert!(rt.state.composer.contexts.is_empty());
    press(&mut rt, "quote-selection");
    let contexts = &rt.state.composer.contexts;
    assert_eq!(contexts.len(), 1);
    assert_eq!(contexts[0].source, crate::composer::context::Source::Quote);
    assert_eq!(contexts[0].text, "instead of one fold");
    step(&mut rt);
    assert!(
        rt.find("quote-selection").is_none(),
        "quoting lets the selection go"
    );
}

#[test]
fn idle_compaction_leaves_a_quiet_notice_and_a_folded_summary() {
    let mut rt = runtime(scenes::idle_compaction);
    assert!(rt.find("item-k1").is_some());
    assert!(rt.find("copy-r2").is_none());
    assert!(!rt.state.transcript.is_expanded("compaction-k1"));
    assert!(rt.find("summary-k1").is_none());
    press(&mut rt, "compaction-k1");
    assert!(rt.state.transcript.is_expanded("compaction-k1"));
    assert!(rt.find("summary-k1").is_some());
    press(&mut rt, "compaction-k1");
    assert!(rt.find("summary-k1").is_none());
}

#[test]
fn a_failed_turn_offers_one_safe_next_step_and_keeps_the_original_error() {
    use crate::scenes::states;
    let mut rt = runtime(states::signing_in);
    press(&mut rt, "recover-e1");
    assert!(rt.state.settings.accounts_page());

    let mut rt = runtime(states::details);
    assert!(rt.find("copy-error-e1").is_some());
    press(&mut rt, "diagnose-error-e1");
    assert!(
        rt.state.sidebar.settings && rt.state.settings.page == ftll_protocol::settings::Page::Diagnostics
    );

    let mut rt = runtime(states::unauthorized);
    assert!(rt.find("error-message-e1").is_none());
    press(&mut rt, "error-details-e1");
    assert!(rt.find("error-message-e1").is_some());
    press(&mut rt, "error-details-e1");
    assert!(rt.find("error-message-e1").is_none());
    press(&mut rt, "recover-e1");
    assert!(rt.state.sidebar.settings && rt.state.settings.accounts_page());

    let mut rt = runtime(states::stopped);
    rt.update(|s, _| s.composer.set_draft("Check the partial edit"));
    step(&mut rt);
    press(&mut rt, "recover-e1");
    assert_eq!(rt.presented_focus_key(), Some("composer-input"));
    assert_eq!(rt.state.composer.draft.text, "Check the partial edit");
    assert!(rt.find("item-a1").is_some());

    let mut rt = runtime(states::limited_unknown);
    press(&mut rt, "recover-e1");
    assert!(matches!(
        rt.state.composer.picker,
        Some(crate::composer::Picker::Model { .. })
    ));

    let mut rt = runtime(states::limited);
    let reset = rt.state.reset_at().unwrap();
    assert_eq!(reset - rt.state.sidebar.now(), 3 * 3_600_000);
    let when = crate::sidebar::threads::clock(reset);
    let schedule = format!("Resuming at {when}");
    let scheduled = |rt: &Runtime<State>| {
        rt.elements()
            .iter()
            .any(|e| !e.exiting && e.text.as_ref() == Some(&schedule))
    };
    assert!(rt.find("resume-at-reset").is_some() && !scheduled(&rt));
    let elements = rt.elements();
    for expected in [
        format!("Paused until {when}"),
        format!("The next allowance resets at {when}."),
        format!("Rolling limit reached, resets at {when}"),
    ] {
        assert!(
            elements
                .iter()
                .any(|e| !e.exiting && e.text.as_ref() == Some(&expected)),
            "missing {expected}"
        );
    }
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|t| t.contains("Failed")))
    );
    rt.update(|s, _| {
        let at = s.reset_at().unwrap();
        let thread = s
            .store
            .shell
            .threads
            .iter_mut()
            .find(|t| Some(&t.id) == s.selected.as_ref())
            .unwrap();
        thread.resume_at = Some(ftll_protocol::ResumeAt {
            at,
            after: thread.sidebar.finished,
        });
    });
    step(&mut rt);
    assert!(scheduled(&rt));
    assert!(
        rt.find("live-resuming").is_none(),
        "a schedule is not a running turn"
    );
    let active = runtime(states::continuing);
    assert!(active.find("live-resuming").is_some() && active.find("resume-at-reset").is_none());
    rt.update(|s, _| {
        let thread = s
            .store
            .shell
            .threads
            .iter_mut()
            .find(|t| Some(&t.id) == s.selected.as_ref())
            .unwrap();
        thread.sidebar.finished += 1;
    });
    step(&mut rt);
    assert!(!scheduled(&rt), "an earlier turn’s schedule must not carry over");
}
