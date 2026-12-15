use ftll_design::gallery::{self, G, SCENES};
use ftll_design::parts::{self, Answer, Button};
use ftll_design::theme::{Theme, over};
use rune::{App, AppSpec, Cx, El, ElementInfo, Env, Runtime};

#[test]
fn change_meter_splits_its_eight_cells_by_the_file_counts() {
    for dark in [true, false] {
        let th = Theme::new(dark);
        for (added, removed, green) in [
            (1, 1, 4),
            (172, 0, 8),
            (38, 54, 3),
            (0, 12, 0),
            (1, u32::MAX, 1),
            (0, 0, 0),
        ] {
            let mut rt = Runtime::new(
                (dark, added, removed),
                |&(dark, a, d), _| parts::change_ratio(&Theme::new(dark), a, d),
                (80.0, 16.0),
                Env::new(dark, 2.0),
            );
            rt.frame(0.0);
            let cells: Vec<_> = rt
                .elements()
                .iter()
                .map(|e| e.fill)
                .filter(|c| c.a > 0.0)
                .collect();
            let mut expected = [if removed == 0 { th.line } else { th.fail }; 8];
            expected[..green].fill(th.ok);
            assert_eq!(cells, expected, "dark={dark}, +{added} -{removed}");
        }
    }
}

#[derive(Clone, Copy)]
enum Ask {
    Typed,
    NoOptions,
    StaleChoice,
    Chosen,
    Wrote,
    Lit,
}

const ONE: &[(&str, &str)] = &[("Only option", "The one choice left.")];

fn view(a: &Ask, _: &mut Cx<Ask>) -> El {
    let th = Theme::new(true);
    let submit = Some(Button::new("Answer").build(&th));
    let card = match *a {
        Ask::Typed => parts::question_card(
            &th,
            "What should it be called?",
            &[],
            Answer::Pending {
                chosen: None,
                typed: true,
            },
            None,
            submit,
            |_, o| o,
        ),
        Ask::NoOptions => parts::question_card(
            &th,
            "What should it be called?",
            &[],
            Answer::Pending {
                chosen: None,
                typed: false,
            },
            None,
            submit,
            |_, o| o,
        ),
        Ask::StaleChoice => parts::question_card(
            &th,
            "Which one?",
            ONE,
            Answer::Pending {
                chosen: Some(1),
                typed: false,
            },
            None,
            submit,
            |_, o| o,
        ),
        Ask::Chosen => parts::question_card(
            &th,
            "Which one?",
            &[],
            Answer::Chose("Only option"),
            None,
            submit,
            |_, o| o,
        ),
        Ask::Wrote => parts::question_card(
            &th,
            "What should it be called?",
            ONE,
            Answer::Wrote("Outbox delivery"),
            None,
            submit,
            |_, o| o,
        ),
        Ask::Lit => parts::question_card(
            &th,
            "Which one?",
            ONE,
            Answer::Pending {
                chosen: Some(0),
                typed: false,
            },
            None,
            submit,
            |_, o| o,
        ),
    };
    rune::col().w(640.0).child(card)
}

fn render(a: Ask) -> Vec<ElementInfo> {
    let mut rt = App::new(AppSpec::new("question", (720.0, 480.0), || Ask::NoOptions, view))
        .headless_runtime((720.0, 480.0), Env::new(true, 2.0));
    rt.state = a;
    rt.invalidate();
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(1.0);
    rt.elements()
}

fn shows(els: &[ElementInfo], text: &str) -> bool {
    els.iter().any(|e| e.text.as_deref() == Some(text))
}

#[test]
fn a_question_with_no_options_asks_for_words() {
    let els = render(Ask::NoOptions);
    assert!(shows(&els, "Or answer in your own words"));
    assert!(
        !shows(&els, "Answer"),
        "nothing is lit, so there's nothing to submit"
    );
}

#[test]
fn a_stale_choice_lights_nothing_and_invents_nothing() {
    let els = render(Ask::StaleChoice);
    assert!(!shows(&els, "Answer"), "the lit index no longer exists");
    assert!(
        !els.iter()
            .any(|e| e.text.as_deref().is_some_and(|t| t.starts_with("You ")))
    );
}

#[test]
fn a_given_answer_reports_exactly_what_was_given() {
    assert!(
        shows(&render(Ask::Chosen), "You chose Only option"),
        "an answer carries its own text"
    );
    assert!(shows(&render(Ask::Wrote), "You answered: Outbox delivery"));
}

#[test]
fn a_lit_option_offers_submit() {
    assert!(shows(&render(Ask::Lit), "Answer"));
}

#[test]
fn an_answer_in_your_own_words_offers_submit() {
    assert!(
        shows(&render(Ask::Typed), "Answer"),
        "typed words can be sent with no option lit"
    );
}

