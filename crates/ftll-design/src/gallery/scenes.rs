use crate::kit;
use crate::parts::{
    self, Answer, BoardLook, Button, FieldState, Glyph, Keys, Look, MachineState, MessageState, PaneRow,
    ToastKind, Tone, ToolState, answered_line, board_card, chip, count_pill, decision_card, decision_record,
    dialog, empty_state, field, key_cap, lane, link_chip, live_mark, mark, menu, palette_empty, palette_item,
    state_pill, tabs, toast, tool_group, tool_line, top_bar, user_message,
};
use crate::theme::text::{self, line, para};
use crate::theme::{Status, Theme, glass, size, space};
use rune::{El, TextEdit, Tx, col, el, row};
use rune_kit::{
    ButtonVariant, Dialog, Markdown, Menu, MenuItem, Popover, Select, SelectAppearance, TextInput,
};

use super::fixtures::{self, Draft};
use super::{Frame, G, data, screens};

pub const INDEX: &str = "screen/fleet";

#[derive(Clone, Copy, PartialEq, Eq)]
enum On {
    Field,
    Pane,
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
        On::Field => inner,
        On::Pane => glass::pane(th, inner.padding(space::X2)),
        On::Card => glass::card(th, inner.padding(space::X4)),
    };
    el().w_full()
        .h_full()
        .child(crate::theme::field(th))
        .child(col().w_full().h_full().center().padding(space::X8).child(surface))
}

