//! How onboarding looks: one flat window. On the left, a panel printed with the theme's
//! photograph (the Pillars of Creation in dark, Sounion in light), as the app's own sidebar is;
//! the welcome opens it wide with the FTLL mark resolving over it, and from the first step it is
//! a sidebar holding the ledger: each step, and once settled, the fact it settled. On the right,
//! the step on the plain ground: a label, a title, a sentence or two, what the step shows, and
//! one foot row (the filled action with ↵, Back with esc, Skip with ⌘. where it is safe).
//!
//! Dither never lies under text: the photograph's rows lay their wash, the step's side is plain.
//! Nothing moves at rest: the mark's resolve and the panel's glide run on the display's clock and
//! stop; live dither steps at 12 fps only while a command runs.

use ftll_design::theme::{backdrop, logo, mark as ftll_mark};
use ftll_protocol::executor::{self, PINNED};
use ftll_protocol::setup::{Check, Fix, Found, Step, Verdict};
use rune::{El, Tx, col, el, row};

use super::{Tools, count, executor_running, machine};
use crate::app::State;
use crate::theme::dither::{self, Spec, id};
use crate::theme::parts::{self, Button, Keys, Look, Tone};
use crate::theme::{self, Status, Theme, glass, motion, radius, size, space, text};

/// The ledger panel's width on every step but the first and last.
pub const PANEL: f32 = size::SIDEBAR;
/// The welcome's and the last step's panel: about half the window.
fn wide(w: f32) -> f32 {
    (w * 0.46).clamp(420.0, 700.0)
}
/// The step's column: it never runs wider than this.
const COLUMN: f32 = 600.0;
/// The foot hint's centre line, from the window's foot.
const FOOT_CENTRE: f32 = space::X5 + 11.0;
/// The seconds counter's box.
const SECONDS_W: f32 = 48.0;
/// Where the slots this view draws live in the dither registry: past the app's own.
const SLOT_MARK: u32 = id::HERO_MARK;
const SLOT_PROGRESS: u32 = id::HOST;

/// The ledger's lines, in order, with what each says while it is the step.
const LINES: [(Step, &str, &str); 6] = [
    (Step::Commander, "Commander", "Choosing the commander"),
    (Step::Agent, "Agent", "Checking OpenCode"),
    (Step::Import, "Your setup", "Choosing what to bring"),
    (Step::Tools, "Tools", "Choosing how tools run"),
    (Step::Project, "First project", "Choosing a folder"),
    (Step::Machines, "Other machines", "Adding one, if you want"),
];

pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let (w, h) = window;
    let ob = &s.onboarding;
    let opened = matches!(ob.step, Step::Welcome | Step::Done);
    let panel_w = if opened { wide(w) } else { PANEL };
    let body = match ob.step {
        Step::Welcome => welcome(s, th, w - panel_w),
        step => stepped(s, th, step, w - panel_w),
    };
    row()
        .key("onboarding")
        .w_full()
        .h_full()
        .fill(th.base)
        .child(panel(s, th, panel_w, (w, h)))
        .child(
            col()
                .key("onboarding-main")
                .grow(1.0)
                .shrink()
                .w(0.0)
                .h_full()
                .child(row().window_drag().w_full().h(size::BAR))
                .child(body),
        )
        .children(ftll_design::window::stand_ins())
        // Fleet UI: "Connect to a commander" opens over the Commander step.
        .children(crate::machines::dialogs::view(s, th))
}

/// The photograph panel. Its picture is printed once at the wide width and clipped, so the glide
/// between widths re-renders nothing.
fn panel(s: &State, th: &Theme, panel_w: f32, (w, h): (f32, f32)) -> El {
    let ob = &s.onboarding;
    let b = backdrop::Backdrop::Default;
    let picture = backdrop::view(b, s.appearance.look.frost, th, wide(w), h);
    // The wash is solved from the base theme, as the sidebar's is (#38).
    let glass_th = th.on_glass();
    let glass_th = match backdrop::row_wash(b, th) {
        Some(wash) => glass_th.with_row_ground(wash),
        None => glass_th,
    };
    let gt = &glass_th;
    let (fade, inner) = match ob.step {
        Step::Welcome | Step::Done => (None, mark_over(th, h, ob.step == Step::Done)),
        // The ledger sits on one sheet from the wordmark down, its top fading into the picture,
        // as the app's sidebar list does.
        _ => (theme::sheet_fade(gt, size::BAR), ledger(s, gt)),
    };
    col()
        .key("onboarding-panel")
        .w(panel_w)
        .h_full()
        .clip_rounded(0.0)
        .fill(th.panel)
        .border_sides(glass::RIGHT, th.line)
        .motion(motion::GLIDE)
        .child(picture)
        .children(fade)
        .child(row().window_drag().w_full().h(size::BAR))
        .child(inner)
}

/// The mark, resolving out of Bayer noise over the picture where its Haze has faded to the
/// ground: 1.1 s on the display's clock, then still. The last step shows it settled.
fn mark_over(th: &Theme, h: f32, settled: bool) -> El {
    let px = ftll_mark::BAND;
    let (mw, mh) = ftll_mark::size(px);
    let reveal = if settled { 0.0 } else { motion::MARK_REVEAL };
    // Signed in the lower left, like a plate under a print, where the Haze has faded it to ground,
    // on the centre line of the foot hint across the window.
    let top = h - FOOT_CENTRE - mh / 2.0 - size::BAR;
    col().w_full().grow(1.0).child(
        dither::slot(th, SLOT_MARK, Spec::mark(th, px, reveal))
            .key("onboarding-mark")
            .role("img")
            .label("FTLL")
            // Room around the mark keeps its loose dither and its wake whole; the shader sets the
            // mark at the slot's left.
            .absolute(space::X10, top - space::X5)
            .size(mw + 2.0 * space::X5, mh + 2.0 * space::X5),
    )
}