#[test]
fn the_kit_dialog_is_opaque_since_it_cannot_blur() {
    let th = Theme::new(true);
    let setter = SCENES
        .iter()
        .find(|(n, _)| *n == "kit/dialog/open")
        .expect("scene")
        .1;
    let mut rt: Runtime<G> = gallery::app(G::default, Default::default())
        .headless_runtime(gallery::size("kit/dialog/open"), Env::new(true, 2.0));
    setter(&mut rt.state);
    rt.invalidate();
    rt.frame(0.0);
    rt.settle_all();
    rt.frame(1.0);
    let els = rt.elements();
    let surface = over(th.float, th.base);
    let panel = els
        .iter()
        .find(|e| {
            e.fill.a > 0.0
                && (e.fill.r - surface.r).abs() < 0.01
                && (e.fill.g - surface.g).abs() < 0.01
                && e.rect[2] > 200.0
        })
        .expect("the dialog panel is drawn in the opaque float surface");
    assert_eq!(panel.fill.a, 1.0, "nothing beneath shows through the dialog");
    assert!(!els.iter().any(|e| e.backdrop_blur == 0.0
        && e.fill.a < 1.0
        && e.fill.a > 0.0
        && (e.fill.a - th.float.a).abs() < 0.01
        && (e.fill.r - th.float.r).abs() < 0.01));
}

const PROJECT_TABS: [&str; 7] = [
    "Overview",
    "Board",
    "Threads",
    "Captains",
    "Artifacts",
    "Memory",
    "Automations",
];

fn tabs_view(s: &(usize, f32), _: &mut Cx<(usize, f32)>) -> El {
    let th = Theme::new(true);
    rune::col().w(s.1).items_start().child(parts::tabs_within(
        &th,
        "tabs",
        &PROJECT_TABS,
        s.0,
        s.1,
        |_, tab| tab,
        |more, _| more,
    ))
}

#[test]
fn overflow_tabs_stay_within_their_width_whichever_is_selected() {
    let th = Theme::new(true);
    let mut failures = Vec::new();
    for width in [140.0, 200.0, 260.0, 320.0, 400.0, 450.0, 500.0, 560.0, 700.0] {
        for (on, name) in PROJECT_TABS.iter().enumerate() {
            let mut rt = App::new(AppSpec::new("tabs", (900.0, 200.0), || (0, 400.0), tabs_view))
                .headless_runtime((900.0, 200.0), Env::new(true, 2.0));
            rt.state = (on, width);
            rt.invalidate();
            rt.frame(0.0);
            rt.settle_all();
            rt.frame(1.0);
            let els = rt.elements();
            let right = els
                .iter()
                .filter(|e| e.role == "tab" || e.key.as_deref() == Some("tabs-more"))
                .map(|e| e.rect[0] + e.rect[2])
                .fold(0.0, f32::max);
            if right > width + 0.5 {
                failures.push(format!("selected {on} in {width}: right edge {right}"));
            }
            let fit = parts::tab_fit(&th, &PROJECT_TABS, on, width);
            let reachable = fit.shown.len() + fit.hidden.len() == PROJECT_TABS.len();
            let selected_shown = fit.shown.is_empty() || fit.shown.contains(&on);
            if !reachable || !selected_shown {
                failures.push(format!("selected {on} in {width}: {fit:?}"));
            }
            let labelled = els.iter().any(|e| {
                e.role == "tab" && e.label.as_deref() == Some(*name)
                    || e.key.as_deref() == Some("tabs-more") && e.label.as_deref() == Some(*name)
            });
            if !labelled {
                failures.push(format!("selected {on} in {width}: its name is not shown"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[derive(Default)]
struct Wired {
    chosen: Option<usize>,
    answer: rune::TextEdit,
    draft: rune::TextEdit,
}

fn wired_view(s: &Wired, _: &mut Cx<Wired>) -> El {
    let th = Theme::new(true);
    let field = parts::question_field(&th, &s.answer).on_edit(|s: &mut Wired| &mut s.answer);
    let editor = parts::composer_field(&th, &s.draft, "Ask anything").on_edit(|s: &mut Wired| &mut s.draft);
    rune::col()
        .w(640.0)
        .child(parts::question_card(
            &th,
            "Which one?",
            ONE,
            Answer::Pending {
                chosen: s.chosen,
                typed: !s.answer.text.is_empty(),
            },
            Some(field),
            None,
            |i, option| option.on_press(move |s: &mut Wired| s.chosen = Some(i)),
        ))
        .child(parts::composer(
            &th,
            parts::Composer {
                placeholder: "Ask anything",
                value: "",
                state: parts::ComposerState::Idle,
                editor: Some(editor),
                above: vec![],
                pickers: vec![],
                send: parts::send_button(&th, false, true),
            },
        ))
}

fn type_into(rt: &mut Runtime<Wired>, key: &str, text: &str) {
    rt.click(key);
    rt.frame(1.0 / 60.0);
    for c in text.chars() {
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(c.to_string()),
            mods: Default::default(),
        });
        rt.frame(1.0 / 60.0);
    }
}

#[test]
fn the_question_and_composer_slots_reach_the_host() {
    let mut rt = App::new(AppSpec::new("wired", (720.0, 640.0), Wired::default, wired_view))
        .headless_runtime((720.0, 640.0), Env::new(true, 2.0));
    rt.frame(0.0);
    rt.click("option-Only option");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.chosen, Some(0), "pressing an option reaches the host");
    type_into(&mut rt, "question-own-words", "Ship it");
    assert_eq!(
        rt.state.answer.text, "Ship it",
        "the free-text field edits the host's text"
    );
    type_into(&mut rt, "composer-field", "Run the tests");
    assert_eq!(
        rt.state.draft.text, "Run the tests",
        "the composer edits the host's draft"
    );
}
