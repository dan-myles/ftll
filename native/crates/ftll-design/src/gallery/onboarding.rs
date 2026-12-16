//! Onboarding in v3 (DESIGN-v3 section 6.8). The first screen is the hero: the glyph landscape,
//! the FTLL mark resolving out of it, and the first question rising beneath once the mark has
//! begun. Later steps keep the ledger on the left, with the mark shrunk into its title row, and
//! one card on the right with a dither band across its top.

use rune::{El, col, el, row};

use crate::parts::{self, Button, Glyph, Keys, Tone, brand, glyph, key_cap, label, mark, mark_in, ticks};
use crate::theme::Status;
use crate::theme::dither::{self, Place, Spec, id};
use crate::theme::text::{self, line, para};
use crate::theme::{Theme, glass, mark as ftll_mark, motion, radius, size, space};

use super::G;

pub const MACHINE: &str = "stapler";
const SYSTEM: &str = "macOS 27.0, Apple M5 Max, 64 GB";
const VERSION: &str = "FTLL 0.1.0";
/// The hero field's height.
pub const FIELD_H: f32 = 520.0;
/// The onboarding card's width and the ledger's.
const CARD_W: f32 = 720.0;
const LEDGER_W: f32 = 380.0;
/// About how tall a later step's card is, to centre it in a tall window.
const STEP_CARD_H: f32 = 640.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Hero,
    Providers,
    Installing,
    Answered,
}

impl Step {
    pub fn next(self) -> Step {
        match self {
            Step::Hero => Step::Providers,
            Step::Providers => Step::Installing,
            Step::Installing => Step::Answered,
            Step::Answered => Step::Hero,
        }
    }
}

fn option(th: &Theme, chosen: bool, title: &str, detail: &str) -> El {
    let r = row()
        .key(format!("option-{title}"))
        .role("radio")
        .label(title.to_string())
        .hit()
        .w_full()
        .px(space::X5)
        .py(space::X4)
        .gap(space::X4)
        .center_y()
        .radius(radius::CARD)
        .border(1.0, if chosen { th.line_strong } else { th.line })
        .motion(motion::SNAP)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(2.0)
                .child(line(th, title, text::READ_STRONG).color(th.ink))
                .child(para(th, detail, text::UI).color(th.ink2)),
        );
    if chosen {
        ticks(
            glass::lit(th, r).child(glyph(Glyph::Check, th.ink)),
            th.ink2,
            "choice",
        )
    } else {
        motion::hover(r.child(el().size(size::GLYPH, size::GLYPH)), th.hover)
    }
}

fn foot(th: &Theme, primary: El, hint: &str) -> El {
    row()
        .w_full()
        .center_y()
        .gap(space::X3)
        .pt(space::X2)
        .child(primary)
        .child(
            Button::new("Back")
                .tone(Tone::Quiet)
                .keys(Keys::Text("esc"))
                .large()
                .build(th),
        )
        .child(el().grow(1.0))
        .child(para(th, hint, text::UI).color(th.ink3).shrink())
}

fn settings_hint(th: &Theme) -> El {
    row()
        .gap(space::X2)
        .center_y()
        .child(key_cap(th, Keys::Text("⌘,")))
        .child(line(th, "Settings can run this again", text::UI).color(th.ink3))
}

/// The six facts onboarding settles, as the ledger shows them: settled lines with the check and
/// the fact, the current line with what is happening, future lines as their name alone.
fn ledger(th: &Theme, at: usize, running: bool) -> El {
    let doing = [
        "Choosing the construct",
        "Checking OpenCode",
        "Choosing models",
        "Choosing a folder",
        "Sending the first message",
        "Adding a machine, if you want",
    ];
    let lines = [
        ("Construct", "stapler runs your construct"),
        ("Harness", "OpenCode 2.4.6 is ready"),
        ("Models", "13 free models, no account"),
        ("Project", "ftll on main"),
        ("Thread", "big-pickle answered pong"),
        ("Machine", "another machine, if you want one"),
    ];
    col()
        .key("ledger")
        .gap(space::X5)
        .children(lines.iter().enumerate().map(|(i, (name, fact))| {
            let (m, t) = if i < at {
                (
                    mark(th, Status::Done),
                    Some(line(th, *fact, text::UI).color(th.ink2)),
                )
            } else if i == at {
                (
                    if running {
                        mark(th, Status::Running)
                    } else {
                        mark_in(Status::Running, th.ink)
                    },
                    Some(
                        line(
                            th,
                            if running {
                                "Installing OpenCode 2.4.6"
                            } else {
                                doing[i]
                            },
                            text::UI_STRONG,
                        )
                        .color(th.ink),
                    ),
                )
            } else {
                (mark(th, Status::Idle), None)
            };
            row()
                .gap(space::X3)
                .center_y()
                .child(el().w(size::MARK).child(m))
                .child(
                    col()
                        .gap(space::X1)
                        .child(label(th, *name, if i == at { th.ink2 } else { th.ink3 }))
                        .children(t),
                )
        }))
}

