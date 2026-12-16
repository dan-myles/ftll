use std::path::Path;
use std::time::Instant;

use ftll_design::audit::{contrast, render, source};
use ftll_design::gallery::{self, G, SCENES};
use ftll_design::theme::Theme;
use ftll_design::window::{FAMILIES, FONTS, TRAFFIC_LIGHTS, traffic_light_rects};
use rune::{Env, Key, KeyEvent, Runtime};

fn open(scene: &str, dark: bool) -> Runtime<G> {
    let setter = SCENES
        .iter()
        .find(|(name, _)| *name == scene)
        .unwrap_or_else(|| panic!("no scene {scene}"))
        .1;
    let mut rt = gallery::app(G::default, Default::default())
        .headless_runtime(gallery::size(scene), Env::new(dark, 2.0));
    setter(&mut rt.state);
    rt.invalidate();
    rt.frame(0.0);
    rt
}

fn render(scene: &str, size: (f32, f32), scale: f32, solid: bool) -> Runtime<G> {
    let setter = SCENES
        .iter()
        .find(|(n, _)| *n == scene)
        .unwrap_or_else(|| panic!("no scene {scene}"))
        .1;
    let mut rt = gallery::app(G::default, Default::default()).headless_runtime(size, Env::new(true, 2.0));
    rt.set_system_text_scale(scale);
    rt.set_system_reduced_transparency(solid);
    setter(&mut rt.state);
    rt.invalidate();
    rt.frame(0.0);
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Runtime<G>) {
    rt.settle_all();
    for _ in 0..90 {
        rt.frame(1.0 / 60.0);
    }
}

/// A fingerprint of what the frame draws: every instance Rune built, bit for bit. Two frames with
/// the same fingerprint draw the same picture.
fn drawn(rt: &Runtime<G>) -> u64 {
    fingerprint(rt, true)
}

/// [`drawn`], optionally without `uv`. Live dither steps by moving its texture's `uv`; but the
/// glyph atlas is shared by the whole test process, and another test's text can move a glyph in
/// it, changing that glyph's `uv` while the frame looks the same. A still scene is checked
/// without `uv`.
fn fingerprint(rt: &Runtime<G>, uv: bool) -> u64 {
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

/// Steps `frames` frames of `dt` and returns the ones that drew something new.
fn count_new(rt: &mut Runtime<G>, frames: usize, dt: f64) -> Vec<usize> {
    count_changes(rt, frames, dt, true)
}

fn count_changes(rt: &mut Runtime<G>, frames: usize, dt: f64, uv: bool) -> Vec<usize> {
    let mut last = fingerprint(rt, uv);
    let mut at = Vec::new();
    for n in 0..frames {
        let animating = rt.frame(dt);
        let now = fingerprint(rt, uv);
        if animating || now != last {
            at.push(n);
        }
        last = now;
    }
    at
}

fn theme(dark: bool) -> Theme {
    Theme::new(dark)
}

#[test]
fn source_uses_tokens_only() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let report = source::lint_crate(crate_dir, &["theme/", "audit/"]).expect("read the crate's sources");
    for hit in &report.opt_outs {
        println!("opt-out: {hit}");
    }
    assert!(
        report.files > 10,
        "linted {} files: the walk found the sources",
        report.files
    );
    let lines: Vec<String> = report.violations.iter().map(ToString::to_string).collect();
    assert!(
        lines.is_empty(),
        "styling outside the token layer:\n{}",
        lines.join("\n")
    );
}

