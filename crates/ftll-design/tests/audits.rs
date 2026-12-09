use ftll_design::audit::render;
use ftll_design::theme::{Theme, glass, motion, text};
use rune::{App, AppSpec, Cx, El, Env, Key, KeyEvent, Runtime, ScrollSpec, Transition, Tx, col, el, row};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Probe {
    FourBars,
    TwoFloats,
    FullWindowFloat,
    TranslucentCard,
    ScaledAncestor,
    FadingAncestor,
    WideBlur,
    ElementBlur,
    BlurTransition { shown: bool },
    BareFloatTint,
    OneBar,
    ExitingFloat { second: bool },
    SpillInScroll,
    ScrolledOut,
    CutToAGlyph,
    TextPastItsBox,
    LostAcrossVerticalScroll,
    LostAcrossHorizontalScroll,
}

fn th() -> Theme {
    Theme::new(true)
}

fn view(p: &Probe, _: &mut Cx<Probe>) -> El {
    let th = th();
    let bar = |key: &str, w: f32, h: f32| glass::bar(&th, el().key(key.to_string()).size(w, h));
    match *p {
        Probe::FourBars => col().children((0..4).map(|i| bar(&format!("bar{i}"), 100.0, 30.0))),
        Probe::TwoFloats => col()
            .children((0..2).map(|i| glass::float(&th, el().key(format!("float{i}")).size(100.0, 100.0)))),
        Probe::FullWindowFloat => glass::float(&th, el().key("float").w_full().h_full()),
        Probe::TranslucentCard => glass::card(&th, el().key("card").size(200.0, 200.0)).opacity(0.5),
        Probe::ScaledAncestor => el().key("scaled").scale(0.9).child(bar("bar", 200.0, 30.0)),
        Probe::FadingAncestor => el().key("fading").opacity(0.5).child(bar("bar", 200.0, 30.0)),
        Probe::WideBlur => col().children((0..3).map(|i| bar(&format!("bar{i}"), 500.0, 100.0))),
        Probe::ElementBlur => el().key("blurred").size(100.0, 100.0).fill(th.card).blur(4.0),
        Probe::BlurTransition { shown } => col().children(shown.then(|| {
            el().key("entering")
                .size(100.0, 100.0)
                .fill(th.card)
                .motion(motion::SETTLE)
                .transition(Transition::blur(8.0))
        })),
        Probe::BareFloatTint => el().key("bare").size(200.0, 200.0).fill(th.float),
        Probe::OneBar => el().child(bar("bar", 200.0, 30.0)),
        Probe::ExitingFloat { second } => {
            col()
                .gap(20.0)
                .children((0..2).filter(|&i| i == 0 || second).map(|i| {
                    glass::float(&th, el().size(200.0, 100.0))
                        .key(format!("float{i}"))
                        .motion(motion::SETTLE)
                        .transition(Transition::opacity())
                }))
        }
        Probe::SpillInScroll => col()
            .key("scroller")
            .size(300.0, 200.0)
            .scroll(ScrollSpec { stick_bottom: false })
            .child(glass::card(
                &th,
                el().key("card")
                    .size(180.0, 80.0)
                    .child(text::line(&th, "a line far wider than its card", text::UI).absolute(150.0, 10.0)),
            )),
        Probe::ScrolledOut => col()
            .key("scroller")
            .size(300.0, 200.0)
            .scroll(ScrollSpec { stick_bottom: false })
            .children((0..30).map(|i| text::line(&th, format!("Row {i}"), text::UI).h(24.0))),
        Probe::CutToAGlyph => col().child(
            row().w(300.0).child(el().w(290.0).h(20.0)).child(
                text::clipped(&th, "Outbox answers reach the captain", text::UI)
                    .shrink()
                    .min_w(0.0),
            ),
        ),
        Probe::LostAcrossVerticalScroll => col()
            .key("scroller")
            .size(300.0, 200.0)
            .scroll(ScrollSpec { stick_bottom: false })
            .child(glass::card(
                &th,
                el().key("card")
                    .size(180.0, 80.0)
                    .clip_rounded(8.0)
                    .child(text::line(&th, "Lost to the right of its card", text::UI).absolute(310.0, 10.0)),
            )),
        Probe::LostAcrossHorizontalScroll => {
            col()
                .key("scroller")
                .size(300.0, 200.0)
                .scroll_x()
                .child(glass::card(
                    &th,
                    el().key("card")
                        .size(180.0, 80.0)
                        .clip_rounded(8.0)
                        .child(text::line(&th, "Lost below its card", text::UI).absolute(10.0, 100.0)),
                ))
        }
        Probe::TextPastItsBox => {
            col().child(row().child(text::line(&th, "Two files, twelve lines added", text::UI).w(60.0)))
        }
    }
}

fn show(p: &mut Probe, _: &KeyEvent, _: &mut Tx) -> bool {
    *p = match *p {
        Probe::ExitingFloat { .. } => Probe::ExitingFloat { second: false },
        _ => Probe::BlurTransition { shown: true },
    };
    true
}

fn runtime(p: Probe, size: (f32, f32)) -> Runtime<Probe> {
    let spec = AppSpec {
        on_key: Some(show),
        ..AppSpec::new("probe", size, || Probe::OneBar, view)
    };
    let mut rt = App::new(spec).headless_runtime(size, Env::new(true, 2.0));
    rt.state = p;
    rt.invalidate();
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(1.0);
    rt
}