/// The ledger: the wordmark, then one row per step: settled ones with their fact, the current one
/// lit, the rest their name alone. At the foot, how to leave and come back.
fn ledger(s: &State, th: &Theme) -> El {
    let ob = &s.onboarding;
    let lines = ledger_lines();
    let at = lines.iter().position(|(step, _)| match step {
        None => false,
        Some(step) => *step == ob.step,
    });
    let rows = lines.into_iter().enumerate().map(|(i, (step, name))| {
        let fact = match step {
            Some(step) => ob.fact(step),
            None => None,
        };
        let current = Some(i) == at;
        let (status, second) = if current {
            let status = if ob.running() {
                Status::Running
            } else if ob.error.is_some() || failed(s) {
                Status::Failed
            } else {
                Status::Waiting
            };
            (status, Some(lit_line(s)))
        } else if let Some(fact) = fact {
            (Status::Done, Some(fact.to_owned()))
        } else {
            (Status::Idle, None)
        };
        let mark = if current && status == Status::Waiting {
            // The current step waits on nobody but the user: a still ink mark, not the amber one.
            parts::mark_in(Status::Running, th.ink)
        } else {
            parts::mark(th, status)
        };
        let name_ink = if current || fact.is_some() {
            th.ink
        } else {
            th.ink3
        };
        let r = row()
            .key(format!("ledger-{}", i + 1))
            .w_full()
            .min_h(size::THREAD_TWO)
            .px(space::X3)
            .py(space::X1 + 2.0)
            .gap(space::X3)
            .center_y()
            .radius(radius::CONTROL)
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .child(text::line(th, name, text::UI_STRONG).color(name_ink))
                    // Motion (A1): what the step is doing cross-fades into what it found; the same
                    // words stay put.
                    .children(second.map(|t| {
                        let key = format!("ledger-{}-second", i + 1);
                        let line = text::clipped(th, t.clone(), text::UI).color(if current {
                            th.ink2
                        } else {
                            th.ink3
                        });
                        motion::swap(&key, t, line)
                    })),
            )
            .child(el().w(size::MARK).center().child(mark));
        // Motion (A1): the lit row is one shape that moves down the ledger as the steps go.
        if current {
            r.child(
                el().key("ledger-lit")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .radius(radius::CONTROL)
                    .fill(th.select)
                    .paint_order(-1)
                    .matched("ledger-lit")
                    .matched_in_place()
                    .matched_motion(motion::GLIDE),
            )
        } else {
            r
        }
    });
    theme::sheet(
        th,
        col()
            .w_full()
            .grow(1.0)
            .px(space::X3)
            .child(
                row()
                    .px(space::X4)
                    .pt(space::X2)
                    .pb(space::X6)
                    .child(logo::brand(th, 18.0)),
            )
            .child(
                col()
                    .key("ledger")
                    .w_full()
                    .padding(space::X1)
                    .gap(space::X1)
                    .children(rows),
            )
            .child(el().grow(1.0))
            .child(
                row()
                    .w_full()
                    .px(space::X3)
                    .pb(space::X5)
                    .gap(space::X2)
                    .center_y()
                    .child(
                        Button::new("Set up later")
                            .tone(Tone::Quiet)
                            .build(th)
                            .key("onboarding-leave")
                            .on_press(|s: &mut State| s.onboarding_leave()),
                    )
                    .child(el().grow(1.0))
                    .child(
                        text::line(th, format!("FTLL {}", env!("CARGO_PKG_VERSION")), text::FIGURE)
                            .color(th.ink3),
                    ),
            ),
    )
}

/// The ledger's account line, between the agent and the setup (BYOK, K1): the protocol's steps
/// have no account step, so its line has none.
const ACCOUNT_LINE: &str = "Accounts";

/// The ledger's lines, the account line after the agent's: each line's step, if it has one.
fn ledger_lines() -> Vec<(Option<Step>, &'static str)> {
    let mut out = Vec::new();
    for (step, name, _) in LINES {
        out.push((Some(step), name));
        if step == Step::Agent {
            out.push((Some(Step::Accounts), ACCOUNT_LINE));
        }
    }
    out
}

/// What the current ledger line says while its step runs.
fn running_words(ob: &super::Onboarding) -> &'static str {
    match ob.step {
        Step::Agent if ob.fixing.busy() => "Fixing OpenCode",
        Step::Agent => "Checking OpenCode",
        Step::Import if ob.applying.busy() => "Copying into a loadout",
        Step::Import => "Reading this Mac's setups",
        Step::Tools => "Installing Executor",
        Step::Project => "Adding the folder",
        Step::Machines => "Making a pairing link",
        _ => "Working",
    }
}

/// What the ledger's lit line says: the step's state now, as its page shows it. "Checking
/// OpenCode" while the check runs, then "OpenCode 2.4.6 is ready" or what failed.
pub fn lit_line(s: &State) -> String {
    let ob = &s.onboarding;
    if ob.running() {
        return running_words(ob).into();
    }
    if let Some(error) = &ob.error {
        return error.clone();
    }
    let th = Theme::new(true);
    if ob.connect() {
        return connect_line(s);
    }
    match ob.step {
        Step::Commander if ob.join => "Connecting to another commander".into(),
        Step::Commander => "Choosing the commander".into(),
        // The page's title says the check's outcome: ready, or what needs fixing.
        Step::Agent => agent(s, &th).1,
        Step::Import => match (&ob.scan, &ob.imported) {
            (_, Some(imported)) => format!("Brought {}", count(imported.items.len(), "item")),
            (Some(scan), None) if scan.found.is_empty() => "Nothing to bring over".into(),
            (Some(scan), None) => format!("Found {}", count(scan.found.len(), "thing")),
            (None, None) => "Choosing what to bring".into(),
        },
        Step::Tools if executor_running(ob.executor.as_ref()) => "Executor is running".into(),
        Step::Tools => "Choosing how tools run".into(),
        Step::Project => match super::chosen_project(s) {
            Some(project) => format!("{} is chosen", project.name),
            None => "Choosing a folder".into(),
        },
        Step::Machines if ob.waiting_for_machine() => "Waiting for a machine to join".into(),
        Step::Machines => ob
            .fact(Step::Machines)
            .unwrap_or("Adding one, if you want")
            .into(),
        _ => String::new(),
    }
}

/// Whether the step shows a failure the user has to act on.
fn failed(s: &State) -> bool {
    let ob = &s.onboarding;
    ob.step == Step::Agent && ob.report.as_ref().is_some_and(|r| !r.passed())
}

