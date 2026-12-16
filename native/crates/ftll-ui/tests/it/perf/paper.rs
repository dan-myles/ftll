//! Frame budgets for the Paper screens. Drive the app's clocks and inputs with the
//! desktop fonts and compositor marks. Timings end when Rune has built the instances.

use std::time::{Duration, Instant};

use ftll_design::theme::{brand, dither};
use ftll_design::window::{FAMILIES, FONTS};
use ftll_ui::app::State;
use ftll_ui::onboarding::scenes;
use rune::Runtime;

use super::{FRAME, budget_alone, emit, emit_spread, runtime};

fn window(scene: fn(&mut State)) -> Runtime<State> {
    let mut state = State::default();
    state.appearance.look = ftll_ui::APP_LOOK;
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
