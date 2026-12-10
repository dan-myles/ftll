//! The design system's audits, held over the app: every colour, radius, type size, blur and
//! dither in `ftll-ui` comes from `ftll-design`, every scene renders with tokens only in both
//! appearances, nothing is cut or spills, amber shows only where something waits, and the window
//! rests at zero frames unless live dither steps at 12 fps.

use std::path::Path;

use ftll_design::audit::{render, source};
use ftll_design::theme::Theme;
use ftll_ui::app::{self, State};
use ftll_ui::scenes::SCENES;
use rune::{Env, Runtime};

const WINDOW: (f32, f32) = (1180.0, 760.0);

fn open(scene: &str, dark: bool) -> Runtime<State> {
    let setter = SCENES
        .iter()
        .find(|(name, _)| *name == scene)
        .unwrap_or_else(|| panic!("no scene {scene}"))
        .1;
    let mut state = State::default();
    setter(&mut state);
    let mut rt = Runtime::new(
        state,
        ftll_ui::view,
        WINDOW,
        Env {
            system_dark: dark,
            scale: 2.0,
        },
    );
    rt.poll = Some(app::poll);
    rt.on_key = Some(app::on_key);
    rt.frame(0.0);
    rt.settle_all();
    for _ in 0..90 {
        rt.frame(1.0 / 60.0);
    }
    rt
}

/// A fingerprint of what the frame draws: every instance Rune built, bit for bit.
fn drawn(rt: &Runtime<State>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for i in rt.instances.iter() {
        for v in [i.rect, i.radii, i.fill, i.border, i.params, i.uv, i.clip] {
            v.map(f32::to_bits).hash(&mut h);
        }
        i.fade.hash(&mut h);
    }
    h.finish()
}

/// Steps `frames` frames of `dt` and returns the ones that drew something new.
fn count_new(rt: &mut Runtime<State>, frames: usize, dt: f64) -> Vec<usize> {
    let mut last = drawn(rt);
    let mut at = Vec::new();
    for n in 0..frames {
        let animating = rt.frame(dt);
        let now = drawn(rt);
        if animating || now != last {
            at.push(n);
        }
        last = now;
    }
    at
}

#[test]
fn source_uses_tokens_only() {
    let report =
        source::lint_crate(Path::new(env!("CARGO_MANIFEST_DIR")), &[]).expect("read the crate's sources");
    for hit in &report.opt_outs {
        println!("opt-out: {hit}");
    }
    assert!(report.files > 20, "linted {} files", report.files);
    let lines: Vec<String> = report.violations.iter().map(ToString::to_string).collect();
    assert!(
        lines.is_empty(),
        "styling outside ftll-design's tokens:\n{}",
        lines.join("\n")
    );
}

#[test]
fn every_scene_renders_with_tokens_only_and_holds_its_layout() {
    let mut problems = Vec::new();
    for (scene, _) in SCENES {
        for dark in [true, false] {
            let rt = open(scene, dark);
            let els = rt.elements();
            let look = if dark { "dark" } else { "light" };
            for p in render::lint(&Theme::new(dark), &els, WINDOW, false) {
                // Rune draws a find match inside a code block line by line at a fixed 4 pt,
                // ignoring `Highlight::radius` (prose takes it). Its colour is ours.
                if p.path.contains("/card/")
                    && p.path.contains("#mark-")
                    && p.what == "radius 4 is off the scale"
                {
                    continue;
                }
                problems.push(format!("{scene} ({look}): {p}"));
            }
            for p in render::layout(&els, WINDOW) {
                problems.push(format!("{scene} ({look}) layout: {p}"));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn amber_shows_only_where_something_waits() {
    for dark in [true, false] {
        let th = Theme::new(dark);
        for scene in [
            "empty",
            "projects",
            "streaming",
            "markdown",
            "tools",
            "diff",
            "subagent",
        ] {
            let amber = render::amber(&th, &open(scene, dark).elements());
            assert!(
                amber.is_empty(),
                "{scene} draws amber with nothing waiting: {amber:?}"
            );
        }
        assert!(
            !render::amber(&th, &open("sidebar", dark).elements()).is_empty(),
            "the check sees amber where threads wait"
        );
    }
}

#[test]
fn the_brand_is_the_ftll_mark() {
    let rt = open("projects", true);
    let els = rt.elements();
    let brand = els
        .iter()
        .find(|e| e.key.as_deref() == Some("brand"))
        .expect("the sidebar draws the brand");
    assert_eq!(brand.label.as_deref(), Some("FTLL"));
}

#[test]
fn scenes_at_rest_draw_nothing_and_live_dither_steps_at_12fps() {
    let (mut wrong, mut still, mut live) = (Vec::new(), 0, 0);
    for (scene, _) in SCENES {
        // The stress thread is for frame budgets; the undo toast leaves on its own 5 s clock.
        if matches!(*scene, "stress" | "sidebar-toast") {
            continue;
        }
        let mut rt = open(scene, true);
        let loops = rt.elements().iter().filter(|e| e.loop_phase.is_some()).count();
        if loops > 0 {
            wrong.push(format!("{scene}: {loops} elements loop"));
        }
        let frames = count_new(&mut rt, 600, 1.0 / 120.0).len();
        if rt.state.live() {
            live += 1;
            if !(58..=61).contains(&frames) {
                wrong.push(format!(
                    "{scene}: live dither drew {frames} frames in 5 s, not 60"
                ));
            }
        } else {
            still += 1;
            if frames > 0 || rt.next_wake().is_some() {
                wrong.push(format!(
                    "{scene}: {frames} frames in 5 s at rest, next wake {:?}",
                    rt.next_wake()
                ));
            }
        }
    }
    println!("{still} still scenes drew nothing; {live} live scenes stepped at 12 fps");
    assert!(
        still >= 10 && live >= 1,
        "covered {still} still and {live} live scenes"
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// With the right panel open, no text of the thread runs under it: docked, the column re-centres
/// and narrows beside it (1440); with no room it floats over a scrim instead (1180).
#[test]
fn no_text_runs_under_the_docked_panel() {
    let mut problems = Vec::new();
    let mut docked = 0;
    for (scene, setter) in SCENES {
        for width in [1180.0, 1440.0] {
            let mut state = State::default();
            setter(&mut state);
            state.git.open = true;
            let mut rt = Runtime::new(
                state,
                ftll_ui::view,
                (width, 904.0),
                Env {
                    system_dark: true,
                    scale: 2.0,
                },
            );
            rt.poll = Some(app::poll);
            rt.frame(0.0);
            for _ in 0..30 {
                rt.frame(1.0 / 60.0);
            }
            let els = rt.elements();
            docked += usize::from(els.iter().any(|e| e.key.as_deref() == Some("side-pane")));
            for p in render::under_panel(&els) {
                problems.push(format!("{scene} at {width}: {p}"));
            }
        }
    }
    assert!(docked > 10, "the panel docked in {docked} scenes");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Every sidebar row (threads, swarms, the folds) is one height, starts its title on one x and
/// ends its time or count on one x, in every scene.
#[test]
fn sidebar_rows_line_up() {
    let mut problems = Vec::new();
    for (scene, _) in SCENES {
        for dark in [true, false] {
            let rt = open(scene, dark);
            let els = rt.elements();
            for p in render::rows_aligned(&els) {
                problems.push(format!("{scene}: {p}"));
            }
            let sections = [
                ("swarms-heading", "orchestrator-"),
                ("projects-heading", "project-header-"),
            ];
            for p in render::section_gaps(&els, &sections) {
                problems.push(format!("{scene}: {p}"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