/// The first screen: what FTLL is, in one line, and one action.
fn welcome(s: &State, th: &Theme, room: f32) -> El {
    let name = machine(s);
    let pad = side_pad(room);
    let copy = col()
        .key("welcome")
        .w_full()
        .max_w(COLUMN - 80.0)
        .gap(space::X5)
        .child(text::para(th, "Your coding agents, on every machine you own", text::HERO).color(th.ink))
        .child(
            text::para(
                th,
                format!(
                    "FTLL runs OpenCode on {} and on any machine you add, and keeps every thread in one fast list. Setting up takes about two minutes.",
                    this_mac(&name)
                ),
                text::READ,
            )
            .color(th.ink2),
        )
        .child(
            row().pt(space::X4).gap(space::X3).center_y().child(
                Button::new(GET_STARTED)
                    .tone(Tone::Primary)
                    .keys(Keys::Return)
                    .large()
                    .build(th)
                    .key("onboarding-continue")
                    .on_press(|s: &mut State| s.onboarding_continue()),
            ),
        );
    col()
        .w_full()
        .grow(1.0)
        .px(pad)
        .child(el().grow(1.0))
        .child(motion::stage_in(copy, motion::CARD_DELAY))
        .child(el().grow(1.2))
        .child(foot_hint(th))
}

/// The welcome's one action. Not the machine's name: few people know their Mac's hostname.
const GET_STARTED: &str = "Get started";

/// "this Mac (stapler)", or "this Mac" before the commander has said its name.
fn this_mac(name: &str) -> String {
    if name == "this Mac" {
        name.into()
    } else {
        format!("this Mac ({name})")
    }
}

/// The welcome's foot: how to come back here later.
fn foot_hint(th: &Theme) -> El {
    row()
        .pb(space::X5)
        .gap(space::X2)
        .center_y()
        .child(parts::key_cap(th, Keys::Text("⌘,")))
        .child(text::line(th, "Settings can run this again", text::UI).color(th.ink3))
}

/// The step's side padding: generous, and less in a narrow window.
fn side_pad(room: f32) -> f32 {
    ((room - COLUMN) / 2.0).clamp(space::X8, space::X12 + space::X4)
}

/// A step: its words, what it shows, its foot.
fn stepped(s: &State, th: &Theme, step: Step, room: f32) -> El {
    // The ledger's lit line names the step, so the page starts at its title.
    let (_label, title, lead, content, primary) = match step {
        Step::Accounts => connect(s, th),
        Step::Commander => commander(s, th),
        Step::Agent => agent(s, th),
        Step::Import => import(s, th),
        Step::Tools => tools(s, th),
        Step::Project => project(s, th),
        Step::Machines => machines(s, th),
        _ => done(s, th),
    };
    let ob = &s.onboarding;
    let error = ob.error.as_ref().map(|e| {
        row()
            .key("onboarding-error")
            .w_full()
            .gap(space::X3)
            .child(el().pt(space::X1).child(parts::mark(th, Status::Failed)))
            .child(
                text::para(th, e.clone(), text::READ)
                    .color(th.ink)
                    .grow(1.0)
                    .shrink(),
            )
    });
    let page = col()
        .key(if s.onboarding.connect() {
            "step-Connect".to_owned()
        } else {
            format!("step-{step:?}")
        })
        .w_full()
        .max_w(COLUMN)
        .gap(space::X6)
        .child(
            col()
                .w_full()
                .gap(space::X3)
                .child(
                    text::para(th, title, text::DISPLAY)
                        .color(th.ink)
                        .key("step-title"),
                )
                .children((!lead.is_empty()).then(|| text::para(th, lead, text::READ).color(th.ink2))),
        )
        .child(content)
        .children(error);
    let pad = side_pad(room);
    col()
        .w_full()
        .grow(1.0)
        .h(0.0)
        .child(
            col()
                .key("step-scroll")
                .w_full()
                .grow(1.0)
                .h(0.0)
                .scroll(rune::ScrollSpec { stick_bottom: false })
                .child(
                    col()
                        .w_full()
                        .px(pad)
                        .pt(space::X12 + space::X4)
                        .pb(space::X10)
                        .child(motion::stage_in(page, 0.0)),
                ),
        )
        // The foot stays where it is on every step, whatever scrolls above it.
        .child(
            col()
                .w_full()
                .px(pad)
                .py(space::X5)
                .border_sides(glass::TOP, th.line)
                .child(row().w_full().max_w(COLUMN).child(foot(s, th, primary))),
        )
}

/// The words on the step's filled button, as the view draws them.
pub fn primary_action(s: &State) -> Option<String> {
    let th = Theme::new(true);
    let page = match s.onboarding.step {
        Step::Accounts => connect(s, &th),
        Step::Welcome => return Some(GET_STARTED.into()),
        Step::Commander => commander(s, &th),
        Step::Agent => agent(s, &th),
        Step::Import => import(s, &th),
        Step::Tools => tools(s, &th),
        Step::Project => project(s, &th),
        Step::Machines => machines(s, &th),
        Step::Done => done(s, &th),
    };
    page.4.map(|(label, _)| label)
}

/// The foot row: the one filled action, Back, and Skip where it is safe.
fn foot(s: &State, th: &Theme, primary: Option<(String, bool)>) -> El {
    let ob = &s.onboarding;
    let busy = ob.running();
    let mut r = row().key("onboarding-foot").w_full().gap(space::X3).center_y();
    if let Some((label, enabled)) = primary {
        // While something runs the action waits, its words still saying what it will do.
        let look = if busy {
            Look::Disabled
        } else if enabled {
            Look::Rest
        } else {
            Look::Disabled
        };
        r = r.child(
            Button::new(label)
                .tone(Tone::Primary)
                .keys(Keys::Return)
                .large()
                .look(look)
                .build(th)
                .key("onboarding-continue")
                .on_press(|s: &mut State| s.onboarding_continue()),
        );
    }
    r = r.child(
        Button::new("Back")
            .tone(Tone::Quiet)
            .keys(Keys::Text("esc"))
            .large()
            .look(if busy { Look::Disabled } else { Look::Rest })
            .build(th)
            .key("onboarding-back")
            .on_press(|s: &mut State| s.onboarding_back()),
    );
    r = r.child(el().grow(1.0));
    if ob.skippable() {
        r = r.child(
            Button::new("Skip for now")
                .tone(Tone::Quiet)
                .keys(Keys::Text("⌘."))
                .look(if busy { Look::Disabled } else { Look::Rest })
                .build(th)
                .key("onboarding-skip")
                .on_press(|s: &mut State| s.onboarding_skip()),
        );
    }
    r
}

