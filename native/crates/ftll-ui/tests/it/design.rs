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

/// Rune measures text with one font set for the whole process, and a terminal scene swaps it for
/// Geist Mono, which re-measures every other runtime's text. A scene holds `FONT_SET` shared while
/// it is open and a terminal scene holds it alone, then puts the default set back, so no scene is
/// measured across a swap however many run at once.
static FONT_SET: std::sync::RwLock<()> = std::sync::RwLock::new(());

enum FontSet {
    Shared(
        #[expect(dead_code, reason = "held for the scene's life")] std::sync::RwLockReadGuard<'static, ()>,
    ),
    Alone(
        #[expect(dead_code, reason = "held for the scene's life")] std::sync::RwLockWriteGuard<'static, ()>,
    ),
}

fn shared_fonts() -> FontSet {
    static WARM: std::sync::Once = std::sync::Once::new();
    WARM.call_once(warm_fonts);
    FontSet::Shared(FONT_SET.read().unwrap_or_else(std::sync::PoisonError::into_inner))
}

/// Characters the scenes draw that the bundled faces lack, in each text style the app uses.
const FALLBACK_SAMPLE: &str = "0123456789 − – \u{2014} · • … ⌘⇧⌥⌃⏎⌫⎋ ↑↓←→↗ ✓✕ ©°±×÷≤≥≠ 😀👍 漢字 かな 한국어 العربية עברית ไทย Ελληνικά Кириллица";

