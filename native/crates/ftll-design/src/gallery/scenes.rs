use crate::kit;
use crate::parts::{
    self, Answer, BoardLook, Button, FieldState, Keys, Look, MachineState, MessageState, PaneRow, ToastKind,
    Tone, ToolState, answered_line, board_card, chip, count, decision_card, decision_record, dialog,
    empty_line, field, key_cap, lane, link_chip, mark, menu, palette_empty, palette_item, segmented, state,
    state_at, switch, tabs, toast, tool_group, tool_line, user_message,
};
use crate::theme::dither::{self, Spec, id};
use crate::theme::text::{self, line, para};
use crate::theme::{Status, Theme, brand, glass, mark as ftll_mark, motion, radius, size, space};
use rune::{El, TextEdit, Tx, col, el, row};
use rune_kit::{
    ButtonVariant, Dialog, Markdown, Menu, MenuItem, Popover, Select, SelectAppearance, TextInput,
};

use super::fixtures::{self, Draft};
use super::{Frame, G, data, onboarding, screens};

pub const INDEX: &str = "screen/fleet";

#[derive(Clone, Copy, PartialEq, Eq)]
enum On {
    Base,
    Card,
}

fn specimen(th: &Theme, on: On, w: f32, content: El) -> El {
    place(th, on, col().w(w).gap(space::X2).child(content))
}

fn hug(th: &Theme, on: On, content: El) -> El {
    place(th, on, row().gap(space::X2).center_y().child(content))
}

fn place(th: &Theme, on: On, inner: El) -> El {
    let surface = match on {
        On::Base => inner,
        On::Card => glass::card(th, inner.padding(space::X4)),
    };
    el().w_full()
        .h_full()
        .fill(th.base)
        .child(col().w_full().h_full().center().padding(space::X8).child(surface))
}

fn pane_rows(th: &Theme, target: PaneRow) -> El {
    specimen(
        th,
        On::Base,
        size::SIDEBAR - 2.0 * space::X2,
        col()
            .w_full()
            .child(PaneRow::new("ftll").meta("9").build(th))
            .child(target.build(th))
            .child(
                PaneRow::new("Event log in SQLite")
                    .thread()
                    .status(Status::Done)
                    .meta("1h")
                    .build(th),
            ),
    )
}

fn identity(th: &Theme) -> El {
    row()
        .w_full()
        .h_full()
        .fill(brand::palette(th).background)
        .center()
        .gap(space::X8)
        .child(brand::symbol(th, 112.))
        .child(brand::wordmark(th, 438.))
}

fn type_sample(th: &Theme) -> El {
    let p = brand::palette(th);
    let lamp = |label, ink| {
        col()
            .gap(space::X2)
            .child(el().size(112., 4.).fill(ink))
            .child(line(th, label, text::CAPTION).color(p.muted_foreground))
    };
    col().w_full().h_full().fill(p.background).center().child(
        col()
            .gap(space::X8)
            .child(
                row()
                    .center_y()
                    .gap(space::X4)
                    .child(line(th, "01", brand::pixel(48., 400., 56.)).color(p.foreground))
                    .child(
                        col()
                            .child(line(th, "Construct", brand::TITLE).color(p.foreground))
                            .child(line(th, "this-mac", brand::CODE).color(p.muted_foreground)),
                    ),
            )
            .child(line(th, "This Mac runs your threads.", brand::BODY).color(p.foreground))
            .child(
                row()
                    .gap(space::X4)
                    .child(lamp("Running", p.live))
                    .child(lamp("Waiting", p.signal))
                    .child(lamp("Failed", p.destructive))
                    .child(lamp("Offline", p.muted_foreground)),
            ),
    )
}

fn marks(th: &Theme, on: On) -> El {
    let cell = |s: Status| {
        row()
            .w(120.0)
            .gap(space::X2)
            .center_y()
            .child(mark(th, s))
            .child(line(th, s.name(), text::UI).color(th.ink2))
    };
    specimen(
        th,
        on,
        480.0,
        col()
            .gap(space::X3)
            .child(row().children(Status::ALL[..4].iter().map(|s| cell(*s))))
            .child(row().children(Status::ALL[4..].iter().map(|s| cell(*s)))),
    )
}

fn buttons(th: &Theme, look: Look) -> El {
    hug(
        th,
        On::Card,
        row()
            .gap(space::X3)
            .center_y()
            .child(
                Button::new("Allow once")
                    .tone(Tone::Primary)
                    .keys(Keys::Return)
                    .look(look)
                    .build(th),
            )
            .child(Button::new("Wait for Linux").look(look).build(th))
            .child(
                Button::new("Deny")
                    .tone(Tone::Quiet)
                    .keys(Keys::Text("esc"))
                    .look(look)
                    .build(th),
            ),
    )
}

fn tabs_at(th: &Theme, on: usize, hover: Option<usize>, focus: Option<usize>) -> El {
    hug(
        th,
        On::Base,
        tabs(
            th,
            "tabs",
            &["Diff", "Terminal", "Files", "Plan"],
            on,
            hover,
            focus,
        ),
    )
}

fn approval_scene(th: &Theme, which: &str) -> El {
    let cmd = "cargo sqlx migrate run --database-url sqlite://$HOME/.ftll/commander.db";
    let q = "Run a command outside the worktree?";
    let body = match which {
        "waiting" => fixtures::approval(th, q, "forge, 2 min ago", cmd, false, false),
        "focused" => fixtures::approval(th, q, "forge, 2 min ago", cmd, true, false),
        "allowed" => answered_line(th, true, "cargo sqlx migrate run"),
        "denied" => answered_line(th, false, "cargo sqlx migrate run"),
        "expired" => fixtures::approval(th, q, "forge, 12 min ago", cmd, false, true),
        _ => col()
            .w_full()
            .gap(space::X3)
            .child(fixtures::approval(th, q, "forge, 2 min ago", cmd, true, false))
            .child(fixtures::approval(
                th,
                "Edit 3 files outside the project?",
                "forge, 1 min ago",
                "~/.cargo/git/checkouts/rune/crates/rune-kit/src/overlays/popover.rs and 2 more",
                false,
                false,
            )),
    };
    specimen(th, On::Base, size::MEASURE, body)
}