type Page = (&'static str, String, String, El, Option<(String, bool)>);

/// Facts as a table: a hairline above it and under every row, the name in `ink3`, the value in
/// `ink`.
fn facts<N: AsRef<str>>(th: &Theme, key: &str, rows: Vec<(N, El)>) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .border_sides(glass::TOP, th.line)
        .children(rows.into_iter().map(|(name, value)| {
            row()
                .w_full()
                .min_h(size::THREAD)
                .py(space::X2)
                .gap(space::X4)
                .center_y()
                .border_sides(glass::BOTTOM, th.line)
                .child(text::line(th, name.as_ref(), text::UI).color(th.ink3).w(132.0))
                .child(value.grow(1.0).shrink().min_w(0.0))
        }))
}

/// Running text in which `` `code` `` is set in mono: commands and paths the user may type.
pub(crate) fn prose(th: &Theme, s: &str, style: rune::TextStyle, c: rune::Color) -> El {
    let mut content = String::with_capacity(s.len());
    let mut spans = Vec::new();
    for (i, part) in s.split('`').enumerate() {
        let start = content.len();
        content.push_str(part);
        if i % 2 == 1 && !part.is_empty() {
            spans.push(rune::Span::new(start, content.len()).mono().color(th.ink));
        }
    }
    rune::rich(content, spans).font(th.text(style)).color(c)
}

fn value(th: &Theme, s: impl Into<String>) -> El {
    text::para(th, s, text::UI).color(th.ink)
}

fn mono(th: &Theme, s: impl Into<String>) -> El {
    text::para(th, s, text::CODE).color(th.ink)
}

fn commander(s: &State, th: &Theme) -> Page {
    let name = machine(s);
    let join = s.onboarding.join;
    let options = col()
        .key("commander-options")
        .role("radiogroup")
        .w_full()
        .gap(space::X3)
        .child(
            option(
                th,
                "commander-this",
                !join,
                &format!("{name} is the commander"),
                &format!(
                    "Everything stays in {} on this Mac. Other machines you add run threads for it.",
                    s.onboarding.folder()
                ),
            )
            .on_press(|s: &mut State| s.onboarding.join = false),
        )
        .child(
            option(
                th,
                "commander-join",
                join,
                "Connect to a commander you already run",
                "Paste the link its Machines screen or `ftll pair` gives, and compare the six words.",
            )
            .on_press(|s: &mut State| s.onboarding.join = true),
        );
    let content = if join {
        options
    } else {
        col().w_full().gap(space::X6).child(options).child(facts(
            th,
            "commander-facts",
            vec![
                (
                    "Keeps",
                    value(th, "Projects, threads, loadouts and the keys to your tools"),
                ),
                ("Stored in", mono(th, s.onboarding.folder())),
                ("Listens on", value(th, "This Mac only, until you add a machine")),
            ],
        ))
    };
    let action = if join { "Paste a link" } else { "Continue" };
    (
        "The commander",
        format!("Make {name} the commander"),
        "The commander holds your projects, threads and keys. Every other machine you add runs threads for it.".into(),
        content,
        Some((action.into(), true)),
    )
}

/// A row of a check: its mark, its sentence, and under a failure the one next step.
fn check_row(th: &Theme, check: &Check) -> El {
    let status = match check.verdict {
        Verdict::Ok => Status::Done,
        Verdict::Note => Status::Idle,
        Verdict::Fail => Status::Failed,
    };
    row()
        .key(format!("check-{}", check.id))
        .w_full()
        .py(space::X3)
        .gap(space::X3)
        .border_sides(glass::BOTTOM, th.line)
        .child(el().w(size::MARK).pt(space::X1).child(parts::mark(th, status)))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(space::X1)
                .child(prose(th, &check.sentence, text::READ, th.ink))
                .children(check.next.as_ref().map(|next| prose(th, next, text::UI, th.ink3))),
        )
}

/// Work whose length nobody knows: the thinking strip walking at 12 fps, a line on what runs,
/// and the seconds it has taken. A bar would have to make up how far along it is.
fn running_track(s: &State, th: &Theme, what: &str, since: f64) -> El {
    row()
        .key("onboarding-progress")
        .w_full()
        .gap(space::X3)
        .center_y()
        .child(parts::running(th, SLOT_PROGRESS, s.appearance.pacer.tick(), what))
        .child(el().grow(1.0))
        .child(seconds(s, th, since))
}

/// The seconds a command has taken, in a box as wide as three digits, so a new digit never moves
/// anything. It changes only on the live dither's steps, when the view is drawn anyway.
fn seconds(s: &State, th: &Theme, since: f64) -> El {
    let secs = (s.onboarding.now - since).max(0.0) as u64;
    row()
        .w(SECONDS_W)
        .justify_end()
        .child(text::line(th, format!("{} s", figures(secs.min(999), 3)), text::FIGURE).color(th.ink3))
}

/// `n` right-aligned in `width` digits with figure spaces, which tabular figures set as wide as a
/// digit: a count that grows a digit keeps its width.
fn figures(n: u64, width: usize) -> String {
    let digits = n.to_string();
    let pad = width.saturating_sub(digits.len());
    format!("{}{digits}", "\u{2007}".repeat(pad))
}

/// Work with known stages: the dithered progress track at the stage reached, its leading edge
/// live, then what runs and the seconds it has taken.
fn staged_track(s: &State, th: &Theme, what: &str, since: f64, value: f32) -> El {
    col()
        .key("onboarding-progress")
        .w_full()
        .gap(space::X2)
        .child(parts::progress(
            th,
            SLOT_PROGRESS,
            value,
            !th.reduced_motion,
            s.appearance.pacer.tick(),
        ))
        .child(
            row()
                .w_full()
                .center_y()
                .child(text::line(th, what, text::FIGURE).color(th.ink2))
                .child(el().grow(1.0))
                .child(seconds(s, th, since)),
        )
}

/// What a fix is called on its button: the check's next step, which names the version.
fn fix_name(fix: Fix, check: Option<&Check>) -> String {
    match (fix, check.and_then(|c| c.next.as_deref())) {
        (Fix::InstallOpenCode, Some(next)) => next.trim_end_matches('.').to_owned(),
        (Fix::InstallOpenCode, None) => "Install OpenCode".into(),
        (Fix::RestartOpenCode, _) => "Start OpenCode again".into(),
    }
}

