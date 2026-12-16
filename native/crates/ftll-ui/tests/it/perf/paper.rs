//! Frame budgets for the Paper screens. Drive the app's clocks and inputs with the
//! desktop fonts and compositor marks. Timings end when Rune has built the instances.

use std::time::{Duration, Instant};

use ftll_design::theme::{brand, dither};
use ftll_design::window::{FAMILIES, FONTS};
use ftll_ui::app::State;
use ftll_ui::onboarding::scenes;
use rune::Runtime;

use super::{FRAME, budget_alone, emit, emit_spread, runtime};

fn window(scene: impl FnOnce(&mut State)) -> Runtime<State> {
    let mut state = State::default();
    state.appearance.look = ftll_ui::APP_LOOK;
    state.apply_device();
    scene(&mut state);
    let mut rt = runtime(state);
    rt.track_marks = true;
    for font in FONTS {
        rt.add_font(*font);
    }
    rt.set_font_families(FAMILIES.0, FAMILIES.1);
    rt
}

/// Let transitions finish on their own. A timer can keep the window awake even
/// when Rune reports no continuous animation.
fn rests(rt: &mut Runtime<State>, page: &str) {
    for _ in 0..180 {
        rt.frame(FRAME);
    }
    let commits = rt.stats.commits;
    for _ in 0..60 {
        assert_eq!(rt.next_wake(), None, "{page} scheduled a wake");
        assert!(!rt.frame(FRAME), "{page} is animating");
    }
    assert_eq!(rt.stats.commits, commits, "{page} still commits views");
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper:: -- --nocapture --test-threads=1"
)]
fn onboarding_launch_reaches_the_role_choice_and_rests() {
    let _alone = budget_alone();
    let mut runs = [Duration::ZERO; 3];
    for run in &mut runs {
        let mut rt = window(scenes::launch);
        rt.frame(0.);
        assert!(rt.find("onboarding-launch").is_some());
        let mut frames = Vec::new();
        let mut progress = 0.;
        // Sample each 60 Hz update, including the first frame that builds Welcome.
        let welcome = loop {
            let dt = 1. / 60.;
            assert!(rt.clock() < brand::LAUNCH_SECONDS + dt);
            assert!(rt.next_wake().is_some_and(|d| d <= Duration::from_secs_f64(dt)));
            let start = Instant::now();
            rt.frame(dt);
            let elapsed = start.elapsed();
            if rt.find("welcome").is_some() {
                break elapsed;
            }
            assert!(
                rt.instances
                    .iter()
                    .any(|i| i.effect_mark() == Some(dither::id::SAND))
            );
            let sand = dither::registered(dither::id::SAND).unwrap();
            assert!(sand.seed > progress, "the sand must advance");
            progress = sand.seed;
            frames.push(elapsed);
        };
        assert!(progress > 0.9 * brand::LAUNCH_SECONDS as f32);
        assert!(rt.find("role-client").is_some());
        emit("onboarding.welcome", 1, welcome);
        let p99 = emit_spread("onboarding.sand", 1, &mut frames).1;
        *run = p99.max(welcome);
        rests(&mut rt, "Welcome");
        for (key, target, metric) in [
            (rune::Key::Down, "topology-Local", "onboarding.local"),
            (rune::Key::Up, "topology-Welcome", "onboarding.viewer"),
        ] {
            let start = Instant::now();
            rt.key(rune::KeyEvent {
                key,
                mods: rune::Mods::default(),
            });
            rt.frame(FRAME);
            let first = start.elapsed();
            assert!(rt.find(target).is_some(), "missing {target}");
            frames.clear();
            for _ in 0..60 {
                let start = Instant::now();
                rt.frame(FRAME);
                frames.push(start.elapsed());
            }
            emit(&format!("{metric}.first"), 1, first);
            *run = (*run).max(first).max(emit_spread(metric, 1, &mut frames).1);
            rests(&mut rt, target);
        }
    }
    runs.sort();
    assert!(runs[1] < Duration::from_millis(8), "launch and Welcome {runs:?}");
}