#[test]
fn every_scene_renders_with_tokens_only() {
    let mut problems = Vec::new();
    for (scene, _) in SCENES {
        // The logo candidates are brand artwork at artwork sizes, not UI on the type scale.
        if scene.starts_with("logo/") {
            continue;
        }
        for dark in [true, false] {
            let mut rt = open(scene, dark);
            settle(&mut rt);
            let size = gallery::size(scene);
            let specimen = size != (1440.0, 900.0);
            let th = theme(dark);
            for p in render::lint(&th, &rt.elements(), size, specimen) {
                problems.push(format!("{scene} ({}): {p}", if dark { "dark" } else { "light" }));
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
fn the_rendered_lint_catches_foreign_colours() {
    let mut rt = open("screen/thread", true);
    settle(&mut rt);
    let elements = rt.elements();
    assert!(
        elements.len() > 300,
        "the thread draws its whole layout: {} elements",
        elements.len()
    );
    assert!(render::lint(&theme(true), &elements, (1440.0, 900.0), false).is_empty());
    let wrong = render::lint(&theme(false), &elements, (1440.0, 900.0), false);
    assert!(
        wrong.len() > 50,
        "only {} problems when every colour is from the other appearance",
        wrong.len()
    );
}

#[test]
fn text_is_legible_on_every_ground() {
    let mut fails = Vec::new();
    for dark in [true, false] {
        let th = theme(dark);
        // Match the float audit's dense 40% ink coverage, over a code
        // block without a scrim. The toolbar stays on its own panel.
        let code = ftll_design::theme::mix(th.well, th.ink, 0.4);
        let field = ftll_design::theme::over(ftll_design::theme::glass::scroll_tint(&th), code);
        for (role, fg, bg) in [
            ("draft and jump", th.ink, field),
            ("draft placeholder", th.ink2, field),
            ("composer toolbar", th.ink3, th.panel),
            ("primary button", th.on_action, th.action),
            ("Inbox count", th.on_signal, th.signal_mark),
            (
                "waiting words",
                th.signal,
                ftll_design::theme::over(th.select, th.panel),
            ),
            ("message", th.ink, th.bubble),
            ("selection", th.ink, ftll_design::theme::over(th.select, th.panel)),
            ("active label", th.live, th.raised),
        ] {
            let ratio = contrast::ratio(fg, bg);
            if ratio < contrast::WCAG_TEXT {
                fails.push(format!("{role} (dark={dark}): {ratio:.2}"));
            }
        }
        let selected = ftll_design::theme::over(th.select, th.panel);
        let mark = contrast::ratio(th.signal_mark, selected);
        if mark < contrast::WCAG_MARK {
            fails.push(format!("waiting mark (dark={dark}): {mark:.2}"));
        }
        for m in contrast::table(&theme(dark)) {
            println!(
                "{} on {:?}: {} {:.2} (floor {})",
                if dark { "dark" } else { "light" },
                m.on,
                m.role,
                m.ratio,
                m.floor
            );
            if !m.passes() {
                fails.push(format!(
                    "{} on {:?}: {} is {:.2}, floor {}",
                    if dark { "dark" } else { "light" },
                    m.on,
                    m.role,
                    m.ratio,
                    m.floor
                ));
            }
        }
    }
    assert!(
        fails.is_empty(),
        "under the contrast floor:\n{}",
        fails.join("\n")
    );
}

const RELEASE_P99_MS: f64 = 2.0;
const STREAM_FRAMES: usize = 360;
const TIMED_RUNS: usize = 5;

/// One streaming run: 30 frames to warm up, then `STREAM_FRAMES` at 120 fps, each frame's wall
/// time and whether it drew.
fn stream_run() -> (Vec<f64>, usize) {
    let mut rt = open("perf/thread-streaming", true);
    for _ in 0..30 {
        rt.frame(1.0 / 120.0);
    }
    let mut drew = 0;
    let ms = (0..STREAM_FRAMES)
        .map(|_| {
            let t = Instant::now();
            drew += rt.frame(1.0 / 120.0) as usize;
            t.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    assert!(
        rt.state.reply.words() > 100,
        "the reply streamed during the run: {:?}",
        rt.state.reply
    );
    (ms, drew)
}

#[test]
fn streaming_thread_draws_every_frame() {
    let (_, drew) = stream_run();
    assert_eq!(
        drew, STREAM_FRAMES,
        "the stream animates on every frame of the run"
    );
}

/// DESIGN.md section 7.1's CPU budget, on the wall clock. It needs optimised code and a quiet
/// machine, so it runs in release builds only: `cargo test --release -p ftll-design --test
/// design streaming`. It reports every run and judges the median run's p99.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-design --test it design::streaming"
)]
fn streaming_thread_fits_the_frame_budget() {
    let mut p99s = Vec::new();
    for run in 1..=TIMED_RUNS {
        let p = gallery::meter::percentiles(&stream_run().0).expect("frames");
        println!(
            "perf/thread-streaming run {run}: {} frames, cpu p50 {:.3} ms, p95 {:.3} ms, p99 {:.3} ms, max {:.3} ms",
            p.n, p.p50, p.p95, p.p99, p.max
        );
        p99s.push(p.p99);
    }
    p99s.sort_by(f64::total_cmp);
    let median = p99s[TIMED_RUNS / 2];
    println!("perf/thread-streaming: median run p99 {median:.3} ms, budget {RELEASE_P99_MS} ms");
    assert!(
        median < RELEASE_P99_MS,
        "the median run's cpu p99, {median:.3} ms, is over {RELEASE_P99_MS} ms: {p99s:?}"
    );
}

/// Every scene at rest draws no frame, except scenes with live dither on screen, which step at
/// 12 fps and no faster. Onboarding is covered after its reveal: its reveals run in the
/// compositor, which a headless runtime doesn't run; `dither_reveals_end` covers them.
#[test]
fn idle_scenes_draw_nothing_and_live_dither_steps_at_12fps() {
    let (mut wrong, mut still, mut live) = (Vec::new(), 0, 0);
    for (scene, _) in SCENES {
        if scene.ends_with("streaming") {
            continue;
        }
        let mut rt = open(scene, true);
        settle(&mut rt);
        let loops = rt.elements().iter().filter(|e| e.loop_phase.is_some()).count();
        if loops > 0 {
            wrong.push(format!("{scene}: {loops} elements loop"));
        }
        // A live scene runs 2 s to count its 12 fps steps. A still one runs 1 s: past its settle,
        // anything it would draw later needs a wake, and `next_wake` below shows any.
        let live_scene = rt.state.live();
        let drawn = count_changes(
            &mut rt,
            if live_scene { 240 } else { 120 },
            1.0 / 120.0,
            live_scene,
        )
        .len();
        if live_scene {
            live += 1;
            if !(23..=25).contains(&drawn) {
                wrong.push(format!("{scene}: live dither drew {drawn} frames in 2 s, not 24"));
            }
        } else {
            still += 1;
            if drawn > 0 || rt.next_wake().is_some() {
                wrong.push(format!(
                    "{scene}: {drawn} frames in 1 s at rest, next wake {:?}",
                    rt.next_wake()
                ));
            }
        }
    }
    println!("{still} still scenes drew nothing; {live} live scenes stepped at 12 fps");
    assert!(
        still > 100 && live > 5,
        "the check covered {still} still and {live} live scenes"
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The pacer steps the live dither on Rune's virtual clock, never the wall's: over 2 s of 120 Hz
/// frames it ticks exactly every tenth frame, each tick draws a new picture, and nothing asks for
/// a frame in between. The checks read the pacer's tick and the frame loop, not a fingerprint of
/// the whole frame, which other threads' work in a loaded test process (fonts, atlases) can touch
/// without a tick.
#[test]
fn live_dither_steps_at_12fps() {
    let mut rt = open("dither/thinking/live", true);
    settle(&mut rt);
    let mut last_tick = rt.state.pacer.tick();
    let mut last_drawn = drawn(&rt);
    let mut ticks = Vec::new();
    for n in 0..240 {
        let animating = rt.frame(1.0 / 120.0);
        assert!(
            !animating,
            "frame {n} animates: only the pacer's wakes should draw"
        );
        let tick = rt.state.pacer.tick();
        let now = drawn(&rt);
        if tick != last_tick {
            assert_eq!(tick, last_tick + 1, "frame {n} skipped a tick");
            assert_ne!(now, last_drawn, "the tick at frame {n} drew nothing new");
            ticks.push(n);
        }
        // Between ticks the pacer asks for one wake: the next step, at most a period away.
        let wake = rt.next_wake().expect("a live pacer keeps a wake");
        assert!(
            wake.as_secs_f64() <= 1.0 / 12.0 + 1e-6,
            "frame {n} wakes in {wake:?}, past the next step"
        );
        last_tick = tick;
        last_drawn = now;
    }
    assert!(
        (23..=25).contains(&ticks.len()),
        "2 s of thinking ticked {} times, not 24",
        ticks.len()
    );
    for w in ticks.windows(2) {
        assert_eq!(
            w[1] - w[0],
            10,
            "ticks at frames {} and {}: not 1/12 s apart",
            w[0],
            w[1]
        );
    }
    let ticks = rt.state.pacer.tick();
    rt.state.writing = false;
    rt.state.open("pixel/brand/mark");
    rt.invalidate();
    settle(&mut rt);
    let after = count_new(&mut rt, 240, 1.0 / 120.0).len();
    assert_eq!(after, 0, "with nothing live the pacer lets the window rest");
    assert_eq!(rt.state.pacer.tick(), ticks, "and stops ticking");
}

#[test]
fn launch_uses_the_host_clock_and_settles_immediately_with_reduced_motion() {
    use ftll_design::theme::{brand, dither};
    let seconds = || dither::registered(dither::id::SAND).expect("launch field").seed;
    let mut rt = open("brand/storm", false);
    assert!((seconds() - 0.4).abs() < 0.001);
    rt.state.open("brand/coalesce");
    rt.invalidate();
    rt.frame(0.);
    assert!((seconds() - 0.95).abs() < 0.001);
    rt.set_system_reduced_motion(true);
    rt.frame(0.);
    assert_eq!(seconds(), brand::LAUNCH_SECONDS as f32);
    let wordmark = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("brand-launch-wordmark"))
        .expect("settled wordmark");
    assert_eq!(wordmark.opacity, 1.);
    for (actual, expected) in wordmark.rect.into_iter().zip([501., 96., 438., 162.]) {
        assert!((actual - expected).abs() < 0.5, "wordmark at {:?}", wordmark.rect);
    }
    let _explicit = open("brand/reduced", true);
    assert_eq!(seconds(), brand::LAUNCH_SECONDS as f32);
}

#[test]
fn dither_reveals_end() {
    use ftll_design::theme::dither::{Reveals, id, registered};
    let rt = render("onboarding/hero", (1440.0, 900.0), 1.0, false);
    drop(rt);
    let mut reveals = Reveals::default();
    let slots: Vec<(u32, f32)> = [id::HERO_FIELD, id::HERO_MARK]
        .iter()
        .map(|&i| (i, registered(i).expect("the hero registered its slots").reveal))
        .collect();
    let longest = slots.iter().map(|s| s.1).fold(0.0, f32::max);
    assert!(longest > 1.0, "the hero reveals: {slots:?}");
    let dt = 1.0 / 120.0;
    let mut frames = 0;
    loop {
        reveals.begin(if frames == 0 { 0.0 } else { dt });
        for (i, r) in &slots {
            reveals.draw(*i, *r);
        }
        reveals.end();
        frames += 1;
        if !reveals.animating() {
            break;
        }
        assert!(frames < 1000);
    }
    let limit = (f64::from(longest) / dt).ceil() as usize + 1;
    assert!(
        frames <= limit,
        "the hero animated {frames} frames, limit {limit}"
    );
}

#[test]
fn no_amber_when_nothing_waits() {
    for dark in [true, false] {
        for scene in [
            "screen/empty",
            "empty/state/needs-you",
            "onboarding/hero",
            "onboarding/answered",
        ] {
            let mut rt = open(scene, dark);
            settle(&mut rt);
            let amber = render::amber(&theme(dark), &rt.elements());
            assert!(
                amber.is_empty(),
                "{scene} draws amber with nothing waiting: {amber:?}"
            );
        }
        let mut rt = open("screen/fleet", dark);
        settle(&mut rt);
        assert!(
            !render::amber(&theme(dark), &rt.elements()).is_empty(),
            "the check sees amber where something waits"
        );
    }
}

#[test]
fn mark_is_ftll() {
    for scene in [
        "screen/fleet",
        "screen/fleet-brand-title-row",
        "onboarding/providers",
    ] {
        let mut rt = open(scene, true);
        settle(&mut rt);
        let els = rt.elements();
        let brand = els
            .iter()
            .find(|e| e.key.as_deref() == Some("brand") && !e.exiting)
            .unwrap_or_else(|| panic!("{scene} draws the brand"));
        assert_eq!(brand.label.as_deref(), Some("FTLL"));
        let (w, h) = (60., 60. * 80. / 202.);
        assert!(
            (brand.rect[2] - w).abs() < 0.5 && (brand.rect[3] - h).abs() < 0.5,
            "{:?}",
            brand.rect
        );
        let row = els[brand.parent.expect("in a row")].clone();
        let words: Vec<_> = els
            .iter()
            .filter(|e| e.text.as_deref().is_some_and(|t| !t.trim().is_empty()))
            .filter(|e| {
                let r = e.visible;
                r[1] < row.visible[1] + row.visible[3]
                    && r[1] + r[3] > row.visible[1]
                    && r[0] < row.visible[0] + row.visible[2]
            })
            .filter(|e| e.visible[0] < 260.0)
            .map(|e| e.text.clone().unwrap_or_default())
            .collect();
        assert!(
            words.is_empty(),
            "{scene}: the brand row names nothing else: {words:?}"
        );
    }
}

#[test]
fn bundled_families_are_registered_and_used() {
    let mut rt = open("transcript/tool-line/done", true);
    let registered: Vec<Vec<String>> = FONTS.iter().map(|f| rt.add_font(f.to_vec())).collect();
    assert_eq!(
        registered,
        [
            vec!["Geist".to_string()],
            vec!["Geist Mono".to_string()],
            vec!["Geist Pixel".to_string()]
        ]
    );
    assert_eq!(rt.font_families(), FAMILIES);
    settle(&mut rt);
    let family_of = |text: &str| {
        let els = rt.elements();
        let e = els
            .iter()
            .find(|e| e.text.as_deref() == Some(text))
            .unwrap_or_else(|| panic!("{text:?} is drawn"));
        e.text_style.as_ref().and_then(|s| s.family.clone())
    };
    assert_eq!(family_of("Edited").as_deref(), Some("Geist"), "a UI line");
    assert_eq!(
        family_of("crates/ftll-commander/src/outbox.rs").as_deref(),
        Some("Geist Mono"),
        "a CODE line"
    );
}

#[test]
fn nothing_is_drawn_near_the_traffic_lights() {
    let zone = traffic_light_rects()
        .iter()
        .fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |z, r| {
            [
                z[0].min(r[0] - 4.0),
                z[1].min(r[1] - 4.0),
                z[2].max(r[0] + r[2] + 4.0),
                z[3].max(r[1] + r[3] + 4.0),
            ]
        });
    assert_eq!(zone[0], TRAFFIC_LIGHTS.0 - 4.0);
    let screens = [
        "screen/fleet",
        "screen/fleet-brand-title-row",
        "screen/needs",
        "screen/thread",
        "screen/captain",
        "screen/project",
        "screen/settings",
        "screen/palette",
    ];
    let sizes = [(1440.0, 900.0), (900.0, 600.0), (819.0, 600.0), (720.0, 480.0)];
    for (scene, size) in screens.into_iter().flat_map(|s| sizes.map(|z| (s, z))) {
        let rt = render(scene, size, 1.0, false);
        for e in rt.elements() {
            let drawn = e.text.as_deref().is_some_and(|t| !t.is_empty())
                || matches!(e.role, "icon" | "button" | "textbox");
            let v = e.visible;
            let hits = v[0] < zone[2] && v[0] + v[2] > zone[0] && v[1] < zone[3] && v[1] + v[3] > zone[1];
            assert!(
                !(drawn && e.opacity > 0.01 && hits),
                "{scene} at {size:?}: {} at {:?} is within 4 pt of the traffic lights",
                e.path,
                e.visible
            );
        }
    }
}

fn press(rt: &mut Runtime<G>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Default::default(),
    });
    rt.frame(1.0 / 60.0);
}

#[test]
fn the_palette_opens_with_its_glass_intact() {
    let mut rt = open("motion/palette/open", true);
    settle(&mut rt);
    assert!(rt.find("palette").is_none());
    press(&mut rt, Key::Text("k".into()));
    for frame in 0..20 {
        let els = rt.elements();
        let panel = els
            .iter()
            .find(|e| e.key.as_deref() == Some("palette"))
            .expect("the palette is drawn");
        assert!(
            panel.backdrop_blur > 0.0,
            "frame {frame}: the palette blurs while it enters"
        );
        let place = els
            .iter()
            .find(|e| e.key.as_deref() == Some("palette-place"))
            .expect("its placement");
        assert_eq!(
            place.opacity, 1.0,
            "frame {frame}: no ancestor of the glass fades"
        );
        let problems = render::lint(&theme(true), &els, gallery::size("motion/palette/open"), false);
        assert!(problems.is_empty(), "entry frame {frame}: {problems:?}");
        rt.frame(1.0 / 60.0);
    }
    press(&mut rt, Key::Escape);
    for frame in 0..12 {
        let problems = render::lint(
            &theme(true),
            &rt.elements(),
            gallery::size("motion/palette/open"),
            false,
        );
        assert!(problems.is_empty(), "exit frame {frame}: {problems:?}");
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    assert!(rt.find("palette").is_none(), "Escape closes it");
}

#[test]
fn the_approval_arrives_in_the_dock() {
    let mut rt = open("motion/approval/arrive", true);
    settle(&mut rt);
    assert!(!rt.state.approval);
    press(&mut rt, Key::Text("a".into()));
    settle(&mut rt);
    let els = rt.elements();
    let card = els
        .iter()
        .find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("approval-")))
        .expect("the approval is drawn");
    let composer = els
        .iter()
        .find(|e| e.key.as_deref() == Some("composer"))
        .expect("the composer is drawn");
    assert!(
        card.rect[1] + card.rect[3] <= composer.rect[1],
        "the approval sits above the composer"
    );
    assert_eq!(card.opacity, 1.0);
}

#[test]
fn screens_hold_narrow_and_at_large_text() {
    let mut problems = Vec::new();
    let screens = [
        "screen/fleet",
        "screen/needs",
        "screen/empty",
        "screen/thread",
        "screen/captain",
        "screen/project",
        "screen/settings",
        "screen/palette",
        "screen/thread-narrow-panel",
        "onboarding/hero",
        "onboarding/providers",
        "onboarding/installing",
        "onboarding/answered",
    ];
    let cases = [
        ((900.0, 600.0), 1.0, false),
        ((1100.0, 900.0), 1.0, false),
        ((720.0, 480.0), 1.0, false),
        ((1440.0, 900.0), 1.3, false),
        ((900.0, 600.0), 1.3, false),
        ((1440.0, 900.0), 1.0, true),
    ];
    for scene in screens {
        for (size, scale, solid) in cases {
            let rt = render(scene, size, scale, solid);
            let els = rt.elements();
            let label = format!("{scene} at {}x{}, text {scale}, solid {solid}", size.0, size.1);
            for p in render::layout(&els, size) {
                problems.push(format!("{label}: {p}"));
            }
            let th = theme(true).text_scale(scale).solid(solid);
            for p in render::lint(&th, &els, size, false) {
                problems.push(format!("{label}: {p}"));
            }
            if solid {
                assert!(
                    els.iter().all(|e| e.backdrop_blur == 0.0),
                    "{label}: reduced transparency draws no blur"
                );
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
fn the_thread_keeps_its_controls_at_every_width() {
    let mut problems = Vec::new();
    for scale in [1.0, 1.3] {
        for width in (720..=1440).step_by(20) {
            let size = (width as f32, 900.0);
            let rt = render("screen/thread", size, scale, false);
            let els = rt.elements();
            let label = format!("thread at {width} pt, text {scale}");
            for p in render::layout(&els, size) {
                problems.push(format!("{label}: {p}"));
            }
            for p in render::lint(&theme(true).text_scale(scale), &els, size, false) {
                problems.push(format!("{label}: {p}"));
            }
            let visible =
                |e: &rune::ElementInfo| e.visible[2] >= 1.0 && e.visible[3] >= 1.0 && e.opacity > 0.01;
            for text in ["Allow once", "Always in this thread", "Deny"] {
                if !els.iter().any(|e| e.text.as_deref() == Some(text) && visible(e)) {
                    problems.push(format!("{label}: {text:?} is not visible"));
                }
            }
            for key in ["send", "state", "composer"] {
                if !els.iter().any(|e| e.key.as_deref() == Some(key) && visible(e)) {
                    problems.push(format!("{label}: {key} is not visible"));
                }
            }
            if width == 1440 && scale == 1.0 {
                let blurred = els.iter().filter(|e| e.backdrop_blur > 0.0).count();
                assert_eq!(blurred, 0, "nothing persistent blurs");
            }
            let title = els.iter().find(|e| {
                e.text.as_deref() == Some("Outbox answers reach the captain") && e.path.contains("top-bar")
            });
            if !title.is_some_and(|e| e.visible[2] >= 48.0) {
                problems.push(format!(
                    "{label}: the thread title has {:?}",
                    title.map(|e| e.visible)
                ));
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

const NARROW: (f32, f32) = (1000.0, 760.0);

fn render_at(scene: &str, size: (f32, f32)) -> Runtime<G> {
    render(scene, size, 1.0, false)
}

/// Lints `frames` frames as they play, after `key`.
fn lint_frames(rt: &mut Runtime<G>, key: Key, frames: usize, size: (f32, f32), what: &str) {
    press(rt, key);
    for frame in 0..frames {
        let els = rt.elements();
        let problems = render::lint(&theme(true), &els, size, false);
        assert!(problems.is_empty(), "{what}, frame {frame}: {problems:?}");
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn the_side_panel_keeps_its_glass_while_it_comes_and_goes() {
    let mut rt = render_at("screen/thread", NARROW);
    assert!(rt.find("side-overlay").is_none());
    lint_frames(&mut rt, Key::Text("p".into()), 30, NARROW, "panel entry");
    assert!(rt.state.panel_open && rt.find("side-overlay").is_some());
    press(&mut rt, Key::Escape);
    assert!(!rt.state.panel_open, "Escape closes the panel");
    let mut exiting = 0;
    for frame in 0..30 {
        let els = rt.elements();
        let place = els
            .iter()
            .find(|e| e.key.as_deref() == Some("side-overlay-place"))
            .expect("the placement stays mounted");
        assert_eq!(
            place.opacity, 1.0,
            "exit frame {frame}: the placement never fades"
        );
        exiting += els
            .iter()
            .any(|e| e.key.as_deref() == Some("side-overlay") && e.exiting && e.backdrop_blur > 0.0)
            as usize;
        let problems = render::lint(&theme(true), &els, NARROW, false);
        assert!(problems.is_empty(), "panel exit, frame {frame}: {problems:?}");
        rt.frame(1.0 / 60.0);
    }
    assert!(exiting > 0, "the panel leaves with its blur");
    settle(&mut rt);
    assert!(rt.find("side-overlay").is_none());
}

#[test]
fn the_palette_over_the_side_panel_keeps_one_transient_blur() {
    let mut rt = render_at("motion/palette/open", NARROW);
    press(&mut rt, Key::Text("p".into()));
    settle(&mut rt);
    lint_frames(
        &mut rt,
        Key::Text("k".into()),
        30,
        NARROW,
        "palette entry over the panel",
    );
    settle(&mut rt);
    let blurs = |rt: &Runtime<G>| {
        rt.elements()
            .iter()
            .filter(|e| e.backdrop_blur > 0.0 && e.opacity > 0.0)
            .filter_map(|e| e.key.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        blurs(&rt),
        vec!["side-overlay".to_string()],
        "the palette draws solid over the panel"
    );
    lint_frames(&mut rt, Key::Escape, 30, NARROW, "palette exit over the panel");
    assert!(
        !rt.state.palette && rt.state.panel_open,
        "the first Escape closes the palette"
    );
    lint_frames(&mut rt, Key::Escape, 30, NARROW, "panel exit");
    assert!(!rt.state.panel_open, "the second closes the panel");
    settle(&mut rt);
    press(&mut rt, Key::Text("k".into()));
    settle(&mut rt);
    assert_eq!(
        blurs(&rt),
        vec!["palette".to_string()],
        "alone, the palette blurs"
    );
}

fn focused_path(rt: &Runtime<G>) -> Option<String> {
    rt.elements().into_iter().find(|e| e.focused).map(|e| e.path)
}

/// Opens an overlay with `open`, checks Tab stays inside the element keyed `inside`, closes it
/// with Escape and checks focus returns to where it was.
fn holds_focus(scene: &str, open: &str, inside: &str) {
    let mut rt = render_at(scene, NARROW);
    press(&mut rt, Key::Tab);
    let before = focused_path(&rt).expect("Tab focuses something in the window");
    press(&mut rt, Key::Text(open.into()));
    settle(&mut rt);
    for tab in 0..12 {
        let path = focused_path(&rt).unwrap_or_default();
        assert!(
            path.split('/').any(|seg| seg == inside),
            "{scene}: Tab {tab} left the {inside}: focus on {path:?}"
        );
        press(&mut rt, Key::Tab);
    }
    press(&mut rt, Key::Escape);
    settle(&mut rt);
    assert_eq!(
        focused_path(&rt),
        Some(before),
        "{scene}: closing the {inside} gives focus back"
    );
}

#[test]
fn overlays_hold_focus_and_give_it_back() {
    holds_focus("motion/palette/open", "k", "palette");
    holds_focus("screen/thread", "p", "side-overlay");
}

#[test]
fn the_palette_opens_into_its_query() {
    let mut rt = render_at("motion/palette/open", NARROW);
    press(&mut rt, Key::Text("k".into()));
    settle(&mut rt);
    assert_eq!(rt.presented_focus_key(), Some("palette-query"));
    let before = rt.state.query.text.clone();
    press(&mut rt, Key::Text("k".into()));
    assert!(
        rt.state.palette,
        "typing goes to the query, not the window's keys"
    );
    assert_eq!(rt.state.query.text, format!("{before}k"));
}

/// The keys of the surfaces blurring as floats this frame.
fn floats_blurring(rt: &Runtime<G>) -> Vec<String> {
    rt.elements()
        .iter()
        .filter(|e| e.backdrop_blur > 0.0 && e.opacity > 0.0)
        .filter_map(|e| e.key.clone())
        .collect()
}

/// Lints `frames` frames as they play.
fn lint_each(rt: &mut Runtime<G>, frames: usize, size: (f32, f32), what: &str) {
    for frame in 0..frames {
        let problems = render::lint(&theme(true), &rt.elements(), size, false);
        assert!(problems.is_empty(), "{what}, frame {frame}: {problems:?}");
        rt.frame(1.0 / 60.0);
    }
}

/// The gallery with its animation clock slowed to a tenth, so exits outlast any deadline.
fn slowed(s: &G, cx: &mut rune::Cx<G>) -> rune::El {
    cx.time_scale(0.1);
    gallery::view(s, cx)
}

fn slow_runtime(scene: &'static str, size: (f32, f32)) -> Runtime<G> {
    let spec = rune::AppSpec::<G> {
        scenes: SCENES,
        fonts: FONTS,
        families: FAMILIES,
        poll: Some(gallery::poll),
        on_key: Some(gallery::on_key),
        ..rune::AppSpec::new("slowed", size, G::default, slowed)
    };
    let mut rt = rune::App::new(spec).headless_runtime(size, Env::new(true, 2.0));
    rt.state.open(scene);
    rt.invalidate();
    rt.frame(0.0);
    settle(&mut rt);
    rt
}

/// Opens `first`, closes it with Escape, and opens `second` on the very next frame, linting
/// every frame until both have settled: the one leaving keeps the blur, the newcomer is solid.
fn rapid(mut rt: Runtime<G>, first: &str, second: &str, frames: usize) {
    press(&mut rt, Key::Text(first.into()));
    settle(&mut rt);
    press(&mut rt, Key::Escape);
    press(&mut rt, Key::Text(second.into()));
    let mut overlapping = 0;
    for frame in 0..frames {
        let els = rt.elements();
        overlapping += (els
            .iter()
            .any(|e| e.exiting && e.opacity > 0.0 && e.backdrop_blur > 0.0)
            && els.iter().any(|e| {
                !e.exiting
                    && e.opacity > 0.0
                    && e.key
                        .as_deref()
                        .is_some_and(|k| k == "palette" || k == "side-overlay")
            })) as usize;
        let problems = render::lint(&theme(true), &els, NARROW, false);
        assert!(
            problems.is_empty(),
            "{first}, Escape, {second}: frame {frame}: {problems:?}"
        );
        rt.frame(1.0 / 60.0);
    }
    assert!(
        overlapping > 0,
        "{first}, Escape, {second}: the exit and the entry overlap"
    );
}

#[test]
fn a_surface_opened_while_another_leaves_gives_way_on_every_frame() {
    for (first, second) in [("p", "k"), ("k", "p")] {
        rapid(render_at("motion/palette/open", NARROW), first, second, 90);
    }
}

#[test]
fn the_slot_holds_until_the_exit_is_drawn_whatever_the_clock() {
    for (first, second) in [("p", "k"), ("k", "p")] {
        rapid(slow_runtime("motion/palette/open", NARROW), first, second, 400);
    }
}

#[test]
fn a_panel_narrowed_into_an_overlay_is_a_new_admission() {
    let wide = (1440.0, 900.0);
    let mut rt = render_at("motion/palette/open", NARROW);
    press(&mut rt, Key::Text("p".into()));
    settle(&mut rt);
    rt.set_viewport(wide, 2.0);
    settle(&mut rt);
    assert!(
        rt.find("side-pane").is_some(),
        "the panel docks when the window widens"
    );
    press(&mut rt, Key::Text("k".into()));
    settle(&mut rt);
    assert_eq!(floats_blurring(&rt), vec!["palette".to_string()]);
    press(&mut rt, Key::Escape);
    rt.set_viewport(NARROW, 2.0);
    rt.frame(1.0 / 60.0);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("palette") && e.exiting && e.opacity > 0.0),
        "the panel turns overlay while the palette still leaves"
    );
    lint_each(&mut rt, 90, NARROW, "narrowed while the palette leaves");
    settle(&mut rt);
    assert!(
        floats_blurring(&rt).is_empty(),
        "the panel, admitted while the palette held the slot, stays solid"
    );
}

#[test]
fn of_two_admitted_in_one_frame_the_first_blurs() {
    let mut rt = render_at("motion/palette/open", NARROW);
    for key in ["p", "k"] {
        rt.key(KeyEvent {
            key: Key::Text(key.into()),
            mods: Default::default(),
        });
    }
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.panel_open && rt.state.palette,
        "both opened in that frame"
    );
    lint_each(&mut rt, 60, NARROW, "both admitted in one frame");
    settle(&mut rt);
    assert_eq!(
        floats_blurring(&rt),
        vec!["side-overlay".to_string()],
        "the panel, mounted first, blurs"
    );
}

#[test]
fn a_lone_overlay_blurs_at_its_next_admission_once_its_predecessor_is_gone() {
    let mut rt = render_at("motion/palette/open", NARROW);
    press(&mut rt, Key::Text("p".into()));
    settle(&mut rt);
    press(&mut rt, Key::Escape);
    press(&mut rt, Key::Text("k".into()));
    settle(&mut rt);
    assert!(
        floats_blurring(&rt).is_empty(),
        "admitted while the panel left, the palette stays solid"
    );
    press(&mut rt, Key::Escape);
    settle(&mut rt);
    press(&mut rt, Key::Text("k".into()));
    settle(&mut rt);
    assert_eq!(
        floats_blurring(&rt),
        vec!["palette".to_string()],
        "admitted again alone, it blurs"
    );
}

#[test]
fn every_rapid_toggle_sequence_keeps_one_transient_blur() {
    for pattern in 0..64u32 {
        let mut rt = render_at("motion/palette/open", NARROW);
        let keys: Vec<&str> = (0..6)
            .map(|bit| if pattern >> bit & 1 == 1 { "k" } else { "p" })
            .collect();
        for (step, key) in keys.iter().enumerate() {
            press(&mut rt, Key::Text((*key).into()));
            let problems = render::lint(&theme(true), &rt.elements(), NARROW, false);
            assert!(problems.is_empty(), "{keys:?}, step {step}: {problems:?}");
        }
        lint_each(&mut rt, 60, NARROW, &format!("after {keys:?}"));
    }
}

/// The keyed corner ticks' rects, top left first.
fn tick_corner(rt: &Runtime<G>, group: &str) -> Option<rune::ElementInfo> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(&format!("ticks-{group}-tl")) && !e.exiting)
}

#[test]
fn corner_ticks_spring_to_the_next_target() {
    let mut rt = render_at("motion/ticks/move", (1440.0, 900.0));
    let before = tick_corner(&rt, "answer")
        .expect("the focused decision has ticks")
        .rect;
    press(&mut rt, Key::Text("j".into()));
    let mut ys = Vec::new();
    for _ in 0..40 {
        if let Some(t) = tick_corner(&rt, "answer") {
            ys.push(t.rect[1]);
        }
        rt.frame(1.0 / 60.0);
    }
    settle(&mut rt);
    let after = tick_corner(&rt, "answer").expect("the ticks moved").rect;
    assert!(
        after[1] > before[1] + 40.0,
        "the ticks now mark the second decision: {before:?} to {after:?}"
    );
    let between = ys
        .iter()
        .filter(|y| **y > before[1] + 1.0 && **y < after[1] - 1.0)
        .count();
    assert!(
        between >= 3,
        "the ticks travel between targets rather than jump: {ys:?}"
    );
    assert_eq!(
        rt.elements()
            .iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("ticks-")) && !e.exiting)
            .count(),
        4,
        "one set of ticks on screen"
    );
}

#[test]
fn a_state_label_decodes_then_settles() {
    let mut rt = render_at("motion/label/decode", (1440.0, 900.0));
    let label = |rt: &Runtime<G>| {
        rt.elements()
            .into_iter()
            .find(|e| e.path.contains("/state/") && e.text.is_some())
            .and_then(|e| e.text)
            .expect("the bar's state label")
    };
    assert_eq!(label(&rt), "3 waiting");
    press(&mut rt, Key::Text("w".into()));
    let mut seen = vec![label(&rt)];
    for _ in 0..40 {
        rt.frame(1.0 / 120.0);
        seen.push(label(&rt));
    }
    assert_ne!(seen[0], "3 waiting", "it scrambles at once");
    assert_eq!(
        seen.last().map(String::as_str),
        Some("3 waiting"),
        "and settles within 0.24 s: {seen:?}"
    );
    let mut distinct = seen.clone();
    distinct.dedup();
    assert!(
        (3..=5).contains(&distinct.len()),
        "it steps through its frames at 12 fps: {distinct:?}"
    );
    let settle_frames = 40;
    let drew = count_new(&mut rt, settle_frames, 1.0 / 120.0).len();
    assert_eq!(drew, 0, "then the window rests");
}

#[test]
fn the_hero_mark_moves_into_the_title_row() {
    let mut rt = render_at("motion/onboarding/next", (1440.0, 900.0));
    let hero = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("dither-2"))
        .expect("the hero mark")
        .rect;
    press(&mut rt, Key::Text("n".into()));
    let brand = |rt: &Runtime<G>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("brand") && !e.exiting)
    };
    let first = brand(&rt).expect("the title row's mark mounts").rect;
    assert!(
        first[2] > 100.0 && (first[1] - hero[1]).abs() < 20.0,
        "it starts where the hero mark was: {first:?}, hero {hero:?}"
    );
    settle(&mut rt);
    let last = brand(&rt).expect("the title row's mark").rect;
    assert!(
        last[2] < 70.0 && last[1] < 48.0,
        "and lands small in the title row: {last:?}"
    );
}

#[test]
fn the_hero_card_rises_after_the_mark_begins() {
    let mut rt = open("onboarding/hero", true);
    let has_card = |rt: &Runtime<G>| {
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("stage-card"))
    };
    assert!(!has_card(&rt), "the first frame is the field and the mark alone");
    // Frames that draw something new, over the first second at 120 Hz: the card's entrance.
    let mut last = drawn(&rt);
    let mut moving = Vec::new();
    for n in 0..120 {
        rt.frame(1.0 / 120.0);
        let now = drawn(&rt);
        if now != last {
            moving.push(n);
        }
        last = now;
    }
    assert!(has_card(&rt));
    let before = moving.iter().filter(|&&n| (5..55).contains(&n)).count();
    let during = moving.iter().filter(|&&n| (62..110).contains(&n)).count();
    assert!(before == 0, "it holds while the mark resolves: {moving:?}");
    assert!(during > 30, "then rises from half a second: {moving:?}");
}

// Agents' visuals (V1)
/// The tokens the commander styles agents' HTML with are these tokens: `ftll-visual` holds them
/// as CSS, written by `theme::visual::css_tokens`. `FTLL_BLESS=1` rewrites them after a token
/// changes.
#[test]
fn visuals_wear_the_same_tokens() {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ftll-visual/assets");
    for (dark, file) in [(true, "tokens-dark.css"), (false, "tokens-light.css")] {
        let made = ftll_design::theme::visual::css_tokens(&theme(dark));
        let path = assets.join(file);
        if std::env::var_os("FTLL_BLESS").is_some() {
            std::fs::write(&path, &made).unwrap();
        }
        let kept = std::fs::read_to_string(&path).unwrap();
        assert_eq!(kept, made, "{file} is out of date: run with FTLL_BLESS=1");
    }
    // Amber is "waiting on you": never a series.
    for dark in [true, false] {
        let th = theme(dark);
        for c in ftll_design::theme::visual::series(&th) {
            assert_ne!(c, th.signal);
        }
    }
}