fn agent(s: &State, th: &Theme) -> Page {
    let ob = &s.onboarding;
    let name = machine(s);
    let lead = format!(
        "FTLL runs OpenCode, a coding agent, on {name}. This checks it is there, the right version, and answering."
    );
    let (title, content, primary) = if ob.fixing.busy() {
        let failure = ob.report.as_ref().and_then(|r| r.first_failure());
        let what = ob.fix.map(|f| fix_name(f, failure)).unwrap_or_default();
        (
            format!("{what} on {name}"),
            col()
                .w_full()
                .gap(space::X5)
                .child(running_track(s, th, &what, ob.fixing.since)),
            Some(("Continue when it finishes".to_owned(), false)),
        )
    } else if ob.doctor.busy() || ob.report.is_none() {
        (
            format!("Checking OpenCode on {name}"),
            col().w_full().gap(space::X5).child(running_track(
                s,
                th,
                "Running the agent check",
                ob.doctor.since,
            )),
            Some(("Continue".to_owned(), false)),
        )
    } else {
        let report = ob.report.as_ref().expect("checked above");
        // Keyed by outcome, so a script can wait for the check to pass.
        let rows = col()
            .key(if report.passed() { "checks-ok" } else { "checks" })
            .w_full()
            .border_sides(glass::TOP, th.line)
            .children(report.checks.iter().map(|c| check_row(th, c)));
        match report.first_failure() {
            None => (
                format!(
                    "{} is ready",
                    report.harness.clone().unwrap_or_else(|| "OpenCode".into())
                ),
                rows,
                Some(("Continue".to_owned(), true)),
            ),
            Some(failure) => {
                let action = match failure.fix {
                    Some(fix) => fix_name(fix, Some(failure)),
                    None => "Check again".to_owned(),
                };
                let title = match failure.id.as_str() {
                    "opencode" => "OpenCode needs installing".to_owned(),
                    "server" => "OpenCode isn't answering".to_owned(),
                    "data" => format!("FTLL can't write on {name}"),
                    _ => "The agent check failed".to_owned(),
                };
                (title, rows, Some((action, true)))
            }
        }
    };
    ("The agent", title, lead, content, primary)
}

/// One found item: kept or not, what it is, where from, and any secret it names.
fn found_row(s: &State, th: &Theme, found: &Found) -> El {
    let ob = &s.onboarding;
    let kept = ob.kept.contains(&found.item);
    let locked = ob.applying.busy() || ob.imported.is_some();
    let item = found.item.clone();
    let check = el()
        .size(16.0, 16.0)
        .radius(radius::CHIP)
        .center()
        .border(1.0, if kept { th.ink } else { th.line_strong })
        .fill(if kept { th.ink } else { rune::Color::TRANSPARENT })
        .children(kept.then(|| parts::glyph(parts::Glyph::Check, th.base)));
    let secrets = (!found.secrets.is_empty()).then(|| {
        let names: Vec<&str> = found.secrets.iter().map(|x| x.name.as_str()).collect();
        let missing = found.secrets.iter().any(|x| !x.has_value);
        row().gap(space::X2).center_y().child(
            text::para(
                th,
                format!(
                    "Looks like a secret: {}. {}",
                    names.join(", "),
                    if missing {
                        "Some have no value here; set them later in Settings."
                    } else {
                        "Stored encrypted on the commander, never shown."
                    }
                ),
                text::UI,
            )
            .color(th.ink3)
            .grow(1.0)
            .shrink(),
        )
    });
    let r = row()
        .key(format!("found-{}", found.item))
        .role("checkbox")
        .label(found.item.clone())
        .w_full()
        .py(space::X2 + 2.0)
        .px(space::X2)
        .gap(space::X3)
        .radius(radius::CONTROL)
        .child(el().pt(2.0).child(check))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .gap(space::X3)
                        .center_y()
                        .child(text::line(th, found.item.clone(), text::CODE).color(th.ink))
                        .child(el().grow(1.0))
                        .child(
                            text::clipped(th, found.from.clone(), text::FIGURE)
                                .color(th.ink3)
                                .shrink(),
                        ),
                )
                .child(text::para(th, found.detail.clone(), text::UI).color(th.ink2))
                .children(secrets),
        );
    if locked {
        r
    } else {
        motion::hover(r.hit(), th.hover).on_press(move |s: &mut State| s.toggle_kept(&item))
    }
}