fn kit_scene(th: &Theme, s: &G, which: &str, frame: &mut Frame) -> El {
    let layer = &mut frame.overlays;
    let k = kit::kit(th);
    let noop = |_: &mut G| {};
    let body = match which {
        "markdown" => Markdown::new(data::ANSWER).style(kit::markdown(th)).build(&k),
        "code" => Markdown::new(
            &data::ANSWER[data::ANSWER.find("```rust").unwrap_or(0)
                ..data::ANSWER.find("```diff").unwrap_or(data::ANSWER.len())],
        )
        .style(kit::markdown(th))
        .build(&k),
        "diff" => kit::diff_view(th, "kit-diff", |s: &G| &s.diff, |s: &mut G| &mut s.diff)
            .build(s, &k)
            .h(420.0),
        "menu" => Menu::new("kit-menu")
            .label("Thread actions")
            .trigger(Button::new("Thread actions").build(th))
            .open(true)
            .on_close(noop)
            .item(MenuItem::new("Rename").key("rename").on_select(noop))
            .item(MenuItem::new("Move to project").key("move").on_select(noop))
            .separator_keyed("sep")
            .item(
                MenuItem::new("Delete thread")
                    .key("delete")
                    .danger(true)
                    .on_select(noop),
            )
            .build(&k, layer),
        "popover" => Popover::new("kit-popover")
            .trigger(Button::new("forge").build(th))
            .title("forge")
            .description("Linux, 32 cores. 7 threads, 1 waiting on you.")
            .child(para(th, "Runs FTLL 0.1.0 over SSH from stapler.", text::UI).color(th.ink2))
            .open(true)
            .on_close(noop)
            .build(&k, layer),
        "dialog" => {
            Dialog::new("kit-dialog", "Delete this thread?")
                .description("Its transcript and worktree on forge are removed. The branch stays.")
                .fit()
                .open(true)
                .on_close(noop)
                .child(
                    row()
                        .w_full()
                        .padding(space::X5)
                        .gap(space::X2)
                        .justify_end()
                        .child(
                            rune_kit::Button::new("Keep it")
                                .variant(ButtonVariant::Ghost)
                                .build(&k),
                        )
                        .child(
                            rune_kit::Button::new("Delete thread")
                                .variant(ButtonVariant::Danger)
                                .build(&k),
                        ),
                )
                .build(&k, layer);
            el()
        }
        "select" => Select::new(
            "kit-select",
            &["Opus 5.5", "Sonnet 5.5", "Haiku 5.5", "big-pickle"],
        )
        .label("Model")
        .appearance(SelectAppearance::Field)
        .width(220.0)
        .current(Some("Opus 5.5"))
        .open(true)
        .on_toggle(noop)
        .on_close(noop)
        .on_choose(|_: &mut G, _: &str, _| {})
        .build(&k, layer),
        "text-input" => {
            let field = |label: &str, input: El| {
                col()
                    .w_full()
                    .gap(6.0)
                    .child(line(th, label, text::UI_STRONG).color(th.ink))
                    .child(input)
            };
            col()
                .w(320.0)
                .gap(space::X4)
                .child(field(
                    "Machine name",
                    TextInput::new(&TextEdit::new(""))
                        .label("Machine name")
                        .placeholder("forge")
                        .build(&k),
                ))
                .child(field(
                    "Address",
                    TextInput::new(&TextEdit::new("relay-1.tail.net"))
                        .label("Address")
                        .build(&k),
                ))
                .child(field(
                    "Pairing code",
                    TextInput::new(&TextEdit::new("4829"))
                        .label("Pairing code")
                        .invalid(true)
                        .description("Six digits, as forge shows them.")
                        .build(&k),
                ))
                .child(field(
                    "Construct",
                    TextInput::new(&TextEdit::new(""))
                        .label("Construct")
                        .placeholder("Set by stapler")
                        .disabled(true)
                        .build(&k),
                ))
        }
        _ => row()
            .gap(space::X3)
            .child(
                rune_kit::Button::new("Open pull request")
                    .variant(ButtonVariant::Contrast)
                    .build(&k),
            )
            .child(
                rune_kit::Button::new("Wait")
                    .variant(ButtonVariant::Neutral)
                    .build(&k),
            )
            .child(
                rune_kit::Button::new("Cancel")
                    .variant(ButtonVariant::Ghost)
                    .build(&k),
            )
            .child(
                rune_kit::Button::new("Delete")
                    .variant(ButtonVariant::Danger)
                    .build(&k),
            )
            .child(
                rune_kit::Button::new("Disabled")
                    .variant(ButtonVariant::Neutral)
                    .disabled(true)
                    .build(&k),
            ),
    };
    let on = match which {
        "markdown" | "code" => On::Base,
        _ => On::Card,
    };
    specimen(th, on, if on == On::Base { size::MEASURE } else { 560.0 }, body)
}

fn ticks_scene(th: &Theme, s: &G) -> El {
    let target = |i: usize, name: &str| {
        let b = glass::card(
            th,
            row()
                .key(format!("target-{name}"))
                .w(200.0)
                .h(64.0)
                .center()
                .child(line(th, name, text::UI_STRONG).color(th.ink)),
        );
        if s.decision_focus % 3 == i {
            parts::ticks(b, th.ink2, "demo")
        } else {
            b
        }
    };
    hug(
        th,
        On::Base,
        row()
            .gap(space::X8)
            .child(target(0, "First"))
            .child(target(1, "Second"))
            .child(target(2, "Third")),
    )
}

fn labels(th: &Theme) -> El {
    specimen(
        th,
        On::Base,
        440.0,
        col()
            .gap(space::X4)
            .child(parts::label(th, "Waiting on you", th.signal))
            .child(parts::label(th, "Machines", th.ink2))
            .child(parts::label(th, "The construct", th.ink3))
            .child(
                row()
                    .gap(space::X3)
                    .center_y()
                    .child(line(th, "Figures", text::UI).color(th.ink3))
                    .child(line(th, "31 of 48 MB  6 s left  CPU 38%", text::FIGURE).color(th.ink2)),
            ),
    )
}