pub fn view(th: &Theme, s: &G, win: (f32, f32)) -> El {
    match s.step {
        Step::Hero => hero(th, win, s.polls >= 2),
        step => with_ledger(th, s, step, win),
    }
}

/// The card's width in a window `w` wide, beside the ledger when there is room for both.
fn card_width(w: f32, ledger: bool) -> f32 {
    let room = w - if ledger { LEDGER_W + space::X12 } else { 0.0 } - 2.0 * space::X8;
    CARD_W.min(room)
}

/// Whether a window `w` wide shows the ledger beside the card.
fn shows_ledger(w: f32) -> bool {
    w >= LEDGER_W + CARD_W + space::X12 + 2.0 * space::X8
}

/// A column that scrolls when the window is too short for what it holds, `top` from its top.
fn scroller(e: El, top: f32) -> El {
    col()
        .key("stage-scroll")
        .w_full()
        .h_full()
        .scroll(rune::ScrollSpec { stick_bottom: false })
        .child(col().w_full().items_center().pt(top).pb(space::X12).child(e))
}

/// The first thing FTLL ever shows.
/// `card` is false on the very first frame: the card mounts on the next and rises after
/// `CARD_DELAY`, while the mark resolves.
fn hero(th: &Theme, win: (f32, f32), card: bool) -> El {
    let (w, h) = win;
    let (mark_w, mark_h) = ftll_mark::size(ftll_mark::HERO);
    let mark_top = 130.0_f32.min(h * 0.14);
    // The hole keeps the field quiet under the mark.
    let hole = [
        (w - mark_w) / 2.0 - space::X10,
        mark_top - space::X2,
        mark_w + 2.0 * space::X10,
        mark_h + space::X12,
    ];
    let field = Spec::glyphs(th, 2.0)
        .fade(0.5)
        .hole(hole)
        .reveal(th, motion::FIELD_REVEAL);
    let the_mark = Spec::mark(th, ftll_mark::HERO, motion::MARK_REVEAL);
    let card_body = col()
        .w(card_width(w, false))
        .padding(space::X10)
        .gap(space::X5)
        .child(
            col()
                .w_full()
                .gap(space::X3)
                .child(label(th, "The construct", th.ink3))
                .child(para(th, format!("Make {MACHINE} the construct"), text::HERO).color(th.ink))
                .child(
                    para(
                        th,
                        "The construct holds your projects, captains, memory and keys. Every other machine you add only runs threads for it.",
                        text::READ,
                    )
                    .color(th.ink2)
                    .max_w(600.0),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(space::X3)
                .child(option(th, true, &format!("{MACHINE} runs your construct"), &format!("{SYSTEM}. Everything stays in ~/.ftll on this Mac.")))
                .child(option(th, false, "Connect to a construct you already run", "Paste its pairing link or scan its code.")),
        )
        .child(foot(
            th,
            Button::new("Continue").tone(Tone::Primary).keys(Keys::Return).large().build(th),
            "↑ ↓ to choose",
        ));
    let card = card.then(|| {
        motion::stage_in(
            glass::card_at(th, card_body.key("stage-card"), radius::STAGE),
            motion::CARD_DELAY,
        )
    });
    el().key("onboarding")
        .w_full()
        .h_full()
        .fill(th.base)
        .child(
            dither::slot(th, id::HERO_FIELD, field)
                .absolute(0.0, 0.0)
                .size(w, FIELD_H.min(h * 0.6)),
        )
        .child(
            dither::slot(th, id::HERO_MARK, the_mark)
                .matched("ftll-mark")
                .motion(motion::GLIDE)
                .absolute((w - mark_w) / 2.0, mark_top)
                .size(mark_w, mark_h),
        )
        .child(row().window_drag().absolute(0.0, 0.0).w_full().h(size::BAR))
        .child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h(h - 44.0)
                .child(scroller(col().children(card), (h * 0.33).min(300.0))),
        )
        .child(
            row()
                .absolute(0.0, h - 44.0)
                .w_full()
                .h(44.0)
                .px(space::X8)
                .center_y()
                .gap(space::X2)
                .child(settings_hint(th))
                .child(el().grow(1.0))
                .child(line(th, VERSION, text::FIGURE).color(th.ink3)),
        )
}