fn import(s: &State, th: &Theme) -> Page {
    let ob = &s.onboarding;
    let name = machine(s);
    let label = "Your setup";
    let lead = format!(
        "FTLL can copy the skills, MCP servers and rules from Claude Code, OpenCode, Codex and Cursor on {name} into a loadout every machine gets. Nothing is copied until you say so."
    );
    let Some(scan) = &ob.scan else {
        let content = if ob.scanning.busy() {
            running_track(
                s,
                th,
                "Reading Claude Code, OpenCode, Codex and Cursor",
                ob.scanning.since,
            )
        } else {
            col()
        };
        return (
            label,
            "Bring your setup".into(),
            lead,
            content,
            Some(("Continue".into(), false)),
        );
    };
    if scan.found.is_empty() {
        let content = text::para(
            th,
            format!("There is no Claude Code, OpenCode, Codex or Cursor setup on {name} to copy."),
            text::READ,
        )
        .color(th.ink);
        return (
            label,
            "Nothing to bring over".into(),
            String::new(),
            content,
            Some(("Continue".into(), true)),
        );
    }
    if let Some(imported) = &ob.imported {
        let mut lines = vec![format!(
            "Copied {} into the loadout {}, which every machine now gets.",
            count(imported.items.len(), "item"),
            imported.loadout
        )];
        if !imported.stored.is_empty() {
            lines.push(format!(
                "{} stored encrypted on the commander.",
                count(imported.stored.len(), "secret")
            ));
        }
        if !imported.unset.is_empty() {
            lines.push(format!(
                "{} {} no value here yet: set them in Settings.",
                imported.unset.join(", "),
                if imported.unset.len() == 1 { "has" } else { "have" }
            ));
        }
        let content = col()
            .key("imported")
            .w_full()
            .gap(space::X2)
            .children(lines.into_iter().map(|l| {
                row()
                    .gap(space::X3)
                    .child(el().pt(space::X1).child(parts::mark(th, Status::Done)))
                    .child(text::para(th, l, text::READ).color(th.ink).grow(1.0).shrink())
            }));
        return (
            label,
            "Your setup is here".into(),
            String::new(),
            content,
            Some(("Continue".into(), true)),
        );
    }
    let sources: Vec<&str> = {
        let mut seen = Vec::new();
        for f in &scan.found {
            if !seen.contains(&f.source.name()) {
                seen.push(f.source.name());
            }
        }
        seen
    };
    let locked = ob.applying.busy() || ob.imported.is_some();
    // Dogfood follow-ups (F3): all or none at once, and each tool's group on its own.
    let everything = (!locked).then(|| {
        row()
            .key("found-all")
            .w_full()
            .px(space::X2)
            .gap(space::X2)
            .center_y()
            .child(
                text::line(
                    th,
                    format!("{} of {} chosen", ob.kept.len(), scan.found.len()),
                    text::UI,
                )
                .color(th.ink3),
            )
            .child(el().grow(1.0))
            .child(
                theme::button(th, "found-select-all", "Select all", Tone::Quiet)
                    .on_press(|s: &mut State| s.keep_all(true)),
            )
            .child(
                theme::button(th, "found-select-none", "Select none", Tone::Quiet)
                    .on_press(|s: &mut State| s.keep_all(false)),
            )
    });
    let mut list = col().key("found").w_full().gap(space::X1).children(everything);
    for source in &sources {
        let group: Vec<&Found> = scan.found.iter().filter(|f| f.source.name() == *source).collect();
        let kept = group.iter().filter(|f| ob.kept.contains(&f.item)).count();
        let toggle = (!locked).then(|| {
            let (words, on) = if kept == group.len() {
                ("Select none", false)
            } else {
                ("Select all", true)
            };
            let name = source.to_string();
            theme::button(th, &format!("found-group-{}", slug(source)), words, Tone::Quiet)
                .label(format!("{words} from {source}"))
                .on_press(move |s: &mut State| s.keep_group(&name, on))
        });
        list = list.child(
            row()
                .px(space::X2)
                .pt(space::X3)
                .pb(space::X1)
                .gap(space::X2)
                .center_y()
                .child(text::line(th, *source, text::UI_STRONG).color(th.ink))
                .child(text::line(th, format!("{kept} of {}", group.len()), text::FIGURE).color(th.ink3))
                .child(el().grow(1.0))
                .children(toggle),
        );
        for f in group {
            list = list.child(found_row(s, th, f));
        }
    }
    let content = if ob.applying.busy() {
        col()
            .w_full()
            .gap(space::X5)
            .child(running_track(
                s,
                th,
                &format!("Copying {}", count(ob.kept.len(), "item")),
                ob.applying.since,
            ))
            .child(
                Button::new("Stop waiting")
                    .tone(Tone::Secondary)
                    .build(th)
                    .key("import-cancel")
                    .on_press(|s: &mut State| s.cancel_import()),
            )
            .child(list)
    } else {
        list
    };
    let title = format!("Found {} on {name}", count(scan.found.len(), "thing"));
    let action = if ob.kept.is_empty() {
        "Continue without copying".to_owned()
    } else {
        format!("Copy {}", count(ob.kept.len(), "item"))
    };
    (label, title, lead, content, Some((action, true)))
}

/// A tool's name as a key: "Claude Code" is `claude-code`.
fn slug(name: &str) -> String {
    name.to_lowercase().replace(' ', "-")
}

/// An option row: a title, a line under it, and the check on the chosen one.
fn option(th: &Theme, key: &str, chosen: bool, title: &str, detail: &str) -> El {
    let r = row()
        .key(key.to_owned())
        .role("radio")
        .label(title.to_owned())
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
                .min_w(0.0)
                .gap(2.0)
                .child(text::line(th, title, text::READ_STRONG).color(th.ink))
                .child(prose(th, detail, text::UI, th.ink2)),
        );
    if chosen {
        glass::lit(th, r).child(parts::glyph(parts::Glyph::Check, th.ink))
    } else {
        motion::hover(r.hit(), th.hover).child(el().size(size::GLYPH, size::GLYPH))
    }
}

fn tools(s: &State, th: &Theme) -> Page {
    let ob = &s.onboarding;
    let name = machine(s);
    let use_executor = ob.tools == Tools::Executor;
    let options = col()
        .key("tools-options")
        .role("radiogroup")
        .w_full()
        .gap(space::X3)
        .child(
            option(
                th,
                "tools-executor",
                use_executor,
                "Use Executor (recommended)",
                &format!("One MCP server everywhere. Keys stay on {name}; agents load tools on demand."),
            )
            .on_press(|s: &mut State| s.choose_tools(Tools::Executor)),
        )
        .child(
            option(
                th,
                "tools-per-machine",
                !use_executor,
                "Keep MCP servers per machine",
                "Each machine runs its own servers from your loadouts.",
            )
            .on_press(|s: &mut State| s.choose_tools(Tools::PerMachine)),
        );
    let running = executor_running(ob.executor.as_ref());
    let mut content = col().w_full().gap(space::X5).child(options);
    if use_executor {
        if ob.installing.busy() {
            let status = ob.executor.as_ref();
            let step = |done: bool, now: bool, what: String| {
                row()
                    .w_full()
                    .h(size::TOOL_LINE)
                    .gap(space::X3)
                    .center_y()
                    .child(parts::mark(
                        th,
                        if done {
                            Status::Done
                        } else if now {
                            Status::Running
                        } else {
                            Status::Idle
                        },
                    ))
                    .child(text::line(th, what, text::UI).color(if done || now { th.ink } else { th.ink3 }))
            };
            let managed = status.is_some_and(|x| x.mode == executor::Mode::Managed);
            let installed = status.is_some_and(|x| x.state != executor::State::NotInstalled) && managed;
            let stage = [managed, installed, running].iter().filter(|d| **d).count();
            // How many of the four steps are done: no more precise than that is known.
            let value = stage as f32 / 4.0;
            content = content
                .child(staged_track(
                    s,
                    th,
                    &format!("Installing Executor {PINNED}"),
                    ob.installing.since,
                    value,
                ))
                .child(
                    col()
                        .key("tools-steps")
                        .w_full()
                        .child(step(managed, !managed, format!("Run Executor on {name}")))
                        .child(step(
                            installed,
                            managed && !installed,
                            format!("Install {PINNED} with npm"),
                        ))
                        .child(step(
                            running,
                            installed && !running,
                            "Start it and check it answers".into(),
                        ))
                        .child(step(
                            false,
                            running,
                            "Give every machine the executor server".into(),
                        )),
                );
        } else if running {
            content = content.child(
                row()
                    .key("tools-running")
                    .gap(space::X3)
                    .center_y()
                    .child(parts::mark(th, Status::Done))
                    .child(
                        text::line(th, format!("Executor is running on {name}"), text::READ).color(th.ink),
                    ),
            );
        } else {
            content = content.child(glass::well(
                th,
                col()
                    .key("tools-command")
                    .w_full()
                    .px(space::X4)
                    .py(space::X3)
                    .gap(space::X1)
                    .child(mono(th, format!("npm i executor@{PINNED}")))
                    .child(
                        text::para(
                            th,
                            format!(
                                "Into {}/commander/executor: about 480 MB on disk, nothing outside FTLL's folder.",
                                s.onboarding.folder()
                            ),
                            text::UI,
                        )
                        .color(th.ink3),
                    ),
                radius::CONTROL,
            ));
        }
    }
    let action = match (use_executor, running) {
        (false, _) => "Continue",
        (true, true) => "Continue",
        (true, false) => "Install and continue",
    };
    (
        "Tools",
        "One server for every tool".into(),
        format!(
            "Executor keeps your MCP servers and their keys on {name}, and every machine gets one executor server that finds tools when an agent needs them."
        ),
        content,
        Some((action.into(), true)),
    )
}