fn decode_steps(th: &Theme) -> El {
    specimen(
        th,
        On::Base,
        440.0,
        col()
            .gap(space::X3)
            .children((0..=motion::DECODE_STEPS).map(|step| {
                row()
                    .gap(space::X4)
                    .center_y()
                    .child(
                        line(th, format!("step {step}"), text::FIGURE)
                            .color(th.ink3)
                            .w(56.0),
                    )
                    .child(state_at(th, Status::Waiting, "Waiting on you", step))
            })),
    )
}

fn dither_mode(th: &Theme, s: &G, which: &str) -> El {
    let tick = s.pacer.tick();
    let cell = |name: &str, e: El| {
        col()
            .gap(space::X2)
            .child(parts::label(th, name, th.ink3))
            .child(e)
    };
    let body = match which {
        "glyphs" => cell(
            "Glyphs: the onboarding landscape",
            dither::slot(th, id::SPECIMEN, Spec::glyphs(th, 2.0).fade(0.55)).w(620.0).h(240.0),
        ),
        "mark" => row()
            .gap(space::X10)
            .items_end()
            .child(cell(
                "Mark: resolved, 6 pt pixels",
                dither::slot(th, id::SPECIMEN, Spec::mark(th, ftll_mark::HERO, 0.0)).size(300.0, 70.0),
            ))
            .child(cell("Mark: rects, 1.5 pt", row().h(70.0).center_y().child(parts::brand(th)))),
        "bars" => col()
            .w(640.0)
            .gap(space::X3)
            .child(
                row()
                    .w_full()
                    .gap(space::X3)
                    .child(col().grow(1.0).shrink().w(0.0).child(fixtures::machine(th, id::METER, MachineState::Online, "stapler", "construct")))
                    .child(col().grow(1.0).shrink().w(0.0).child(fixtures::machine(th, id::METER + 1, MachineState::Busy, "forge", "linux, 32 cores"))),
            )
            .child(
                row()
                    .w_full()
                    .gap(space::X3)
                    .child(col().grow(1.0).shrink().w(0.0).child(fixtures::machine(th, id::METER + 2, MachineState::Online, "relay-1", "linux, vps")))
                    .child(col().grow(1.0).shrink().w(0.0).child(fixtures::machine(th, id::METER + 3, MachineState::Offline, "attic", "linux"))),
            ),
        "progress" => cell(
            "Progress: stepping at 12 fps",
            col().w(420.0).child(parts::progress_block(th, id::PROGRESS, 0.64, true, tick, "31 of 48 MB", "6 s left")),
        ),
        "thinking" => cell("Thinking: stepping at 12 fps", parts::running(th, id::THINKING, tick, "Writing")),
        "field" => cell(
            "Field: empty states and card bands",
            dither::slot(th, id::SPECIMEN, Spec::field(th, 4.0)).w(620.0).h(200.0),
        ),
        // A band flush with a card's rounded corners: the slot is cut by them.
        "clip" => glass::card_at(
            th,
            col()
                .w(520.0)
                .clip_rounded(radius::STAGE)
                .child(parts::band(th, id::SPECIMEN, Spec::glyphs(th, 3.0).intensity(1.0), 160.0))
                .child(col().w_full().padding(space::X6).gap(space::X2).child(parts::label(th, "Rounded clip", th.ink3)).child(para(th, "The band's pixels stop at the card's 20 pt corners, as Rune clips its own fills.", text::READ).color(th.ink2))),
            radius::STAGE,
        ),
        _ => el(),
    };
    hug(th, On::Base, body)
}

fn texture(th: &Theme) -> El {
    specimen(
        th,
        On::Base,
        560.0,
        col()
            .gap(space::X4)
            .child(parts::empty_state(
                th,
                id::EMPTY,
                parts::EMPTY_BAND,
                "Texture",
                "One field",
                "Full, Quiet at 45%, or Off: a flat well in its place.",
                Button::new("Open Settings").build(th),
            ))
            .child(fixtures::machine(
                th,
                id::METER,
                MachineState::Online,
                "stapler",
                "construct",
            )),
    )
}

/// Every dither mode and every status mark on one sheet.
fn dither_specimen(th: &Theme, s: &G) -> El {
    let tick = s.pacer.tick();
    let cell = |name: &str, e: El| {
        col()
            .gap(space::X2)
            .child(parts::label(th, name, th.ink3))
            .child(e)
    };
    el().w_full().h_full().fill(th.base).child(
        col()
            .w_full()
            .h_full()
            .padding(space::X10)
            .gap(space::X8)
            .child(cell(
                "Glyphs: onboarding landscape",
                dither::slot(th, id::SPECIMEN, Spec::glyphs(th, 2.0).fade(0.55))
                    .w_full()
                    .h(260.0),
            ))
            .child(
                row()
                    .w_full()
                    .gap(space::X12)
                    .items_end()
                    .child(cell(
                        "Mark: resolved",
                        dither::slot(th, id::SPECIMEN + 1, Spec::mark(th, ftll_mark::HERO, 0.0))
                            .size(300.0, 70.0),
                    ))
                    .child(cell(
                        "Mark: rects",
                        row().h(70.0).center_y().child(parts::brand(th)),
                    ))
                    .child(cell(
                        "Bars: machine load",
                        dither::slot(th, id::SPECIMEN + 2, Spec::bars(th, &fixtures::LOAD_FORGE))
                            .size(240.0, size::METER),
                    ))
                    .child(cell(
                        "Progress",
                        col().w(260.0).child(parts::progress_block(
                            th,
                            id::PROGRESS,
                            0.64,
                            true,
                            tick,
                            "31 of 48 MB",
                            "6 s left",
                        )),
                    ))
                    .child(cell("Thinking", parts::thinking(th, id::THINKING, tick, th.ink2))),
            )
            .child(cell(
                "Field: empty states, card bands",
                dither::slot(th, id::SPECIMEN + 3, Spec::field(th, 4.0))
                    .w_full()
                    .h(150.0),
            ))
            .child(
                row()
                    .gap(space::X5)
                    .children(Status::ALL.map(|st| parts::marked(th, st, st.name()))),
            ),
    )
}