fn pane_rows(th: &Theme, target: PaneRow) -> El {
    specimen(
        th,
        On::Pane,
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

fn marks(th: &Theme, on: On) -> El {
    let cell = |s: Status| {
        row()
            .w(120.0)
            .gap(space::X2 + 2.0)
            .center_y()
            .child(if s == Status::Running {
                live_mark(th, s)
            } else {
                mark(th, s)
            })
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
                    .tone(Tone::Signal)
                    .keys(Keys::Return)
                    .look(look)
                    .build(th),
            )
            .child(
                Button::new("Open pull request")
                    .tone(Tone::Action)
                    .look(look)
                    .build(th),
            )
            .child(
                Button::new("Wait for Linux")
                    .tone(Tone::Plain)
                    .look(look)
                    .build(th),
            )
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
        On::Pane,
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

fn bar_over(th: &Theme, content: bool) -> El {
    let bar = top_bar(
        th,
        "Outbox answers reach the captain",
        vec![
            chip(th, Some(Glyph::Folder), "ftll", false, Look::Rest),
            chip(th, Some(Glyph::Branch), "feat/outbox-delivery", true, Look::Rest),
            el().grow(1.0),
            state_pill(th, Status::Waiting, "Waiting on you"),
        ],
    );
    let under = col()
        .absolute(space::X8, 4.0)
        .w(640.0)
        .gap(space::X2)
        .child(para(th, data::STREAM, text::READ).color(th.ink))
        .child(tool_line(
            th,
            ToolState::Done,
            "Edited",
            "crates/ftll-commander/src/outbox.rs",
            "+34 −9",
        ));
    let mut stage = el().w(720.0).h(160.0).clip_soft(0.0);
    if content {
        stage = stage.child(under);
    }
    stage = stage.child(el().absolute(0.0, 20.0).w_full().px(space::X2).child(bar));
    specimen(th, On::Field, 720.0, stage)
}

fn approval_scene(th: &Theme, state: &str) -> El {
    let cmd = "cargo sqlx migrate run --database-url sqlite://$HOME/.ftll/commander.db";
    let body = match state {
        "waiting" => fixtures::approval(
            th,
            "Run a command outside the worktree?",
            "forge, 2 min ago",
            cmd,
            false,
            false,
        ),
        "focused" => fixtures::approval(
            th,
            "Run a command outside the worktree?",
            "forge, 2 min ago",
            cmd,
            true,
            false,
        ),
        "allowed" => answered_line(th, true, "cargo sqlx migrate run"),
        "denied" => answered_line(th, false, "cargo sqlx migrate run"),
        "expired" => fixtures::approval(
            th,
            "Run a command outside the worktree?",
            "forge, 12 min ago",
            cmd,
            false,
            true,
        ),
        _ => col()
            .w_full()
            .gap(space::X2 + 2.0)
            .child(fixtures::approval(
                th,
                "Run a command outside the worktree?",
                "forge, 2 min ago",
                cmd,
                true,
                false,
            ))
            .child(fixtures::approval(
                th,
                "Edit 3 files outside the project?",
                "forge, 1 min ago",
                "~/.cargo/git/checkouts/rune/crates/rune-kit/src/overlays/popover.rs and 2 more",
                false,
                false,
            )),
    };
    specimen(th, On::Field, size::MEASURE, body)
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
            .child(para(th, "Runs ftlld 0.1.0 over SSH from studio.", text::UI).color(th.ink2))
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
                    "Commander",
                    TextInput::new(&TextEdit::new(""))
                        .label("Commander")
                        .placeholder("Set by studio")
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
        "markdown" | "code" => On::Field,
        _ => On::Card,
    };
    specimen(th, on, if on == On::Field { size::MEASURE } else { 560.0 }, body)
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
    "pane/count-pill/rest" => |th, _, _| specimen(th, On::Pane, 248.0, parts::nav_row(th, "Needs you", false, Some(count_pill(th, 3)))),

    "status/mark/on-pane" => |th, _, _| marks(th, On::Pane),
    "status/mark/on-card" => |th, _, _| marks(th, On::Card),
    "status/mark/on-field" => |th, _, _| marks(th, On::Field),

    "control/button/rest" => |th, _, _| buttons(th, Look::Rest),
    "control/button/hover" => |th, _, _| buttons(th, Look::Hover),
    "control/button/pressed" => |th, _, _| buttons(th, Look::Pressed),
    "control/button/focus" => |th, _, _| buttons(th, Look::Focus),
    "control/button/disabled" => |th, _, _| buttons(th, Look::Disabled),
    "control/button/busy" => |th, _, _| buttons(th, Look::Busy),
    "control/key-cap/rest" => |th, _, _| hug(th, On::Pane, row().gap(space::X2).child(key_cap(th, Keys::Text("esc"))).child(key_cap(th, Keys::Return)).child(key_cap(th, Keys::CmdReturn)).child(key_cap(th, Keys::Text("⌘ 2")))),
    "control/chip/rest" => |th, _, _| hug(th, On::Card, row().gap(space::X2).child(chip(th, Some(Glyph::Folder), "ftll", false, Look::Rest)).child(chip(th, None, "forge", false, Look::Rest)).child(chip(th, Some(Glyph::Branch), "feat/outbox-delivery", true, Look::Rest))),
    "control/chip/hover" => |th, _, _| hug(th, On::Card, row().gap(space::X2).child(link_chip(th, Some(Glyph::Folder), "ftll", false)).child(chip(th, Some(Glyph::Branch), "feat/outbox-delivery", true, Look::Hover))),
    "control/state-pill/waiting" => |th, _, _| hug(th, On::Card, row().child(state_pill(th, Status::Waiting, "Waiting on you"))),
    "control/state-pill/running" => |th, _, _| hug(th, On::Card, row().child(state_pill(th, Status::Running, "Running"))),
    "control/state-pill/failed" => |th, _, _| hug(th, On::Card, row().child(state_pill(th, Status::Failed, "Failed"))),
    "control/tabs/first" => |th, _, _| tabs_at(th, 0, None, None),
    "control/tabs/middle" => |th, _, _| tabs_at(th, 2, None, None),
    "control/tabs/last" => |th, _, _| tabs_at(th, 3, None, None),
    "control/tabs/hover" => |th, _, _| tabs_at(th, 0, Some(1), None),
    "control/tabs/focus" => |th, _, _| tabs_at(th, 0, None, Some(0)),
    "control/field/empty" => |th, _, _| specimen(th, On::Card, 360.0, field(th, "Machine name", "forge", "", FieldState::Empty, "")),
    "control/field/filled" => |th, _, _| specimen(th, On::Card, 360.0, field(th, "Machine name", "forge", "relay-1", FieldState::Filled, "")),
    "control/field/focus" => |th, _, _| specimen(th, On::Card, 360.0, field(th, "Machine name", "forge", "relay-1", FieldState::Focus, "")),
    "control/field/invalid" => |th, _, _| specimen(th, On::Card, 360.0, field(th, "Machine name", "forge", "relay one", FieldState::Invalid, "Use letters, digits and dashes.")),

    "bar/top-bar/over-nothing" => |th, _, _| bar_over(th, false),
    "bar/top-bar/over-content" => |th, _, _| bar_over(th, true),

    "transcript/user-message/rest" => |th, _, _| specimen(th, On::Field, size::MEASURE, user_message(th, "When I answer a decision in the Outbox the captain never hears about it. Find where the answer is dropped and wire it through.", MessageState::Rest)),
    "transcript/user-message/hover" => |th, _, _| specimen(th, On::Field, size::MEASURE, user_message(th, "When I answer a decision in the Outbox the captain never hears about it. Find where the answer is dropped and wire it through.", MessageState::Hover)),
    "transcript/user-message/editing" => |th, _, _| specimen(th, On::Field, size::MEASURE, user_message(th, "When I answer a decision in the Outbox the captain never hears about it. Find where the answer is dropped and wire it through.", MessageState::Editing)),
    "transcript/user-message/queued" => |th, _, _| specimen(th, On::Field, size::MEASURE, user_message(th, "Then run the commander tests and open the pull request.", MessageState::Queued)),
    "transcript/markdown/settled" => |th, s, l| kit_scene(th, s, "markdown", l),
    "transcript/markdown/streaming" => |th, _, _| specimen(th, On::Field, size::MEASURE, rune::text(data::streamed(data::MID_STREAM)).key("streaming").font(th.text(text::READ)).color(th.ink).wrap().max_w(size::PROSE).reveal(crate::theme::motion::reveal(th) as f32)),
    "transcript/tool-line/running" => |th, _, _| specimen(th, On::Field, size::MEASURE, tool_line(th, ToolState::Running, "Running", "cargo check -p ftll-commander", "8 s")),
    "transcript/tool-line/done" => |th, _, _| specimen(th, On::Field, size::MEASURE, tool_line(th, ToolState::Done, "Edited", "crates/ftll-commander/src/outbox.rs", "+34 −9")),
    "transcript/tool-line/failed" => |th, _, _| specimen(th, On::Field, size::MEASURE, tool_line(th, ToolState::Failed, "Ran", "cargo test -p ftll-commander", "2 failed")),
    "transcript/tool-line/waiting" => |th, _, _| specimen(th, On::Field, size::MEASURE, tool_line(th, ToolState::Waiting, "Waiting to run", "cargo sqlx migrate run", "needs you")),
    "transcript/tool-line/collapsed" => |th, _, _| specimen(th, On::Field, size::MEASURE, tool_group(th, "group", "Read 1 file, searched once, edited 2 files", vec![], false)),
    "transcript/tool-line/expanded" => |th, _, _| specimen(th, On::Field, size::MEASURE, tool_group(th, "group", "Read 1 file, searched once, edited 2 files", vec![
        tool_line(th, ToolState::Done, "Read", "crates/ftll-commander/src/outbox.rs", "212 lines"),
        tool_line(th, ToolState::Done, "Searched", "rg -n \"Answered\" crates/", "7 matches"),
        tool_line(th, ToolState::Done, "Edited", "crates/ftll-commander/src/outbox.rs", "+34 −9"),
        tool_line(th, ToolState::Done, "Edited", "crates/ftll-commander/src/captain.rs", "+19 −6"),
    ], true)),

    "dock/approval/waiting" => |th, _, _| approval_scene(th, "waiting"),
    "dock/approval/focused" => |th, _, _| approval_scene(th, "focused"),
    "dock/approval/allowed" => |th, _, _| approval_scene(th, "allowed"),
    "dock/approval/denied" => |th, _, _| approval_scene(th, "denied"),
    "dock/approval/expired" => |th, _, _| approval_scene(th, "expired"),
    "dock/approval/stacked" => |th, _, _| approval_scene(th, "stacked"),
    "dock/question/waiting" => |th, _, _| specimen(th, On::Field, size::MEASURE, fixtures::question(th, Answer::Pending { chosen: None })),
    "dock/question/chosen" => |th, _, _| specimen(th, On::Field, size::MEASURE, fixtures::question(th, Answer::Pending { chosen: Some(0) })),
    "dock/question/answered" => |th, _, _| specimen(th, On::Field, size::MEASURE, fixtures::question(th, Answer::Chose(fixtures::OPTIONS[0].0))),
    "dock/composer/empty" => |th, _, _| specimen(th, On::Field, size::MEASURE, fixtures::composer(th, "Ask forge to do something", "", Draft::Empty)),
    "dock/composer/typing" => |th, _, _| specimen(th, On::Field, size::MEASURE, fixtures::composer(th, "", "Wire the answer through to the captain and add a test that", Draft::Typing)),
    "dock/composer/running" => |th, _, _| specimen(th, On::Field, size::MEASURE, fixtures::composer(th, "Queue a follow-up", "", Draft::Running)),
    "dock/composer/disabled" => |th, _, _| specimen(th, On::Field, size::MEASURE, fixtures::composer(th, "", "", Draft::Disabled)),
    "dock/composer/attachments" => |th, _, _| specimen(th, On::Field, size::MEASURE, fixtures::composer(th, "Say what to do with them", "", Draft::Attachments)),
    "dock/composer/queued" => |th, _, _| specimen(th, On::Field, size::MEASURE, fixtures::composer(th, "Queue another", "", Draft::Queued)),
    "dock/composer/drag-over" => |th, _, _| specimen(th, On::Field, size::MEASURE, fixtures::composer(th, "Ask forge to do something", "", Draft::DragOver)),

    "fleet/decision/rest" => |th, _, _| specimen(th, On::Field, 900.0, decision_card(th, false, "Glass popover rims", "thread on relay-1, 6 min ago", "Wants to edit 3 files in ~/.cargo/git/checkouts/rune.", None, vec![Button::new("Allow once").build(th), Button::new("Deny").tone(Tone::Quiet).build(th)])),
    "fleet/decision/focused" => |th, _, _| specimen(th, On::Field, 900.0, decision_card(th, true, "Parity", "captain in ftll, 2 min ago", "PR 41 is green on macOS. The Linux check is still queued behind forge. Merge now or wait?", None, vec![Button::new("Merge now").tone(Tone::Signal).keys(Keys::Return).build(th), Button::new("Wait for Linux").build(th)])),
    "fleet/decision/answering" => |th, _, _| specimen(th, On::Field, 900.0, decision_card(th, true, "Parity", "captain in ftll, 2 min ago", "PR 41 is green on macOS. The Linux check is still queued behind forge. Merge now or wait?", None, vec![Button::new("Merge now").tone(Tone::Signal).look(Look::Busy).build(th), Button::new("Wait for Linux").look(Look::Disabled).build(th)])),
    "fleet/decision/answered" => |th, _, _| specimen(th, On::Field, 900.0, col().w_full().child(line(th, "Answered today", text::UI).color(th.ink3).px(space::X4).pb(space::X1)).child(decision_record(th, "Parity", "Merged PR 41", "2 min ago")).child(decision_record(th, "Glass popover rims", "Allowed once", "6 min ago"))),
    "fleet/machine/online" => |th, _, _| specimen(th, On::Field, 360.0, fixtures::machine(th, MachineState::Online, "relay-1", "Linux, VPS", &[Status::Running, Status::Waiting, Status::Done], 0.12, (0.37, "3 GB"))),
    "fleet/machine/busy" => |th, _, _| specimen(th, On::Field, 360.0, fixtures::machine(th, MachineState::Busy, "forge", "Linux, 32 cores", &[Status::Running, Status::Running, Status::Running, Status::Waiting, Status::Running, Status::Failed, Status::Running], 0.91, (0.69, "44 GB"))),
    "fleet/machine/offline" => |th, _, _| specimen(th, On::Field, 360.0, fixtures::machine(th, MachineState::Offline, "attic", "Linux", &[], 0.0, (0.0, ""))),
    "fleet/machine/mismatch" => |th, _, _| specimen(th, On::Field, 360.0, fixtures::machine(th, MachineState::Mismatch, "forge", "Linux, 32 cores", &[], 0.0, (0.0, ""))),
    "fleet/machine/pairing" => |th, _, _| specimen(th, On::Field, 360.0, fixtures::machine(th, MachineState::Pairing, "forge", "Linux, joining", &[], 0.0, (0.0, ""))),

    "board/card/rest" => |th, _, _| specimen(th, On::Field, 260.0, board_card(th, Status::Running, "Right panel: diff tab", "Parity on forge", "#45", BoardLook::Rest)),
    "board/card/hover" => |th, _, _| specimen(th, On::Field, 260.0, board_card(th, Status::Running, "Right panel: diff tab", "Parity on forge", "#45", BoardLook::Hover)),
    "board/card/waiting" => |th, _, _| specimen(th, On::Field, 260.0, board_card(th, Status::Waiting, "Answers resume the captain that asked", "Parity on forge", "#44", BoardLook::Rest)),
    "board/card/done" => |th, _, _| specimen(th, On::Field, 260.0, board_card(th, Status::Done, "Event log in SQLite", "You, Monday", "PR 35", BoardLook::Rest)),
    "board/card/dragging" => |th, _, _| specimen(th, On::Field, 260.0, board_card(th, Status::Idle, "Command palette", "Unassigned", "#49", BoardLook::Dragging)),
    "board/lane/drop-target" => |th, _, _| specimen(th, On::Field, 560.0, row().w_full().gap(space::X2 + 2.0)
        .child(lane(th, "Backlog", 2, vec![board_card(th, Status::Idle, "Settings", "Unassigned", "#50", BoardLook::Rest)], false))
        .child(lane(th, "In flight", 1, vec![board_card(th, Status::Running, "Terminal over the protocol", "Parity on relay-1", "#46", BoardLook::Rest)], true))),

    "float/palette/open" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(parts::palette_layer(th, Some(screens::palette_over(th, parts::palette_query(th, "out"), (l.width, l.height))), (l.width, l.height), |s: &mut G, _: &mut Tx| s.palette = false))),
    "float/palette/filtered" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(parts::palette_layer(th, Some(parts::palette(th, parts::palette_query(th, "sqlx"), vec![
        parts::list_group(th, "Waiting on you"),
        palette_item(th, true, Some(Status::Waiting), "Run cargo sqlx migrate run", "Approval on forge", Some(Keys::Return)),
    ], 1, (l.width, l.height))), (l.width, l.height), |s: &mut G, _: &mut Tx| s.palette = false))),
    "float/palette/empty" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(parts::palette_layer(th, Some(parts::palette(th, parts::palette_query(th, "rollback attic"), vec![palette_empty(th)], 0, (l.width, l.height))), (l.width, l.height), |s: &mut G, _: &mut Tx| s.palette = false))),
    "float/menu/open" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(menu_layer(th, false))),
    "float/menu/nested" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(menu_layer(th, true))),
    "float/dialog/rest" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(dialog(th, "Route this thread to relay-1?", "Its worktree is copied to relay-1 and the agent continues there. forge keeps the branch.", vec![Button::new("Cancel").tone(Tone::Quiet).keys(Keys::Text("esc")).build(th), Button::new("Route to relay-1").tone(Tone::Action).keys(Keys::Return).build(th)]))),
    "float/dialog/destructive" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(dialog(th, "Delete this thread?", "Its transcript and its worktree on forge are removed. The branch stays.", vec![Button::new("Keep it").tone(Tone::Quiet).keys(Keys::Text("esc")).build(th), destructive(th)]))),
    "float/toast/info" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(toast_layer(th, ToastKind::Info, "Pull request 41 merged", "", "View"))),
    "float/toast/error" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(toast_layer(th, ToastKind::Error, "forge stopped answering", "Its 7 threads keep running and resume when it returns.", "Retry"))),
    "float/toast/decision" => |th, s, l| screens::thread(th, s, (l.width, l.height), Some(toast_layer(th, ToastKind::Decision, "Parity is waiting on you", "Merge PR 41 now or wait for Linux?", "Open"))),

    "empty/state/threads" => |th, _, _| specimen(th, On::Field, size::PROSE, empty_state(th, "No threads in ftll yet", "A thread is one agent working in its own worktree on one of your machines.", Button::new("New thread").tone(Tone::Action).keys(Keys::Text("⌘ N")).build(th))),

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
    "screen/thread" => |th, s, l| screens::thread(th, s, (l.width, l.height), None),
    "screen/thread-narrow" => |th, s, l| screens::thread(th, s, (l.width, l.height), None),
    "screen/thread-narrow-panel" => |th, s, l| screens::thread(th, s, (l.width, l.height), None),
    "screen/captain" => |th, s, l| screens::captain(th, s, (l.width, l.height)),
    "screen/project" => |th, s, l| screens::project(th, s, (l.width, l.height)),
    "screen/palette" => |th, s, l| screens::palette(th, s, (l.width, l.height)),

    "perf/thread-streaming" => |th, s, l| screens::palette(th, s, (l.width, l.height)),
    "perf/idle" => |th, s, l| screens::thread(th, s, (l.width, l.height), None),
    "perf/breathing" => |th, s, l| screens::project(th, s, (l.width, l.height)),

    "motion/palette/open" => |th, s, l| screens::palette(th, s, (l.width, l.height)),
    "motion/approval/arrive" => |th, s, l| screens::thread(th, s, (l.width, l.height), None),
}

fn destructive(th: &Theme) -> El {
    Button::new("Delete thread")
        .tone(Tone::Plain)
        .keys(Keys::CmdReturn)
        .build(th)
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
                parts::menu_row(th, "studio", false, false, None),
                parts::menu_row(th, "relay-1", true, false, None),
                parts::menu_row(th, "attic (offline)", false, false, None),
            ],
        )));
    }
    el().absolute(0.0, 0.0).w_full().h_full().child(at)
}

fn toast_layer(th: &Theme, kind: ToastKind, title: &str, detail: &str, action: &str) -> El {
    el().absolute(0.0, 0.0).w_full().h_full().child(
        el().pin(
            None,
            None,
            Some(size::PANEL + space::X8 + size::GUTTER),
            Some(space::X8 + 260.0),
        )
        .child(toast(th, kind, title, detail, action)),
    )
}