/// What the lit account line says: a sign-in under way, or what is connected so far.
fn connect_line(s: &State) -> String {
    let list = s.settings.accounts.list.as_deref().unwrap_or_default();
    if let Some(flow) = &s.settings.providers.sign_in {
        return format!("Signing in to {}", flow.name);
    }
    match list.len() {
        0 => "Connecting one, if you want".into(),
        n => format!("{} connected", count(n, "account")),
    }
}

/// Connect an account: the accounts the commander keeps, then the Accounts add sheet's body, or
/// the sign-in it started.
fn connect(s: &State, th: &Theme) -> Page {
    use crate::settings::accounts as acc;
    let list = s.settings.accounts.list.as_deref().unwrap_or_default();
    let kept = (!list.is_empty()).then(|| {
        facts(
            th,
            "connect-accounts",
            list.iter()
                .map(|a| {
                    let waits = matches!(a.state, ftll_protocol::credential::State::NeedsSignIn { .. });
                    let line = row()
                        .gap(space::X2)
                        .center_y()
                        .children(waits.then(|| parts::mark(th, Status::Waiting)))
                        // Dogfood follow-ups (F3): label, kind, state and the model it gives.
                        .child(value(th, acc::summary(s, a)));
                    (acc::provider_name(s, &a.integration), line)
                })
                .collect(),
        )
    });
    let body = match &s.settings.providers.sign_in {
        Some(flow) => crate::settings::view::sign_in_body(s, th, flow, true),
        None => crate::settings::accounts_view::add_body(s, th, true),
    };
    // Dogfood follow-ups (F3): the first account made the default model its own.
    let first_model = crate::settings::first_model::line(s)
        .map(|line| crate::settings::accounts_view::first_model_line(th, line));
    let content = col()
        .w_full()
        .gap(space::X6)
        .children(kept)
        .children(first_model)
        .child(body);
    let primary = if list.is_empty() {
        "Continue without one"
    } else {
        "Continue"
    };
    (
        "Accounts",
        "Connect an account".into(),
        "Sign in with a subscription, paste an API key or connect your own endpoint. The commander keeps it, and every machine you add gets it. OpenCode's free models work without one.".into(),
        content,
        Some((primary.into(), s.settings.providers.sign_in.is_none())),
    )
}

fn choose_folder(tx: &mut Tx) {
    let options = rune::FileDialogOptions {
        title: "Choose a project folder".into(),
        ..rune::FileDialogOptions::default()
    };
    tx.open_folder(options, |s: &mut State, picked, _| {
        if let Ok(Some(path)) = picked {
            s.onboarding_project(path.to_string_lossy().into_owned());
        }
    });
}

/// Where the first project's new threads work: the segmented control's choice.
fn pick_workspace(s: &mut State, i: usize) {
    let Some(project) = super::chosen_project(s).map(|p| p.id) else {
        return;
    };
    let choice = if i == 0 {
        ftll_protocol::WorkspaceChoice::NewWorktree { base: None }
    } else {
        ftll_protocol::WorkspaceChoice::Local
    };
    s.keep_workspace_choice(&choice);
    s.git.defaults.insert(project, choice);
}

fn project(s: &State, th: &Theme) -> Page {
    let ob = &s.onboarding;
    let name = machine(s);
    let chosen = super::chosen_project(s);
    let choose = Button::new(if chosen.is_some() {
        "Choose another"
    } else {
        "Choose a folder"
    })
    .tone(Tone::Secondary)
    .look(if ob.adding.busy() { Look::Busy } else { Look::Rest })
    .build(th)
    .key("project-choose")
    .on_press_tx(|_: &mut State, tx: &mut Tx| choose_folder(tx));
    let content = match &chosen {
        Some(p) => {
            let worktree = matches!(
                s.new_thread_workspace(&p.id),
                ftll_protocol::WorkspaceChoice::NewWorktree { .. }
            );
            col()
                .w_full()
                .gap(space::X5)
                .child(facts(
                    th,
                    "project-facts",
                    vec![
                        ("Project", value(th, p.name.clone())),
                        ("Folder", mono(th, p.path.clone())),
                        (
                            "New threads",
                            row().child(parts::segmented_on(
                                th,
                                "project-workspace",
                                &["In a worktree", "In the folder"],
                                if worktree { 0 } else { 1 },
                                pick_workspace,
                            )),
                        ),
                    ],
                ))
                .child(
                    text::para(
                        th,
                        if worktree {
                            "Each thread works in its own worktree beside the folder, so your checkout is never touched."
                        } else {
                            "Threads work in the folder itself, on whatever is checked out."
                        },
                        text::UI,
                    )
                    .color(th.ink3),
                )
                .child(row().child(choose))
        }
        None => col().w_full().gap(space::X4).child(row().child(choose)),
    };
    let primary = match &chosen {
        Some(p) => format!("Use {}", p.name),
        None => "Continue without one".into(),
    };
    (
        "First project",
        "Where is the code?".into(),
        format!("Pick a folder on {name}. Its first thread opens when setup ends."),
        content,
        Some((primary, true)),
    )
}