fn sidebar_brand(th: &Theme, place: parts::BrandPlace) -> El {
    el().w_full().h_full().fill(th.base).child(
        row()
            .w_full()
            .h_full()
            .child(
                glass::pane(th, el().w(size::SIDEBAR).h_full(), glass::RIGHT).child(screens::sidebar(
                    th,
                    screens::Here::Fleet,
                    place,
                    false,
                )),
            )
            .child(el().grow(1.0)),
    )
}

/// A logo candidate in its three places: the sidebar's brand slot (with the rows under it for
/// scale), the app icon, and the onboarding hero.
fn logo_scene(th: &Theme, c: crate::theme::logo::Candidate) -> El {
    use crate::theme::{icon, logo};
    let slot = glass::pane(
        th,
        col().w(256.0).h_full().pt(space::X8).px(space::X4).gap(space::X3),
        glass::RIGHT,
    )
    .child(
        row()
            .h(24.0)
            .center_y()
            .child(logo::lockup(c, 18.0, th.ink, th.ink2)),
    )
    .child(
        col()
            .gap(space::X1)
            .child(
                row()
                    .h(size::ROW)
                    .gap(space::X2)
                    .center_y()
                    .child(icon::icon(&icon::SQUARE_PEN, th.ink2))
                    .child(line(th, "New thread", text::UI).color(th.ink)),
            )
            .child(
                row()
                    .h(size::ROW)
                    .gap(space::X2)
                    .center_y()
                    .child(icon::icon(&icon::SEARCH, th.ink2))
                    .child(line(th, "Search", text::UI).color(th.ink)),
            ),
    );
    el().w_full()
        .h_full()
        .fill(th.base)
        .child(
            row()
                .w_full()
                .h_full()
                .child(slot)
                .child(el().w(320.0).h_full().center().child(logo::app_icon(c, 200.0)))
                .child(el().grow(1.0).h_full().center().child(logo::hero(th, c))),
        )
        .child({
            // Its number and name, for the contact sheet; a finalist says so, the winner too.
            let n = logo::Candidate::ALL.iter().position(|x| *x == c).unwrap_or(0) + 1;
            let tag = if c == logo::WINNER && !logo::FINALISTS.is_empty() {
                "  winner"
            } else if logo::FINALISTS.contains(&c) {
                "  finalist"
            } else {
                ""
            };
            line(th, format!("{n}  {}{tag}", c.key()), text::FIGURE)
                .color(th.ink3)
                .absolute(576.0 + space::X4, space::X4)
        })
}

macro_rules! scenes {
    ($($name:literal => $draw:expr),* $(,)?) => {
        pub const SCENES: &[(&str, fn(&mut G))] = &[$(($name, |s: &mut G| s.open($name))),*];

        pub fn draw(name: &str, th: &Theme, s: &G, layer: &mut Frame) -> El {
            let draw: fn(&Theme, &G, &mut Frame) -> El = match name {
                $($name => $draw,)*
                _ => |th, s, l| screens::fleet(th, s, (l.width, l.height)),
            };
            draw(th, s, layer)
        }
    };
}