fn problems(p: Probe, size: (f32, f32)) -> Vec<String> {
    let rt = runtime(p, size);
    render::lint(&th(), &rt.elements(), size, false)
        .iter()
        .map(ToString::to_string)
        .collect()
}

fn assert_caught(p: Probe, size: (f32, f32), expected: &str) {
    let found = problems(p, size);
    assert!(
        found.iter().any(|f| f.contains(expected)),
        "expected {expected:?}, got {found:?}"
    );
}

const WINDOW: (f32, f32) = (1440.0, 900.0);

#[test]
fn four_persistent_bars_are_one_too_many() {
    assert_caught(Probe::FourBars, WINDOW, "4 persistent surfaces blur, more than 3");
}

#[test]
fn two_transient_floats_at_once_are_one_too_many() {
    assert_caught(
        Probe::TwoFloats,
        WINDOW,
        "2 transient surfaces blur at once, more than 1",
    );
}

#[test]
fn a_float_filling_the_window_is_caught() {
    assert_caught(
        Probe::FullWindowFloat,
        WINDOW,
        "of the window; glass floats, it never fills it",
    );
}

#[test]
fn a_translucent_content_card_is_caught() {
    assert_caught(
        Probe::TranslucentCard,
        WINDOW,
        "is a content card drawn translucent",
    );
}

#[test]
fn a_fading_ancestor_under_glass_is_caught_and_a_scaled_one_is_not() {
    assert_caught(Probe::FadingAncestor, WINDOW, "blurs inside the fading ancestor");
    assert_eq!(problems(Probe::ScaledAncestor, WINDOW), Vec::<String>::new());
}

#[test]
fn persistent_blur_is_priced_against_the_actual_window() {
    assert_caught(
        Probe::WideBlur,
        (900.0, 600.0),
        "persistent blur covers 27.8% of the 900x600 window",
    );
    assert_eq!(problems(Probe::OneBar, (900.0, 600.0)), Vec::<String>::new());
}

#[test]
fn element_blur_is_caught_at_rest_and_on_entry_frames() {
    assert_caught(Probe::ElementBlur, WINDOW, "blurs its own content");
    let mut rt = runtime(Probe::BlurTransition { shown: false }, WINDOW);
    rt.key(KeyEvent {
        key: Key::Text("b".into()),
        mods: Default::default(),
    });
    let mut caught = false;
    for _ in 0..6 {
        rt.frame(1.0 / 60.0);
        caught |= render::lint(&th(), &rt.elements(), WINDOW, false)
            .iter()
            .any(|p| p.what.contains("blurs its own content"));
    }
    assert!(caught, "a Transition::blur entrance is caught while it plays");
}

#[test]
fn the_float_tint_without_its_blur_is_caught() {
    assert_caught(Probe::BareFloatTint, WINDOW, "has the float tint but no blur");
}

fn press(rt: &mut Runtime<Probe>) {
    rt.key(KeyEvent {
        key: Key::Text("x".into()),
        mods: Default::default(),
    });
}

#[test]
fn exiting_glass_counts_against_the_blur_budget_while_it_shows() {
    let mut rt = runtime(Probe::ExitingFloat { second: true }, WINDOW);
    press(&mut rt);
    let mut caught = 0;
    let mut exiting_frames = 0;
    for _ in 0..8 {
        rt.frame(1.0 / 60.0);
        let els = rt.elements();
        if els
            .iter()
            .any(|e| e.exiting && e.backdrop_blur > 0.0 && e.opacity > 0.0)
        {
            exiting_frames += 1;
            caught += render::lint(&th(), &els, WINDOW, false)
                .iter()
                .any(|p| p.what.contains("2 transient surfaces blur at once")) as usize;
        }
    }
    assert!(exiting_frames > 0, "the second float plays an exit");
    assert_eq!(caught, exiting_frames, "every frame it still shows is counted");
}

fn layout_problems(p: Probe) -> Vec<String> {
    let size = (500.0, 400.0);
    let rt = runtime(p, size);
    render::layout(&rt.elements(), size)
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn a_vertical_scroller_does_not_excuse_a_horizontal_spill() {
    let found = layout_problems(Probe::SpillInScroll);
    assert!(
        found.iter().any(|f| f.contains("spills out of its surface")),
        "{found:?}"
    );
}

#[test]
fn rows_scrolled_out_of_a_vertical_scroller_are_fine() {
    assert_eq!(layout_problems(Probe::ScrolledOut), Vec::<String>::new());
}

#[test]
fn text_cut_to_less_than_a_glyph_is_caught() {
    let found = layout_problems(Probe::CutToAGlyph);
    assert!(
        found
            .iter()
            .any(|f| f.contains("narrower than one glyph and an ellipsis")),
        "{found:?}"
    );
}

#[test]
fn text_drawing_past_its_box_is_caught() {
    let found = layout_problems(Probe::TextPastItsBox);
    assert!(found.iter().any(|f| f.contains("pt of text in")), "{found:?}");
}

#[test]
fn text_clipped_away_across_a_scroll_is_caught_on_either_axis() {
    for probe in [Probe::LostAcrossVerticalScroll, Probe::LostAcrossHorizontalScroll] {
        let found = layout_problems(probe);
        assert!(
            found
                .iter()
                .any(|f| f.contains("is clipped away across its scroll")),
            "{found:?}"
        );
    }
}