fn machines(s: &State, th: &Theme) -> Page {
    let ob = &s.onboarding;
    let name = machine(s);
    let joined = ob.fact(Step::Machines).filter(|f| f.ends_with(" joined"));
    // Dogfood follow-ups (F3): a link works only where other machines can reach the commander,
    // so who can reach it comes first, and the link only once they can.
    let outside = s.machines.reach.outside();
    let content = match (&ob.pairing, joined) {
        (_, Some(joined)) => row()
            .key("machine-joined")
            .gap(space::X3)
            .center_y()
            .child(parts::mark(th, Status::Done))
            .child(text::line(th, joined.to_owned(), text::READ).color(th.ink)),
        (_, None) if !outside => col()
            .key("machine-reach")
            .w_full()
            .gap(space::X4)
            .child(crate::machines::reach::control(s, th))
            .children(
                // Where the command line chose, the control already says how to change it.
                s.machines
                    .reach
                    .network
                    .as_ref()
                    .is_some_and(|n| n.reach_fixed.is_none())
                    .then(|| {
                        text::para(
                            th,
                            format!("To add a machine, let the LAN or your tailnet reach {name} above."),
                            text::READ,
                        )
                        .key("machine-reach-needed")
                        .color(th.ink)
                    }),
            )
            // SSH bootstrap (P2): over SSH, the commander dials out, so who can reach it doesn't matter.
            .child(row().child(ssh_button(th))),
        (Some(pairing), None) => {
            let left = ((pairing.expires as f64 / 1000.0) - wall_now()).max(0.0) as u64;
            let link = pairing.link.clone();
            let under = col()
                .gap(space::X4)
                .child(
                    row().child(
                        Button::new("Copy the line")
                            .tone(Tone::Secondary)
                            .build(th)
                            .key("pairing-copy")
                            .on_press_tx(move |_: &mut State, tx: &mut Tx| {
                                tx.copy(format!("ftll join '{link}'"))
                            }),
                    ),
                )
                // The wait is live: the strip steps at 12 fps until a machine joins.
                .child(parts::running(
                    th,
                    SLOT_PROGRESS,
                    s.appearance.pacer.tick(),
                    &format!(
                        "Waiting for a machine to join, {}:{:02} left",
                        figures(left / 60, 2),
                        left % 60
                    ),
                ))
                .children(
                    pairing
                        .warning
                        .as_ref()
                        .map(|w| text::para(th, w.clone(), text::UI).color(th.ink3)),
                );
            col()
                .w_full()
                .gap(space::X6)
                .child(crate::machines::reach::control(s, th))
                .child(
                    row()
                        .key("pairing")
                        .w_full()
                        .gap(space::X6)
                        .children(parts::qr(th, &pairing.link, parts::QR_MODULE))
                        .child(
                            col()
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .gap(space::X4)
                                .child(join_command(th, &pairing.link))
                                .child(under),
                        ),
                )
        }
        (None, None) => col()
            .w_full()
            .gap(space::X6)
            .child(crate::machines::reach::control(s, th))
            .child(
                row()
                    .gap(space::X2)
                    .child(
                        Button::new("Add a machine")
                            .tone(Tone::Secondary)
                            .look(if ob.pairing_ask.busy() {
                                Look::Busy
                            } else {
                                Look::Rest
                            })
                            .build(th)
                            .key("machine-add")
                            .on_press(|s: &mut State| s.add_machine()),
                    )
                    // SSH bootstrap (P2)
                    .child(ssh_button(th)),
            ),
    };
    (
        "Other machines",
        "Add another machine".into(),
        format!(
            "Run one line on it and it joins {name}. The link works once, for 15 minutes. You can add machines any time from Machines."
        ),
        content,
        Some(("Finish".into(), true)),
    )
}

// SSH bootstrap (P2)
/// "Add over SSH": the Machines screen's sheet, over onboarding.
fn ssh_button(th: &Theme) -> El {
    Button::new("Add over SSH")
        .tone(Tone::Quiet)
        .build(th)
        .key("machine-add-ssh")
        .on_press(State::open_ssh)
}

/// The line another machine runs to join, in a well, wrapping inside it.
fn join_command(th: &Theme, link: &str) -> El {
    glass::well(
        th,
        col()
            .key("pairing-command")
            .w_full()
            .px(space::X4)
            .py(space::X3)
            .child(text::para(th, breakable(&format!("ftll join '{link}'")), text::CODE).color(th.ink)),
        radius::CONTROL,
    )
}

/// `s` with zero-width breaks after a link's separators and inside long runs, so a long link
/// wraps in its well instead of running out of it. Display only: Copy copies the real text.
fn breakable(s: &str) -> String {
    const RUN: usize = 20;
    let mut out = String::with_capacity(s.len() + s.len() / 8);
    let mut run = 0;
    for c in s.chars() {
        out.push(c);
        run = if c == ' ' { 0 } else { run + 1 };
        if matches!(c, '/' | '?' | '&' | '#' | '=' | '.') || run >= RUN {
            out.push('\u{200B}');
            run = 0;
        }
    }
    out
}

/// Seconds since the Unix epoch, for a pairing link's time left. Display only.
fn wall_now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn done(s: &State, th: &Theme) -> Page {
    let ob = &s.onboarding;
    let name = machine(s);
    let lines = ledger_lines()
        .into_iter()
        .filter_map(|(step, label)| {
            let fact = match step {
                Some(step) => ob.fact(step),
                None => None,
            };
            fact.map(|f| (label.to_owned(), value(th, f.to_owned())))
        })
        .collect();
    let chosen = super::chosen_project(s);
    let primary = match &chosen {
        Some(p) => format!("Open {}", p.name),
        None => "Open FTLL".into(),
    };
    (
        "Ready",
        format!("{name} is set up"),
        match &chosen {
            Some(p) => format!("A first thread in {} is waiting for its first message.", p.name),
            None => "Add a project from the sidebar whenever you're ready.".into(),
        },
        facts(th, "done-facts", lines),
        Some((primary, true)),
    )
}