/// A headless runtime loads a system fallback face the first time its text needs one, into a
/// registry the whole process shares, and every runtime open then re-measures its text: a scene
/// checked at rest saw its pairing phrase move 2 px (ob-connect-asking, 5 of 9 runs with six test
/// threads). Laying out every fallback the scenes use before the first scene opens loads them all
/// up front, so no scene is measured across a load.
fn warm_fonts() {
    fn sample(_: &(), _: &mut rune::Cx<()>) -> rune::El {
        let th = Theme::new(true);
        let mut column = rune::col();
        for style in [
            ftll_design::theme::text::UI,
            ftll_design::theme::text::FIGURE,
            ftll_design::theme::text::CODE,
        ] {
            column = column.child(ftll_design::theme::text::line(&th, FALLBACK_SAMPLE, style));
        }
        column
    }
    let mut rt = Runtime::new(
        (),
        sample,
        WINDOW,
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.frame(0.0);
}

/// An open scene's runtime, with its hold on the process's font set.
struct Scene {
    rt: Runtime<State>,
    fonts: FontSet,
}

impl std::ops::Deref for Scene {
    type Target = Runtime<State>;
    fn deref(&self) -> &Runtime<State> {
        &self.rt
    }
}

impl std::ops::DerefMut for Scene {
    fn deref_mut(&mut self) -> &mut Runtime<State> {
        &mut self.rt
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        if matches!(self.fonts, FontSet::Alone(_)) {
            // A default text system notes the default font set for the process again.
            drop(rune::text::TextSystem::default());
        }
    }
}

/// Scenes that show the app with no pinned clock on purpose: Settings' live minute timer runs only then.
const UNPINNED: [&str; 1] = ["settings-updates-no-clock"];

/// A scene reads the time from `sidebar.clock`. Left unset, the app reads the wall clock, and a
/// label that changes on a wall-clock boundary in the middle of a check draws frames the gates
/// count (ob-connect-asking's live dither: 40 to 68 frames in 2 s instead of 24 under load).
fn pinned(scene: &str, state: &State) {
    assert!(
        state.sidebar.clock.is_some() || UNPINNED.contains(&scene),
        "{scene} leaves sidebar.clock unset, so it reads the wall clock: set it in the scene's fixture"
    );
}

fn open(scene: &str, dark: bool) -> Scene {
    let fonts = if scene.starts_with("terminal-") {
        drop(shared_fonts());
        FontSet::Alone(
            FONT_SET
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    } else {
        shared_fonts()
    };
    let setter = SCENES
        .iter()
        .find(|(name, _)| *name == scene)
        .unwrap_or_else(|| panic!("no scene {scene}"))
        .1;
    let mut state = State::default();
    setter(&mut state);
    pinned(scene, &state);
    let mut rt = Runtime::new(
        state,
        ftll_ui::view,
        WINDOW,
        Env {
            system_dark: dark,
            scale: 2.0,
        },
    );
    // The PTY sizes its grid in Geist Mono cells. Rune's fallback has a different advance.
    if scene.starts_with("terminal-") {
        use ftll_design::window::{FAMILIES, FONTS};
        for font in FONTS {
            rt.add_font(*font);
        }
        rt.set_font_families(FAMILIES.0, FAMILIES.1);
    }
    rt.poll = Some(app::poll);
    rt.on_key = Some(app::on_key);
    rt.frame(0.0);
    // These scenes share a display formula. The virtual clock can outrun the
    // renderer and leave the source card fading when we sample its fill.
    if matches!(
        scene,
        "diagrams" | "quote" | "quote-chip" | "read-aloud" | "focus-transcript"
    ) {
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while rt.find("math").is_none() {
            assert!(
                std::time::Instant::now() < limit,
                "{scene}: formula did not render"
            );
            std::thread::yield_now();
            rt.frame(0.0);
        }
    }
    // The first launch runs for 1.6 seconds, longer than the usual settle window.
    // Measure rest on the role choice once the launch has finished.
    if scene == "ob-launch" {
        rt.frame(ftll_design::theme::brand::LAUNCH_SECONDS);
        assert!(rt.find("welcome").is_some());
    }
    rt.settle_all();
    for _ in 0..90 {
        rt.frame(1.0 / 60.0);
    }
    // Motion (A1): a scene with a script plays it to its end, then settles, so the audits judge
    // where it lands rather than a frame mid-flight.
    // The clock is virtual: tenth-second steps reach every beat.
    if rt.state.motion.scripted() {
        let mut left = 300;
        while rt.state.motion.scripted() && left > 0 {
            rt.frame(0.1);
            left -= 1;
        }
        // A second past the last beat: every spring and roll it started has landed.
        for _ in 0..10 {
            rt.frame(0.1);
        }
    }
    Scene { rt, fonts }
}

/// `scripts/check.sh` sets `FTLL_CHECK_TIER=fast` for a change: the gates that walk every scene
/// then check every `FAST_STRIDE`-th one. `cargo test`, `--full`, the hourly check and the nightly
/// check all of them.
const FAST_STRIDE: usize = 16;

fn fast_tier() -> bool {
    std::env::var_os("FTLL_CHECK_TIER").is_some_and(|tier| tier == "fast")
}

/// Runs `check` on each item over `RUST_TEST_THREADS` threads (4 when unset) and returns the
/// results in the items' order; in the fast tier, on every `FAST_STRIDE`-th item. Each item builds
/// its own runtime; the threads share nothing else.
fn par_map<I: Sync, T: Send>(items: &[I], check: impl Fn(&I) -> T + Sync) -> Vec<T> {
    let stride = if fast_tier() { FAST_STRIDE } else { 1 };
    let items: Vec<&I> = items.iter().step_by(stride).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::env::var("RUST_TEST_THREADS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(4usize)
        .clamp(1, items.len().max(1));
    let mut found: Vec<(usize, T)> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut found = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(item) = items.get(i) else {
                            return found;
                        };
                        found.push((i, check(*item)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    });
    found.sort_by_key(|(i, _)| *i);
    found.into_iter().map(|(_, t)| t).collect()
}

/// A fingerprint of what the frame draws: every instance Rune built, bit for bit, optionally without
/// `uv`. Live dither steps by moving its texture's `uv`; but the glyph atlas is shared by the whole
/// test process, and another test's text can move a glyph in it, changing that glyph's `uv` while
/// the frame looks the same. A still scene is checked without `uv`.
fn fingerprint(rt: &Runtime<State>, uv: bool) -> u64 {
    // A multiply-xor mix, not SipHash: it runs on every frame of every scene, and SipHash's
    // unoptimized build was most of what the frame checks cost.
    let mut h: u64 = 0;
    let mut mix = |word: u32| h = (h.rotate_left(5) ^ u64::from(word)).wrapping_mul(0x517c_c1b7_2722_0a95);
    for i in rt.instances.iter() {
        for v in [i.rect, i.radii, i.fill, i.border, i.params, i.clip] {
            v.map(f32::to_bits).into_iter().for_each(&mut mix);
        }
        if uv {
            i.uv.map(f32::to_bits).into_iter().for_each(&mut mix);
        }
        i.fade.into_iter().for_each(&mut mix);
    }
    h
}

/// Count changed frames and remember even a timer that expires before the last frame.
fn count_changes(
    rt: &mut Runtime<State>,
    frames: usize,
    dt: f64,
    uv: bool,
) -> (usize, Option<std::time::Duration>) {
    let mut last = fingerprint(rt, uv);
    let mut changes = 0;
    let mut wake = rt.next_wake();
    for _ in 0..frames {
        let animating = rt.frame(dt);
        let now = fingerprint(rt, uv);
        changes += usize::from(animating || now != last);
        wake = wake.or_else(|| rt.next_wake());
        last = now;
    }
    (changes, wake)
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
    let problems = par_map(SCENES, |(scene, _)| {
        let mut problems = Vec::new();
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
            let sections = [
                ("swarms-heading", "orchestrator-"),
                ("projects-heading", "project-header-|group-"),
            ];
            for p in render::layout(&els, WINDOW)
                .into_iter()
                .chain(render::rows_aligned(&els))
                .chain(render::section_gaps(&els, &sections))
            {
                problems.push(format!("{scene} ({look}) layout: {p}"));
            }
        }
        problems
    })
    .concat();
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn the_map_field_stays_inside_its_stage_and_faint_under_captions() {
    let rt = open("machines-map", true);
    let mut elements = rt.elements();
    let field = elements
        .iter()
        .position(|e| e.trace_name == Some(ftll_design::theme::dither::TRACE_MAP))
        .unwrap();
    let opacity = elements[field].opacity;
    elements[field].opacity = 1.;
    assert!(
        render::lint(&Theme::new(true), &elements, WINDOW, false)
            .iter()
            .any(|p| p.what.contains("sits over the dither slot"))
    );
    elements[field].opacity = opacity;
    // A field escaping above its viewport would spill into the tab strip.
    elements[field].visible[1] -= 8.0;
    assert!(
        render::lint(&Theme::new(true), &elements, WINDOW, false)
            .iter()
            .any(|p| p.what == "the fleet field must stay within the map")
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
    let found = par_map(SCENES, |(scene, _)| {
        let (mut wrong, mut still, mut live) = (Vec::new(), 0, 0);
        // The stress thread is for frame budgets; the undo toast leaves on its own 5 s clock.
        // Motion (A1): a `motion-` scene plays a scripted feed; `motion::tests` holds it to rest.
        // N2: a reading under way checks for its end at 4 Hz (the synthesizer has no safe callback).
        if matches!(*scene, "stress" | "sidebar-toast" | "read-aloud") || scene.starts_with("motion-") {
            return (wrong, still, live);
        }
        let mut rt = open(scene, true);
        // Exercise the live canvas first. Stop traffic before measuring the same scene at rest.
        if matches!(
            *scene,
            "machines-map" | "machines-map-link" | "machines-map-node" | "machines-map-one"
        ) {
            let before = fingerprint(&rt, false);
            rt.frame(1.0 / 30.0);
            assert_ne!(before, fingerprint(&rt, false), "{scene}: traffic should move");
            rt.update(|s: &mut State, _| {
                for link in &mut s.store.flows.as_mut().expect("map sample").links {
                    link.rates.clear();
                }
            });
            rt.frame(0.0);
            rt.settle_all();
            for _ in 0..15 {
                rt.frame(0.1);
            }
        }
        // The illustrations have their own WebP cadence. Exercise the form's
        // idle and activity clocks independently at a width that hides the art.
        let strand = rt.find("mercury").is_some() || rt.find("mercury-still").is_some();
        if strand {
            rt.set_viewport((640., WINDOW.1), 2.);
            rt.frame(0.);
            rt.settle_all();
            rt.frame(1.);
            assert!(rt.find("onboarding-panel").is_none());
        }
        let loops = rt.elements().iter().filter(|e| e.loop_phase.is_some()).count();
        if loops > 0 {
            wrong.push(format!("{scene}: {loops} elements loop"));
        }
        // A live scene runs 2 s to count its 12 fps steps. A still one runs 1 s: past its settle,
        // anything it would draw later needs a wake, and `next_wake` below shows any.
        // A clock cannot justify its own wakeups. Check the effects Rune
        // submitted for this frame, including slots inside virtual rows.
        let live_scene = rt.state.live();
        let mut drawn = false;
        for id in rt.instances.iter().filter_map(|i| i.effect_mark()) {
            if let Some(spec) = ftll_design::theme::dither::registered(id).filter(|spec| spec.live) {
                drawn = true;
                let tick = rt.state.appearance.pacer.tick();
                if spec.tick != tick {
                    wrong.push(format!(
                        "{scene}: live slot {id} held tick {} at {tick}",
                        spec.tick
                    ));
                }
            }
        }
        if live_scene != drawn {
            wrong.push(format!(
                "{scene}: activity timer {live_scene}, live dither drawn {drawn}"
            ));
        }
        let (frames, wake) = count_changes(
            &mut rt,
            if live_scene { 240 } else { 120 },
            1.0 / 120.0,
            live_scene,
        );
        if live_scene {
            live += 1;
            if !(23..=25).contains(&frames) {
                wrong.push(format!(
                    "{scene}: live dither drew {frames} frames in 2 s, not 24"
                ));
            }
        } else {
            still += 1;
            if frames > 0 || wake.is_some() {
                wrong.push(format!(
                    "{scene}: {frames} frames in 1 s at rest, next wake {wake:?}"
                ));
            }
        }

        // Even a timer that changes no pixels keeps the window awake. Let the
        // preference change settle, then sample half a second of every scene.
        rt.set_system_reduced_motion(true);
        if strand {
            rt.set_viewport(WINDOW, 2.);
        }
        rt.frame(0.);
        rt.settle_all();
        for _ in 0..10 {
            rt.frame(0.1);
        }
        let (draws, wake) = count_changes(&mut rt, 30, 1.0 / 60.0, false);
        if draws != 0 || wake.is_some() {
            wrong.push(format!(
                "{scene}: Reduce Motion drew {draws} frames at rest, next wake {wake:?}"
            ));
        }
        (wrong, still, live)
    });
    let (mut wrong, mut still, mut live) = (Vec::new(), 0, 0);
    for (w, s, l) in found {
        wrong.extend(w);
        still += s;
        live += l;
    }
    println!("{still} still scenes drew nothing; {live} live scenes stepped at 12 fps");
    // The fast tier checks a sample, which can hold fewer of each.
    assert!(
        fast_tier() || (still >= 10 && live >= 1),
        "covered {still} still and {live} live scenes"
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// With the right panel open, no text of the thread runs under it: docked, the column re-centres
/// and narrows beside it (1440); with no room it floats over a scrim instead (1180).
#[test]
fn no_text_runs_under_the_docked_panel() {
    let found = par_map(SCENES, |(scene, setter)| {
        let (mut problems, mut docked) = (Vec::new(), 0);
        let _fonts = shared_fonts();
        for width in [1180.0, 1440.0] {
            let mut state = State::default();
            setter(&mut state);
            pinned(scene, &state);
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
        (problems, docked)
    });
    let docked: usize = found.iter().map(|(_, d)| d).sum();
    let problems = found.into_iter().flat_map(|(p, _)| p).collect::<Vec<_>>();
    assert!(fast_tier() || docked > 10, "the panel docked in {docked} scenes");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