fn with_ledger(th: &Theme, s: &G, step: Step, win: (f32, f32)) -> El {
    let ledger_shown = shows_ledger(win.0);
    let (at, running) = match step {
        Step::Providers => (2, false),
        Step::Installing => (1, true),
        _ => (5, false),
    };
    let rail = col()
        .w(LEDGER_W)
        .h_full()
        .pl(space::X12)
        .child(
            row()
                .window_drag()
                .w_full()
                .h(size::BAR)
                .pl(38.0)
                .center_y()
                .child(brand(th)),
        )
        .child(col().grow(1.0).justify_center().child(ledger(th, at, running)))
        .child(row().h(44.0).center_y().child(settings_hint(th)));
    let (band, body) = match step {
        Step::Installing => installing(th, s.pacer.tick()),
        Step::Providers => providers(th),
        _ => answered(th, card_width(win.0, ledger_shown)),
    };
    let card = glass::card_at(
        th,
        col()
            .key(format!("stage-card-{step:?}"))
            .w(card_width(win.0, ledger_shown))
            .clip_rounded(radius::STAGE)
            .child(band)
            .child(
                col()
                    .w_full()
                    .padding(space::X10)
                    .pt(space::X8)
                    .gap(space::X5)
                    .child(body),
            ),
        radius::STAGE,
    );
    let title_row = (!ledger_shown).then(|| {
        row()
            .window_drag()
            .absolute(0.0, 0.0)
            .w_full()
            .h(size::BAR)
            .pl(crate::window::TITLE_INSET)
            .center_y()
            .child(brand(th))
    });
    row()
        .key("onboarding")
        .w_full()
        .h_full()
        .fill(th.base)
        .children(ledger_shown.then_some(rail))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .w(0.0)
                .h_full()
                .pr(if ledger_shown { space::X12 } else { 0.0 })
                .child(scroller(
                    motion::stage_in(card, 0.0),
                    ((win.1 - STEP_CARD_H) / 2.0).max(size::BAR),
                )),
        )
        .children(title_row)
}

fn band(th: &Theme, slot: u32, spec: Spec) -> El {
    parts::band(th, slot, spec.reveal(th, motion::BAND_REVEAL), size::BAND)
}

fn title(th: &Theme, name: &str, hero: &str, lead: &str) -> El {
    col()
        .w_full()
        .gap(space::X3)
        .child(label(th, name, th.ink3))
        .child(para(th, hero, text::HERO).color(th.ink))
        .child(para(th, lead, text::READ).color(th.ink2).max_w(600.0))
}

fn installing(th: &Theme, tick: u64) -> (El, El) {
    let band_el = band(th, id::BAND, Spec::glyphs(th, 2.0).intensity(0.9));
    let step = |s: Status, what: &str, meta: &str| {
        row()
            .w_full()
            .h(size::TOOL_LINE)
            .center_y()
            .gap(space::X3)
            .child(mark(th, s))
            .child(line(th, what, text::UI).color(if s == Status::Idle { th.ink3 } else { th.ink }))
            .child(el().grow(1.0))
            .child(line(th, meta, text::FIGURE).color(th.ink3))
    };
    let body = col()
        .w_full()
        .gap(space::X5)
        .child(title(
            th,
            "The harness",
            "Installing OpenCode 2.4.6",
            "It goes into ~/.ftll/bin and needs no administrator password. Nothing else on this Mac changes.",
        ))
        .child(parts::progress_block(
            th,
            id::PROGRESS,
            0.64,
            true,
            tick,
            "31 of 48 MB",
            "6 s left",
        ))
        .child(
            col()
                .w_full()
                .child(step(
                    Status::Done,
                    "Found release 2.4.6 for darwin-arm64",
                    "github.com",
                ))
                .child(step(Status::Running, "Downloading", "5.1 MB/s"))
                .child(step(Status::Idle, "Check the checksum", ""))
                .child(step(Status::Idle, "Start it and ask its version", "")),
        )
        .child(foot(
            th,
            Button::new("Continue when it finishes").large().build(th),
            "It keeps going if you close this",
        ));
    (band_el, body)
}

