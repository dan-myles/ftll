//! A narrow thread with the rail and sidebar still visible.

use std::time::{Duration, Instant};

use rune::{Key, KeyEvent, Mods};

use super::super::{connected, shell, transcript};
use super::{Activity, FRAME, budget_alone, emit_spread, page_budget_at, rests, window};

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