scenes! {
    "pane/row/rest" => |th, _, _| pane_rows(th, PaneRow::new("Right panel: diff tab").thread().status(Status::Idle).meta("3h")),
    "pane/row/hover" => |th, _, _| pane_rows(th, PaneRow::new("Right panel: diff tab").thread().status(Status::Idle).meta("3h").look(Look::Hover)),
    "pane/row/selected" => |th, _, _| pane_rows(th, PaneRow::new("Right panel: diff tab").thread().status(Status::Idle).meta("3h").selected(true)),
    "pane/row/waiting" => |th, _, _| pane_rows(th, PaneRow::new("Outbox answers reach the captain").thread().status(Status::Waiting).meta("2m")),
    "pane/row/running" => |th, _, _| pane_rows(th, PaneRow::new("Terminal over the protocol").thread().status(Status::Running).meta("now")),
    "pane/row/failed" => |th, _, _| pane_rows(th, PaneRow::new("Checkpoint rollback").thread().status(Status::Failed).meta("14m")),
    "pane/row/done" => |th, _, _| pane_rows(th, PaneRow::new("Split the protocol into modules").thread().status(Status::Done).meta("3h")),
    "pane/row/offline" => |th, _, _| pane_rows(th, PaneRow::new("attic").status(Status::Offline).meta("offline")),
    "pane/row/focus" => |th, _, _| pane_rows(th, PaneRow::new("Right panel: diff tab").thread().status(Status::Idle).meta("3h").look(Look::Focus)),
    "pane/row/renaming" => |th, _, _| pane_rows(th, PaneRow::new("Right panel: diff tab").thread().status(Status::Idle).renaming()),
    "pane/row/dragging" => |th, _, _| pane_rows(th, PaneRow::new("Right panel: diff tab").thread().status(Status::Idle).meta("3h").dragging()),
    "pane/count/rest" => |th, _, _| specimen(th, On::Base, 244.0, parts::nav_row(th, "Needs you", false, Some(count(th, 3)))),
    "pane/sidebar/brand-header" => |th, _, _| sidebar_brand(th, parts::BrandPlace::Header),
    "pane/sidebar/brand-title-row" => |th, _, _| sidebar_brand(th, parts::BrandPlace::TitleRow),

    "status/mark/on-base" => |th, _, _| marks(th, On::Base),
    "status/mark/on-card" => |th, _, _| marks(th, On::Card),

    "control/button/rest" => |th, _, _| buttons(th, Look::Rest),
    "control/button/hover" => |th, _, _| buttons(th, Look::Hover),
    "control/button/pressed" => |th, _, _| buttons(th, Look::Pressed),
    "control/button/focus" => |th, _, _| buttons(th, Look::Focus),
    "control/button/disabled" => |th, _, _| buttons(th, Look::Disabled),
    "control/button/busy" => |th, _, _| buttons(th, Look::Busy),
    "control/button/large" => |th, _, _| hug(th, On::Card, row().gap(space::X3).child(Button::new("Continue").tone(Tone::Primary).keys(Keys::Return).large().build(th)).child(Button::new("Back").tone(Tone::Quiet).keys(Keys::Text("esc")).large().build(th))),
    "control/key-cap/rest" => |th, _, _| hug(th, On::Base, row().gap(space::X2).child(key_cap(th, Keys::Text("esc"))).child(key_cap(th, Keys::Return)).child(key_cap(th, Keys::CmdReturn)).child(key_cap(th, Keys::Text("⌘2")))),
    "control/chip/rest" => |th, _, _| hug(th, On::Base, row().gap(space::X2).child(chip(th, "ftll", false, Look::Rest)).child(chip(th, "forge", false, Look::Rest)).child(chip(th, "feat/outbox-delivery", true, Look::Rest))),
    "control/chip/hover" => |th, _, _| hug(th, On::Base, row().gap(space::X2).child(link_chip(th, "ftll", false)).child(chip(th, "feat/outbox-delivery", true, Look::Hover))),
    "control/state/waiting" => |th, _, _| hug(th, On::Base, row().child(state(th, Status::Waiting, "Waiting on you"))),
    "control/state/running" => |th, _, _| hug(th, On::Base, row().child(state(th, Status::Running, "Running"))),
    "control/state/failed" => |th, _, _| hug(th, On::Base, row().child(state(th, Status::Failed, "Failed"))),
    "control/state/done" => |th, _, _| hug(th, On::Base, row().child(state(th, Status::Done, "Done"))),
    "control/tabs/first" => |th, _, _| tabs_at(th, 0, None, None),
    "control/tabs/middle" => |th, _, _| tabs_at(th, 2, None, None),
    "control/tabs/last" => |th, _, _| tabs_at(th, 3, None, None),
    "control/tabs/hover" => |th, _, _| tabs_at(th, 0, Some(1), None),
    "control/tabs/focus" => |th, _, _| tabs_at(th, 0, None, Some(0)),
    "control/segmented/rest" => |th, _, _| hug(th, On::Card, row().gap(space::X4).child(segmented(th, "theme", &["System", "Dark", "Light"], 1)).child(segmented(th, "motion", &["Full", "Reduced"], 0))),
    "control/switch/states" => |th, _, _| hug(th, On::Card, row().gap(space::X4).child(switch(th, "on", true)).child(switch(th, "off", false))),
    "control/field/empty" => |th, _, _| specimen(th, On::Card, 360.0, field(th, "Machine name", "forge", "", FieldState::Empty, "")),
    "control/field/filled" => |th, _, _| specimen(th, On::Card, 360.0, field(th, "Machine name", "forge", "relay-1", FieldState::Filled, "")),
    "control/field/focus" => |th, _, _| specimen(th, On::Card, 360.0, field(th, "Machine name", "forge", "relay-1", FieldState::Focus, "")),
    "control/field/invalid" => |th, _, _| specimen(th, On::Card, 360.0, field(th, "Machine name", "forge", "relay one", FieldState::Invalid, "Use letters, digits and dashes.")),

    "pixel/ticks/rest" => |th, s, _| ticks_scene(th, s),
    "pixel/cursor/rest" => |th, _, _| hug(th, On::Card, parts::palette_query(th, "out")),
    "pixel/label/sentence-case" => |th, _, _| labels(th),
    "pixel/label/decode" => |th, _, _| decode_steps(th),
    "pixel/plan/rest" => |th, _, _| hug(th, On::Base, row().gap(space::X3).center_y().child(parts::plan_bar(th, &[Status::Done, Status::Done, Status::Done, Status::Waiting, Status::Running, Status::Failed, Status::Idle, Status::Idle])).child(line(th, "3 of 8 merged, 1 waits on you", text::UI).color(th.ink2))),
    "pixel/brand/mark" => |th, _, _| hug(th, On::Base, parts::brand(th)),

    "brand/identity" => |th, _, _| identity(th),
    "brand/construct" => |th, _, _| hug(th, On::Base, col().items_center().gap(space::X6)
        .child(row().center_y().gap(space::X6)
            .children([16., 22., 24., 32., 48., 64.].map(|size| brand::construct(th, size))))
        .child(row().center_y().gap(space::X6)
            .child(brand::construct(th, 110.))
            .child(brand::construct(th, 360.))
            .child(brand::maya(th, 205.)))),
    "brand/network-devices" => |th, _, _| {
        use crate::theme::onboarding::Device::*;
        hug(th, On::Base, row().gap(space::X6).children([Server, Studio, Mac, Vm, Terminal].map(|device| {
            col().items_center().gap(space::X6).children([128., 84., 48.].map(|size| device.icon(size)))
        })))
    },
    "brand/type" => |th, _, _| type_sample(th),
    "brand/wind" => |th, _, _| brand::launch(th, 0.1 / brand::LAUNCH_SECONDS as f32, false),
    "brand/storm" => |th, _, _| brand::launch(th, 0.4 / brand::LAUNCH_SECONDS as f32, false),
    "brand/swirl" => |th, _, _| brand::launch(th, 0.65 / brand::LAUNCH_SECONDS as f32, false),
    "brand/coalesce" => |th, _, _| brand::launch(th, 0.95 / brand::LAUNCH_SECONDS as f32, false),
    "brand/launch" => |th, _, _| brand::launch(th, 1., false),
    "brand/reduced" => |th, _, _| brand::launch(th, 0., true),
    "logo/app-icon" => |_, _, _| brand::app_icon(crate::theme::logo::ICON_CANVAS, false),
    "logo/beta-icon" => |_, _, _| brand::app_icon(crate::theme::logo::ICON_CANVAS, true),
    "logo/wordmark" => |th, _, _| logo_scene(th, crate::theme::logo::Candidate::Wordmark),
    "logo/lower" => |th, _, _| logo_scene(th, crate::theme::logo::Candidate::Lower),
    "logo/italic-f" => |th, _, _| logo_scene(th, crate::theme::logo::Candidate::ItalicF),
    "logo/streaks" => |th, _, _| logo_scene(th, crate::theme::logo::Candidate::Streaks),
    "logo/tile" => |th, _, _| logo_scene(th, crate::theme::logo::Candidate::Tile),
    "logo/pixel" => |th, _, _| logo_scene(th, crate::theme::logo::Candidate::Pixel),
    "logo/pixel-trail" => |th, _, _| logo_scene(th, crate::theme::logo::Candidate::PixelTrail),
    "logo/pixel-f" => |th, _, _| logo_scene(th, crate::theme::logo::Candidate::PixelF),

    "dither/glyphs/rest" => |th, s, _| dither_mode(th, s, "glyphs"),
    "dither/mark/rest" => |th, s, _| dither_mode(th, s, "mark"),
    "dither/bars/machines" => |th, s, _| dither_mode(th, s, "bars"),
    "dither/progress/live" => |th, s, _| dither_mode(th, s, "progress"),
    "dither/thinking/live" => |th, s, _| dither_mode(th, s, "thinking"),
    "dither/field/rest" => |th, s, _| dither_mode(th, s, "field"),
    "dither/clip/rounded" => |th, s, _| dither_mode(th, s, "clip"),
    "dither/texture/full" => |th, _, _| texture(th),
    "dither/texture/quiet" => |th, _, _| texture(th),
    "dither/texture/off" => |th, _, _| texture(th),
    "dither/specimen" => |th, s, _| dither_specimen(th, s),

    "transcript/user-message/rest" => |th, _, _| specimen(th, On::Base, size::MEASURE, user_message(th, "When I answer a decision in the Outbox the captain never hears about it. Find where the answer is dropped and wire it through.", MessageState::Rest)),
    "transcript/user-message/hover" => |th, _, _| specimen(th, On::Base, size::MEASURE, user_message(th, "When I answer a decision in the Outbox the captain never hears about it. Find where the answer is dropped and wire it through.", MessageState::Hover)),
    "transcript/user-message/editing" => |th, _, _| specimen(th, On::Base, size::MEASURE, user_message(th, "When I answer a decision in the Outbox the captain never hears about it. Find where the answer is dropped and wire it through.", MessageState::Editing)),
    "transcript/user-message/queued" => |th, _, _| specimen(th, On::Base, size::MEASURE, user_message(th, "Then run the construct tests and open the pull request.", MessageState::Queued)),
    "transcript/markdown/settled" => |th, s, l| kit_scene(th, s, "markdown", l),
    "transcript/markdown/streaming" => |th, _, _| specimen(th, On::Base, size::MEASURE, rune::text(data::streamed(data::MID_STREAM)).key("streaming").font(th.text(text::READ)).color(th.ink).wrap().max_w(size::PROSE).reveal(motion::reveal(th) as f32)),
    "transcript/running/writing" => |th, s, _| specimen(th, On::Base, size::MEASURE, col().gap(space::X2).child(para(th, data::streamed(data::MID_STREAM), text::READ).color(th.ink).max_w(size::PROSE)).child(parts::running(th, id::THINKING, s.pacer.tick(), "Writing"))),
    "transcript/tool-line/running" => |th, _, _| specimen(th, On::Base, size::MEASURE, tool_line(th, ToolState::Running, "Running", "cargo check -p ftll-commander", "8 s")),
    "transcript/tool-line/done" => |th, _, _| specimen(th, On::Base, size::MEASURE, tool_line(th, ToolState::Done, "Edited", "crates/ftll-commander/src/outbox.rs", "+34 -9")),
    "transcript/tool-line/failed" => |th, _, _| specimen(th, On::Base, size::MEASURE, tool_line(th, ToolState::Failed, "Ran", "cargo test -p ftll-commander", "2 failed")),
    "transcript/tool-line/waiting" => |th, _, _| specimen(th, On::Base, size::MEASURE, tool_line(th, ToolState::Waiting, "Waiting", "cargo sqlx migrate run", "needs you")),
    "transcript/tool-line/collapsed" => |th, _, _| specimen(th, On::Base, size::MEASURE, tool_group(th, "group", "Read 1 file, searched once, edited 2 files", vec![], false)),
    "transcript/tool-line/expanded" => |th, _, _| specimen(th, On::Base, size::MEASURE, tool_group(th, "group", "Read 1 file, searched once, edited 2 files", vec![
        tool_line(th, ToolState::Done, "Read", "crates/ftll-commander/src/outbox.rs", "212 lines"),
        tool_line(th, ToolState::Done, "Searched", "rg -n \"Answered\" crates/", "7 matches"),
        tool_line(th, ToolState::Done, "Edited", "crates/ftll-commander/src/outbox.rs", "+34 -9"),
        tool_line(th, ToolState::Done, "Edited", "crates/ftll-commander/src/captain.rs", "+19 -6"),
    ], true)),

    "dock/approval/waiting" => |th, _, _| approval_scene(th, "waiting"),
    "dock/approval/focused" => |th, _, _| approval_scene(th, "focused"),
    "dock/approval/allowed" => |th, _, _| approval_scene(th, "allowed"),
    "dock/approval/denied" => |th, _, _| approval_scene(th, "denied"),
    "dock/approval/expired" => |th, _, _| approval_scene(th, "expired"),
    "dock/approval/stacked" => |th, _, _| approval_scene(th, "stacked"),
    "dock/question/waiting" => |th, _, _| specimen(th, On::Base, size::MEASURE, fixtures::question(th, Answer::Pending { chosen: None, typed: false })),
    "dock/question/chosen" => |th, _, _| specimen(th, On::Base, size::MEASURE, fixtures::question(th, Answer::Pending { chosen: Some(0), typed: false })),
    "dock/question/answered" => |th, _, _| specimen(th, On::Base, size::MEASURE, fixtures::question(th, Answer::Chose(fixtures::OPTIONS[0].0))),
    "dock/composer/empty" => |th, _, _| specimen(th, On::Base, size::MEASURE, fixtures::composer(th, "Ask forge to do something", "", Draft::Empty)),
    "dock/composer/typing" => |th, _, _| specimen(th, On::Base, size::MEASURE, fixtures::composer(th, "", "Wire the answer through to the captain and add a test that", Draft::Typing)),
    "dock/composer/running" => |th, _, _| specimen(th, On::Base, size::MEASURE, fixtures::composer(th, "Queue a follow-up", "", Draft::Running)),
    "dock/composer/disabled" => |th, _, _| specimen(th, On::Base, size::MEASURE, fixtures::composer(th, "", "", Draft::Disabled)),
    "dock/composer/attachments" => |th, _, _| specimen(th, On::Base, size::MEASURE, fixtures::composer(th, "Say what to do with them", "", Draft::Attachments)),
    "dock/composer/queued" => |th, _, _| specimen(th, On::Base, size::MEASURE, fixtures::composer(th, "Queue another", "", Draft::Queued)),
    "dock/composer/drag-over" => |th, _, _| specimen(th, On::Base, size::MEASURE, fixtures::composer(th, "Ask forge to do something", "", Draft::DragOver)),

    "fleet/decision/table" => |th, s, _| specimen(th, On::Base, 900.0, screens::fleet_decisions(th, s.decision_focus)),
    "fleet/decision/rest" => |th, _, _| specimen(th, On::Base, 900.0, decision_card(th, false, "Popover rims", "thread on relay-1, 6 min ago", "Wants to edit 3 files in ~/.cargo/git/checkouts/rune.", None, vec![Button::new("Allow once").build(th), Button::new("Deny").tone(Tone::Quiet).build(th)])),
    "fleet/decision/focused" => |th, _, _| specimen(th, On::Base, 900.0, decision_card(th, true, "Parity", "captain in ftll, 2 min ago", "PR 41 is green on macOS. The Linux check is still queued behind forge. Merge now or wait?", None, vec![Button::new("Merge now").tone(Tone::Primary).keys(Keys::Return).build(th), Button::new("Wait for Linux").build(th)])),
    "fleet/decision/answering" => |th, _, _| specimen(th, On::Base, 900.0, decision_card(th, true, "Parity", "captain in ftll, 2 min ago", "PR 41 is green on macOS. The Linux check is still queued behind forge. Merge now or wait?", None, vec![Button::new("Merge now").tone(Tone::Primary).look(Look::Busy).build(th), Button::new("Wait for Linux").look(Look::Disabled).build(th)])),
    "fleet/decision/answered" => |th, _, _| specimen(th, On::Base, 900.0, col().w_full().child(parts::heading(th, "Answered today", "2")).child(decision_record(th, "Parity", "Merged PR 41", "2 min ago")).child(decision_record(th, "Popover rims", "Allowed once", "6 min ago"))),
    "fleet/machine/online" => |th, _, _| specimen(th, On::Base, 360.0, fixtures::machine(th, id::METER, MachineState::Online, "relay-1", "linux, vps")),
    "fleet/machine/busy" => |th, _, _| specimen(th, On::Base, 360.0, fixtures::machine(th, id::METER, MachineState::Busy, "forge", "linux, 32 cores")),
    "fleet/machine/offline" => |th, _, _| specimen(th, On::Base, 360.0, fixtures::machine(th, id::METER, MachineState::Offline, "attic", "linux")),
    "fleet/machine/mismatch" => |th, _, _| specimen(th, On::Base, 360.0, fixtures::machine(th, id::METER, MachineState::Mismatch, "forge", "linux, 32 cores")),
    "fleet/machine/pairing" => |th, _, _| specimen(th, On::Base, 360.0, fixtures::machine(th, id::METER, MachineState::Pairing, "forge", "linux, joining")),

    "board/card/rest" => |th, _, _| specimen(th, On::Base, 260.0, board_card(th, Status::Running, "Right panel: diff tab", "Parity on forge", "#45", BoardLook::Rest)),
    "board/card/hover" => |th, _, _| specimen(th, On::Base, 260.0, board_card(th, Status::Running, "Right panel: diff tab", "Parity on forge", "#45", BoardLook::Hover)),
    "board/card/waiting" => |th, _, _| specimen(th, On::Base, 260.0, board_card(th, Status::Waiting, "Answers resume the captain that asked", "Parity on forge", "#44", BoardLook::Rest)),
    "board/card/done" => |th, _, _| specimen(th, On::Base, 260.0, board_card(th, Status::Done, "Event log in SQLite", "You, Monday", "PR 35", BoardLook::Rest)),
    "board/card/dragging" => |th, _, _| specimen(th, On::Base, 260.0, board_card(th, Status::Idle, "Command palette", "unassigned", "#49", BoardLook::Dragging)),
    "board/lane/drop-target" => |th, _, _| specimen(th, On::Base, 560.0, row().w_full().gap(space::X3)
        .child(lane(th, "Backlog", 2, vec![board_card(th, Status::Idle, "Settings", "unassigned", "#50", BoardLook::Rest)], false))
        .child(lane(th, "In flight", 1, vec![board_card(th, Status::Running, "Terminal over the protocol", "Parity on relay-1", "#46", BoardLook::Rest)], true))),

    "float/palette/open" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(parts::palette_layer(th, Some(screens::palette_over(th, parts::palette_query(th, "out"), (l.width, l.height))), (l.width, l.height), |s: &mut G, _: &mut Tx| s.palette = false))),
    "float/palette/filtered" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(parts::palette_layer(th, Some(parts::palette(th, parts::palette_query(th, "sqlx"), vec![
        parts::list_group(th, "Waiting on you"),
        palette_item(th, true, Some(Status::Waiting), "Run cargo sqlx migrate run", "approval on forge", Some(Keys::Return)),
    ], 1, (l.width, l.height))), (l.width, l.height), |s: &mut G, _: &mut Tx| s.palette = false))),
    "float/palette/empty" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(parts::palette_layer(th, Some(parts::palette(th, parts::palette_query(th, "rollback attic"), vec![palette_empty(th)], 0, (l.width, l.height))), (l.width, l.height), |s: &mut G, _: &mut Tx| s.palette = false))),
    "float/menu/open" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(menu_layer(th, false))),
    "float/menu/nested" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(menu_layer(th, true))),
    "float/dialog/rest" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(dialog(th, "Route this thread to relay-1?", "Its worktree is copied to relay-1 and the agent continues there. forge keeps the branch.", vec![Button::new("Cancel").tone(Tone::Quiet).keys(Keys::Text("esc")).build(th), Button::new("Route to relay-1").tone(Tone::Primary).keys(Keys::Return).build(th)]))),
    "float/dialog/destructive" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(dialog(th, "Delete this thread?", "Its transcript and its worktree on forge are removed. The branch stays.", vec![Button::new("Keep it").tone(Tone::Quiet).keys(Keys::Text("esc")).build(th), Button::new("Delete thread").keys(Keys::CmdReturn).build(th)]))),
    "float/toast/info" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(toast_layer(th, ToastKind::Info, "Pull request 41 merged", "", "View"))),
    "float/toast/error" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(toast_layer(th, ToastKind::Error, "forge stopped answering", "Its 7 threads keep running and resume when it returns.", "Retry"))),
    "float/toast/decision" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(toast_layer(th, ToastKind::Decision, "Parity is waiting on you", "Merge PR 41 now or wait for Linux?", "Open"))),

    "empty/state/needs-you" => |th, _, _| specimen(th, On::Base, 860.0, parts::empty_state(th, id::EMPTY, parts::EMPTY_BAND, "Needs you", "Nothing is waiting on you", "14 threads are running on 3 machines. When one of them needs a decision it lands here and in the sidebar, and nowhere else.", parts::action_with_key(th, "Open Fleet", "⌘1"))),
    "empty/state/threads" => |th, _, _| specimen(th, On::Base, size::PROSE, empty_line(th, "No threads in ftll yet", "A thread is one agent working in its own worktree on one of your machines.", Button::new("New thread").tone(Tone::Primary).keys(Keys::Text("⌘N")).build(th))),

    "kit/markdown/document" => |th, s, l| kit_scene(th, s, "markdown", l),
    "kit/code/rust" => |th, s, l| kit_scene(th, s, "code", l),
    "kit/diff/unified" => |th, s, l| kit_scene(th, s, "diff", l),
    "kit/menu/open" => |th, s, l| kit_scene(th, s, "menu", l),
    "kit/popover/open" => |th, s, l| kit_scene(th, s, "popover", l),
    "kit/dialog/open" => |th, s, l| kit_scene(th, s, "dialog", l),
    "kit/select/open" => |th, s, l| kit_scene(th, s, "select", l),
    "kit/text-input/states" => |th, s, l| kit_scene(th, s, "text-input", l),
    "kit/button/variants" => |th, s, l| kit_scene(th, s, "button", l),

    "screen/fleet" => |th, s, l| screens::fleet(th, s, (l.width, l.height)),
    "screen/fleet-presence" => |th, s, l| screens::fleet(th, s, (l.width, l.height)),
    "screen/fleet-brand-title-row" => |th, s, l| screens::fleet(th, s, (l.width, l.height)),
    "screen/needs" => |th, s, l| screens::needs(th, s, (l.width, l.height)),
    "screen/empty" => |th, s, l| screens::empty(th, s, (l.width, l.height)),
    "screen/thread" => |th, s, l| screens::thread(th, s, (l.width, l.height), None),
    "screen/thread-presence" => |th, s, l| screens::thread(th, s, (l.width, l.height), None),
    "screen/thread-narrow" => |th, s, l| screens::thread(th, s, (l.width, l.height), None),
    "screen/thread-narrow-panel" => |th, s, l| screens::thread(th, s, (l.width, l.height), None),
    "screen/captain" => |th, s, l| screens::captain(th, s, (l.width, l.height)),
    "screen/project" => |th, s, l| screens::project(th, s, (l.width, l.height)),
    "screen/settings" => |th, s, l| screens::settings(th, s, (l.width, l.height)),
    "screen/palette" => |th, s, l| screens::palette(th, s, (l.width, l.height)),

    "onboarding/hero" => |th, s, l| onboarding::view(th, s, (l.width, l.height)),
    "onboarding/providers" => |th, s, l| onboarding::view(th, s, (l.width, l.height)),
    "onboarding/installing" => |th, s, l| onboarding::view(th, s, (l.width, l.height)),
    "onboarding/answered" => |th, s, l| onboarding::view(th, s, (l.width, l.height)),

    "perf/thread-streaming" => |th, s, l| screens::palette(th, s, (l.width, l.height)),
    "perf/idle" => |th, s, l| screens::project(th, s, (l.width, l.height)),
    "perf/hero-reveal" => |th, s, l| onboarding::view(th, s, (l.width, l.height)),
    "perf/live" => |th, s, l| onboarding::view(th, s, (l.width, l.height)),

    "motion/palette/open" => |th, s, l| screens::palette(th, s, (l.width, l.height)),
    "motion/approval/arrive" => |th, s, l| screens::thread(th, s, (l.width, l.height), None),
    "motion/ticks/move" => |th, s, l| screens::fleet(th, s, (l.width, l.height)),
    "motion/label/decode" => |th, s, l| screens::needs(th, s, (l.width, l.height)),
    "motion/onboarding/next" => |th, s, l| onboarding::view(th, s, (l.width, l.height)),
}

fn menu_layer(th: &Theme, nested: bool) -> El {
    let main = menu(
        th,
        "thread-menu",
        fixtures::thread_menu_rows(th, if nested { 2 } else { 0 }),
    );
    let mut at = row().absolute(296.0, 62.0).gap(space::X1).child(main);
    if nested {
        at = at.child(el().pt(2.0 * size::ROW + space::X1).child(parts::submenu(
            th,
            "machine-menu",
            vec![
                parts::menu_row(th, "stapler", false, false, None),
                parts::menu_row(th, "relay-1", true, false, None),
                parts::menu_row(th, "attic (offline)", false, false, None),
            ],
        )));
    }
    el().absolute(0.0, 0.0).w_full().h_full().child(at)
}

fn toast_layer(th: &Theme, kind: ToastKind, title: &str, detail: &str, action: &str) -> El {
    el().absolute(0.0, 0.0).w_full().h_full().child(
        el().pin(None, None, Some(size::PANEL + space::X8), Some(space::X8 + 280.0))
            .child(toast(th, kind, title, detail, action)),
    )
}