fn providers(th: &Theme) -> (El, El) {
    let band_el = band(th, id::BAND, Spec::glyphs(th, 5.0).intensity(0.9));
    let provider = |name: &str, detail: &str, right: El, last: bool| {
        let r = row()
            .w_full()
            .py(space::X4)
            .gap(space::X5)
            .center_y()
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .gap(2.0)
                    .child(line(th, name, text::READ_STRONG).color(th.ink))
                    .child(para(th, detail, text::UI).color(th.ink2)),
            )
            .child(right);
        if last {
            r
        } else {
            r.border_sides(glass::BOTTOM, th.line)
        }
    };
    let body = col()
        .w_full()
        .gap(space::X4)
        .child(title(
            th,
            "Models",
            "Free models work right now",
            "Add your own accounts now or later in Settings. FTLL uses the account you pick and never switches on its own.",
        ))
        .child(
            col()
                .w_full()
                .child(provider("OpenCode free models", "big-pickle, deepseek-v4.1-flash-free, flint-40b-free and 10 more. No account needed.", parts::state(th, Status::Done, "Ready"), false))
                .child(provider("Claude subscription", "Signs in through Claude's own login. Each account keeps its own folder.", Button::new("Sign in").build(th), false))
                .child(provider("API keys", "Anthropic, OpenAI, Google, OpenRouter and the rest. Several keys per provider.", Button::new("Add a key").build(th), true)),
        )
        .child(foot(
            th,
            Button::new("Continue with free models").tone(Tone::Primary).keys(Keys::Return).large().build(th),
            "",
        ));
    (band_el, body)
}

fn answered(th: &Theme, width: f32) -> (El, El) {
    let (mark_w, _) = ftll_mark::size(ftll_mark::BAND);
    let field = Spec::field(th, 9.0)
        .intensity(0.85)
        .place(Place::Onboarding)
        .hole([
            (width - mark_w) / 2.0 - space::X10,
            30.0,
            mark_w + 2.0 * space::X10,
            90.0,
        ])
        .reveal(th, motion::BAND_REVEAL);
    let band_el = el()
        .key("band-answered")
        .w_full()
        .h(150.0)
        .border_sides(glass::BOTTOM, th.line)
        .child(
            dither::slot(th, id::BAND, field)
                .absolute(0.0, 0.0)
                .w_full()
                .h_full(),
        )
        .child(
            dither::slot(th, id::BAND_MARK, Spec::mark(th, ftll_mark::BAND, 0.0))
                .absolute(0.0, 0.0)
                .w_full()
                .h_full(),
        );
    let exchange = col()
        .w_full()
        .gap(space::X3)
        .child(
            row().w_full().justify_end().child(
                glass::well(th, row(), radius::CARD)
                    .px(space::X4)
                    .py(space::X2)
                    .child(line(th, "Reply with exactly: pong", text::READ).color(th.ink)),
            ),
        )
        .child(line(th, "pong", text::READ_STRONG).color(th.ink))
        .child(
            line(
                th,
                "opencode/big-pickle on stapler, 1.2 s, 41 tokens",
                text::FIGURE,
            )
            .color(th.ink3),
        );
    let body = col()
        .w_full()
        .gap(space::X5)
        .child(title(
            th,
            "The first thread",
            "Your first thread answered",
            "That was a real reply from big-pickle, running through OpenCode on stapler.",
        ))
        .child(exchange)
        .child(foot(
            th,
            Button::new("Open FTLL")
                .tone(Tone::Primary)
                .keys(Keys::Return)
                .large()
                .build(th),
            "Or add another machine first",
        ));
    (band_el, body)
}
