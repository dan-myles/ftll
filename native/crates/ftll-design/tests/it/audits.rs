use ftll_design::audit::render;
use ftll_design::theme::dither::{self, Spec};
use ftll_design::theme::{Theme, blur, glass, icon, motion, text};
use rune::{
    App, AppSpec, Cx, El, Env, Key, KeyEvent, LoopSpec, Runtime, ScrollSpec, Transition, Tx, col, el, row,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Probe {
    BlurredBar,
    TextOverDither,
    TextOnACardOverDither,
    TextInAHole,
    WideDither,
    TrackedText,
    Looping,
    TwoFloats,
    FullWindowFloat,
    TranslucentCard,
    ScaledAncestor,
    FadingAncestor,
    ElementBlur,
    BlurTransition { shown: bool },
    BareFloatTint,
    SharpForm,
    OneBar,
    ExitingFloat { second: bool },
    SpillInScroll,
    MenuAboveComposer,
    ScrolledOut,
    CutToAGlyph,
    TextPastItsBox,
    LostAcrossVerticalScroll,
    LostAcrossHorizontalScroll,
    MonoLabel,
    OffSizeIcon,
    TextUnderPanel,
}

fn th() -> Theme {
    Theme::new(true)
}

fn view(p: &Probe, _: &mut Cx<Probe>) -> El {
    let th = th();
    let bar = |key: &str, w: f32, h: f32| glass::bar(&th, el().key(key.to_string()).size(w, h));
    let field = |id: u32, spec: Spec| dither::slot(&th, id, spec).absolute(0.0, 0.0).size(400.0, 200.0);
    match *p {
        Probe::SharpForm => glass::sheet(&th, el().key("sheet").size(240.0, 120.0))
            .backdrop_blur(0.0)
            .child(el().role("dialog").size(200.0, 100.0)),
        Probe::BlurredBar => bar("bar", 200.0, 30.0).backdrop_blur(blur::FLOAT),
        Probe::TextOverDither => el()
            .size(400.0, 200.0)
            .child(field(9001, Spec::field(&th, 1.0)))
            .child(text::line(&th, "Read me", text::UI).absolute(20.0, 20.0)),
        Probe::TextOnACardOverDither => el()
            .size(400.0, 200.0)
            .child(field(9002, Spec::field(&th, 1.0)))
            .child(glass::card(
                &th,
                el().absolute(10.0, 10.0)
                    .size(200.0, 80.0)
                    .child(text::line(&th, "Read me", text::UI).absolute(10.0, 10.0)),
            )),
        Probe::TextInAHole => el()
            .size(400.0, 200.0)
            .child(field(9003, Spec::field(&th, 1.0).hole([0.0, 0.0, 200.0, 60.0])))
            .child(text::line(&th, "Read me", text::UI).absolute(20.0, 20.0)),
        Probe::WideDither => col().child(dither::slot(&th, 9004, Spec::field(&th, 1.0)).size(1440.0, 200.0)),
        Probe::TrackedText => rune::text("SPACED OUT").font(text::UI.tracking(1.0)),
        // Section names use Geist, even alongside figures.
        Probe::MonoLabel => rune::text("Projects")
            .trace_name(text::LABEL_TRACE)
            .font(text::UI.mono()),
        Probe::OffSizeIcon => rune::icon(&icon::FOLDER, 18.0).color(th.ink),
        // A line of the column running on under a docked pane.
        Probe::TextUnderPanel => el()
            .size(600.0, 200.0)
            .child(
                rune::text("A line that runs on under the docked panel beside it")
                    .font(text::READ)
                    .nowrap(),
            )
            .child(
                el().key("side-pane")
                    .absolute(200.0, 0.0)
                    .size(400.0, 200.0)
                    .fill(th.base),
            ),
        Probe::Looping => el()
            .size(20.0, 20.0)
            .fill(th.ink)
            .looping(LoopSpec::opacity(2.0, 0.0, 0.2, 1.0)),
        Probe::TwoFloats => col()
            .children((0..2).map(|i| glass::float(&th, el().key(format!("float{i}")).size(100.0, 100.0)))),
        Probe::FullWindowFloat => glass::float(&th, el().key("float").w_full().h_full()),
        Probe::TranslucentCard => glass::card(&th, el().key("card").size(200.0, 200.0)).opacity(0.5),
        Probe::ScaledAncestor => el()
            .key("scaled")
            .scale(0.9)
            .child(glass::float(&th, el().key("float").size(200.0, 100.0))),
        Probe::FadingAncestor => el()
            .key("fading")
            .opacity(0.5)
            .child(glass::float(&th, el().key("float").size(200.0, 100.0))),
        Probe::ElementBlur => el().key("blurred").size(100.0, 100.0).fill(th.raised).blur(4.0),
        Probe::BlurTransition { shown } => col().children(shown.then(|| {
            el().key("entering")
                .size(100.0, 100.0)
                .fill(th.raised)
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
        Probe::MenuAboveComposer => el().size(360.0, 200.0).child(glass::card(
            &th,
            el().key("composer")
                .absolute(0.0, 100.0)
                .size(360.0, 100.0)
                .child(glass::submenu(
                    &th,
                    el().key("mode-menu")
                        .absolute(8.0, -80.0)
                        .size(240.0, 76.0)
                        .radius(0.0)
                        .child(text::line(&th, "Inside menu", text::UI).absolute(8.0, 8.0))
                        .child(text::line(&th, "Over composer", text::UI).absolute(8.0, 84.0)),
                )),
        )),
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
fn a_blurred_bar_is_caught() {
    assert_eq!(
        [glass::TOP, glass::RIGHT, glass::BOTTOM, glass::LEFT],
        [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., 1.],
        ],
        "Rune border_sides uses top, right, bottom, left order"
    );
    assert_caught(Probe::BlurredBar, WINDOW, "is a persistent surface that blurs");
    assert_caught(
        Probe::BlurredBar,
        WINDOW,
        "1 persistent surfaces blur, more than 0",
    );
    assert_eq!(problems(Probe::OneBar, WINDOW), Vec::<String>::new());
}

#[test]
fn text_over_dither_is_caught_unless_a_card_or_a_hole_is_between() {
    assert_caught(Probe::TextOverDither, WINDOW, "sits over the dither slot");
    assert_eq!(
        problems(Probe::TextOnACardOverDither, WINDOW),
        Vec::<String>::new()
    );
    assert_eq!(problems(Probe::TextInAHole, WINDOW), Vec::<String>::new());
}

#[test]
fn dither_over_a_tenth_of_the_window_is_caught() {
    assert_caught(
        Probe::WideDither,
        WINDOW,
        "in-app dither covers 22.2% of the window",
    );
}

#[test]
fn tracked_capitals_are_caught() {
    assert_caught(Probe::TrackedText, WINDOW, "keep labels and captions untracked");
}

#[test]
fn a_loop_is_caught() {
    assert_caught(Probe::Looping, WINDOW, "1 elements loop, more than 0");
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
    assert_caught(
        Probe::SharpForm,
        WINDOW,
        "translucent glass without its rated tint and blur",
    );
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
fn a_square_menus_text_must_stay_above_the_composer_inside_its_own_bounds() {
    let found = layout_problems(Probe::MenuAboveComposer);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("Over composer")
            && found[0].contains("spills out of its surface")
            && found[0].contains("composer/mode-menu"),
        "{found:?}"
    );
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

#[test]
fn a_mono_section_label_and_an_off_size_icon_are_caught() {
    assert_caught(Probe::MonoLabel, WINDOW, "is a section label in mono");
    assert_caught(Probe::OffSizeIcon, WINDOW, "off the icon sizes");
}

#[test]
fn text_under_a_docked_panel_is_caught() {
    let mut rt = Runtime::new(Probe::TextUnderPanel, view, WINDOW, Env::new(true, 2.0));
    rt.frame(0.0);
    let found = render::under_panel(&rt.elements());
    assert!(
        found
            .iter()
            .any(|p| p.to_string().contains("runs under the docked panel")),
        "{found:?}"
    );
}