/// Follow Return through the tour. A slow first paint of one illustration
/// would disappear in a percentile over all the intervening animation frames.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper:: -- --nocapture --test-threads=1"
)]
fn onboarding_tour_changes_pages_within_a_frame_and_rests() {
    let _alone = budget_alone();
    let mut runs = [Duration::ZERO; 3];
    for run in &mut runs {
        let mut rt = window(scenes::paired);
        rt.frame(0.);
        rests(&mut rt, "Paired");
        let mut frames = Vec::new();
        for (name, _) in scenes::SCENES
            .iter()
            .filter(|(name, _)| name.starts_with("ob-tour-"))
        {
            let started = Instant::now();
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: rune::Mods::default(),
            });
            rt.frame(FRAME);
            let first = started.elapsed();
            *run = (*run).max(first);
            for _ in 0..60 {
                let started = Instant::now();
                rt.frame(FRAME);
                frames.push(started.elapsed());
            }
            assert!(
                rt.elements().iter().any(|e| {
                    e.key
                        .as_deref()
                        .is_some_and(|key| key.eq_ignore_ascii_case(&name[3..]))
                }),
                "{name} did not open"
            );
            emit(name, 1, first);
            rests(&mut rt, name);
        }
        let p99 = emit_spread("onboarding.tour", frames.len() / 60, &mut frames).1;
        *run = (*run).max(p99);
    }
    runs.sort();
    assert!(runs[1] < Duration::from_millis(8), "tour {runs:?}");
}

/// Measure the whole window. A mixed list changes how many titles and machine
/// labels have to enter on each scroll. A finished conversation stays in view.
fn sidebar(threads: usize) -> Runtime<State> {
    window(|s| {
        super::connected(s);
        let mut shell = super::shell(threads);
        let ftll_client::Update::Stream {
            item: ftll_protocol::StreamItem::Shell(snapshot),
            ..
        } = &mut shell
        else {
            unreachable!()
        };
        for row in snapshot.threads.iter_mut().skip(4).step_by(5) {
            row.machine = Some("build-mac".into());
        }
        s.apply(shell);
        s.select("t1".into());
        s.apply(super::transcript(1, 10));
    })
}

fn scroll_sidebar(rt: &mut Runtime<State>) -> Vec<Duration> {
    use ftll_design::theme::size;
    let mut seen = std::collections::HashSet::new();
    let mut heights = std::collections::BTreeSet::new();
    let mut times = Vec::with_capacity(240);
    for step in 0..240 {
        let start = Instant::now();
        rt.wheel(160., 500., if step < 120 { -240. } else { 240. });
        rt.frame(FRAME);
        times.push(start.elapsed());
        if step % 10 == 0 {
            for e in rt.elements() {
                if (180.0..800.).contains(&e.rect[1])
                    && let Some(k) = e.key.filter(|k| k.starts_with("row-thread-"))
                {
                    seen.insert(k);
                    heights.insert(e.rect[3].round() as u32);
                }
            }
        }
    }
    assert!(seen.len() > 100, "only saw {} threads", seen.len());
    for h in [size::THREAD, size::THREAD_TWO] {
        assert!(
            heights.contains(&(h as u32)),
            "missing {h} pt rows in {heights:?}"
        );
    }
    times
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-ui --test it perf::paper::sidebar_ -- --nocapture --test-threads=1"
)]
fn sidebar_scrolls_moves_rows_and_rests() {
    let _alone = budget_alone();
    for n in [1_000, 50_000] {
        let mut scroll = [Duration::ZERO; 3];
        let mut events = scroll;
        for i in 0..3 {
            let mut rt = sidebar(n);
            rt.frame(0.);
            assert!(rt.find("rail-search").is_some());
            rests(&mut rt, "Threads");
            scroll[i] = emit_spread("sidebar.scroll", n, &mut scroll_sidebar(&mut rt)).1;
            rests(&mut rt, "Threads after scroll");
            let before = rt.state.sidebar.list.moves();
            events[i] = emit_spread("sidebar.move", n, &mut super::events(&mut rt)).1;
            assert!(rt.state.sidebar.list.moves() > before, "no rows moved");
            rests(&mut rt, "Threads after updates");
        }
        scroll.sort();
        events.sort();
        assert!(
            scroll[1] < Duration::from_millis(2),
            "{n} threads, scroll p99 {scroll:?}"
        );
        assert!(
            events[1] < Duration::from_millis(8),
            "{n} threads, move p99 {events:?}"
        );
    }
}
