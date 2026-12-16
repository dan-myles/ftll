//! The reference screens of DESIGN-v3 section 6, with fixed data from FTLL's own world.

use crate::kit;
use crate::parts::{
    self, BoardLook, BrandPlace, Button, Keys, Look, MachineState, PaneRow, Panel, Stage, Tone, ToolState,
    board_card, chip, count, decision_card, decision_record, decision_row, decisions, group, heading, label,
    lane, list_group, list_row, mark, nav_row, palette_item, plan_bar, plan_step, running, search_field,
    segmented, side_pane, spawned_row, state_at, switch, tabs, tool_line, top_bar, user_message,
};
use crate::theme::dither::{self, Spec, id};
use crate::theme::glass::{self, BlurSlot};
use crate::theme::text::{self, clipped, line, para};
use crate::theme::{Status, Texture, Theme, motion, radius, size, space};
use rune::{El, Tx, col, el, row};

use super::fixtures::{self, Draft};
use super::{G, data};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Here {
    Fleet,
    Needs,
    Thread,
    Captain,
    Project,
    Settings,
}

/// The sidebar. `calm` is the fleet with nothing waiting: no amber anywhere.
pub fn sidebar(th: &Theme, here: Here, place: BrandPlace, calm: bool) -> El {
    use Status::*;
    let wait = if calm { Running } else { Waiting };
    let meta = |s: &str| line(th, s, text::FIGURE).color(th.ink3);
    let project = |name: &str, n: &str, on: bool| PaneRow::new(name).meta(n).selected(on).build(th);
    let thread = |name: &str, s: Status, m: &str, on: bool| {
        PaneRow::new(name)
            .thread()
            .status(s)
            .meta(m)
            .selected(on)
            .build(th)
    };
    let machine = |name: &str, s: Status, m: &str| PaneRow::new(name).status(s).meta(m).build(th);
    let body = col()
        .w_full()
        .child(el().w_full().px(2.0).child(search_field(th)))
        .child(el().h(space::X3))
        .child(nav_row(th, "Fleet", here == Here::Fleet, Some(meta("⌘1"))))
        .child(nav_row(
            th,
            "Needs you",
            here == Here::Needs,
            (!calm).then(|| count(th, 3)),
        ))
        .child(el().h(space::X3))
        .child(group(th, "Projects", ""))
        .child(project("ftll", "9", here == Here::Project))
        .child(thread("Parity", Running, "captain", here == Here::Captain))
        .child(thread(
            "Outbox answers reach the captain",
            wait,
            "2m",
            here == Here::Thread,
        ))
        .child(thread("Right panel: diff tab", Running, "now", false))
        .child(thread("Terminal over the protocol", Running, "now", false))
        .child(thread("Checkpoint rollback", Failed, "14m", false))
        .child(thread("Event log in SQLite", Done, "1h", false))
        .child(el().h(space::X1))
        .child(project("rune-kit", "3", false))
        .child(thread("Popover rims", wait, "6m", false))
        .child(thread("Markdown table tone", Done, "1d", false))
        .child(el().h(space::X1))
        .child(project("website", "1", false));
    let foot = col()
        .w_full()
        .child(group(th, "Machines", "3 of 4"))
        .child(machine("stapler", Online, "construct"))
        .child(machine("forge", Online, "7"))
        .child(machine("relay-1", Online, "3"))
        .child(machine("attic", Offline, "offline"))
        .child(el().h(space::X2))
        .child(nav_row(th, "Settings", here == Here::Settings, Some(meta("⌘,"))))
        .child(el().h(space::X2));
    parts::sidebar(th, place, body, foot)
}

/// The window around a screen's stage: the sidebar, and the right panel docked at the width
/// there is room for, or over main when it was opened in a window too narrow to dock it.
fn frame(
    th: &Theme,
    s: &G,
    w: f32,
    here: Here,
    stage: Stage,
    panel: Option<(El, f32)>,
    overlays: Vec<El>,
) -> El {
    let room = parts::room(w);
    let mut main = row()
        .grow(1.0)
        .shrink()
        .h_full()
        .child(stage.clear_traffic_lights(!room.sidebar).build());
    match (panel, room.panel) {
        (Some((inner, max)), Panel::Docked(width)) => main = main.child(side_pane(th, width.min(max), inner)),
        (Some((inner, _)), Panel::Overlay) => {
            main = main.child(parts::side_overlay(
                &glass::admitted(th, s.panel_glass),
                s.panel_open.then_some(inner),
                |s: &mut G, _: &mut Tx| s.panel_open = false,
                |s: &mut G, _: &mut Tx| BlurSlot::admit(s, "side-overlay", G::panel_seat),
            ))
        }
        _ => {}
    }
    let calm = s.scene.contains("empty");
    parts::window(
        th,
        s.look,
        room.sidebar.then(|| sidebar(th, here, s.brand, calm)),
        main,
        overlays,
    )
}

/// A bar shows its chips only in a main column at least this wide.
const ROOMY_BAR: f32 = 720.0;

fn roomy(th: &Theme, w: f32, panel: bool) -> bool {
    let room = parts::room(w);
    let main = if panel {
        room.main_width(w)
    } else {
        room.main_width_alone(w)
    };
    main >= ROOMY_BAR * th.text_scale
}

// Fleet

fn answers(th: &Theme, primary: &str, secondary: &str, focused: bool) -> Vec<El> {
    if focused {
        vec![
            Button::new(primary)
                .tone(Tone::Primary)
                .keys(Keys::Return)
                .build(th),
            Button::new(secondary).build(th),
        ]
    } else {
        vec![
            Button::new(primary).build(th),
            Button::new(secondary).tone(Tone::Quiet).build(th),
        ]
    }
}

/// Fleet's decisions table, with the ticks on decision `focus`.
pub fn fleet_decisions(th: &Theme, focus: usize) -> El {
    decisions(
        th,
        vec![
            decision_row(
                th,
                focus == 0,
                "Parity",
                "captain in ftll, 2 min ago",
                "PR 41 is green on macOS. The Linux check is still queued behind forge. Merge now or wait?",
                None,
                answers(th, "Merge now", "Wait for Linux", focus == 0),
            ),
            decision_row(
                th,
                focus == 1,
                "Outbox answers reach the captain",
                "thread on forge, 2 min ago",
                "Wants to run a command outside the worktree.",
                Some("cargo sqlx migrate run --database-url sqlite://$HOME/.ftll/commander.db"),
                answers(th, "Allow once", "Deny", focus == 1),
            ),
            decision_row(
                th,
                focus == 2,
                "Popover rims",
                "thread on relay-1, 6 min ago",
                "Wants to edit 3 files in ~/.cargo/git/checkouts/rune.",
                None,
                answers(th, "Allow once", "Deny", focus == 2),
            ),
        ],
    )
}

/// A captain as Fleet's table shows it.
struct Captain {
    status: Status,
    name: &'static str,
    mission: &'static str,
    steps: &'static [Status],
    progress: &'static str,
    project: &'static str,
}

const CAPTAINS: &[Captain] = {
    use Status::*;
    &[
        Captain {
            status: Waiting,
            name: "Parity",
            mission: "Reach feature parity with T3 Code",
            steps: &[
                Done, Done, Done, Done, Done, Waiting, Running, Running, Idle, Idle, Idle, Idle,
            ],
            progress: "5 of 12, 1 waits",
            project: "ftll",
        },
        Captain {
            status: Running,
            name: "Kit",
            mission: "Theme rune-kit for FTLL",
            steps: &[Done, Done, Running, Idle, Idle],
            progress: "2 of 5",
            project: "rune-kit",
        },
        Captain {
            status: Running,
            name: "Nightly",
            mission: "Dependency bumps and the changelog at 02:00",
            steps: &[Done, Running, Idle],
            progress: "1 of 3",
            project: "ftll",
        },
        Captain {
            status: Failed,
            name: "Release",
            mission: "Cut 0.1.0 for macOS and Linux",
            steps: &[Done, Done, Failed, Idle, Idle, Idle],
            progress: "stopped at notarisation",
            project: "ftll",
        },
    ]
};

fn captain_row(th: &Theme, c: &Captain, wide: bool, last: bool) -> El {
    let k = th.text_scale;
    let mut cells = vec![
        mark(th, c.status),
        line(th, c.name, text::UI_STRONG).color(th.ink).w(72.0 * k),
        clipped(th, c.mission, text::UI)
            .color(th.ink2)
            .grow(1.0)
            .shrink()
            .w(0.0),
    ];
    if wide {
        cells.push(line(th, c.project, text::CODE).color(th.ink3).w(80.0 * k));
        cells.push(plan_bar(th, c.steps).w(100.0));
    }
    cells.push(clipped(th, c.progress, text::FIGURE).color(th.ink3).w(150.0 * k));
    list_row(th, c.name, cells, last)
}

pub fn fleet(th: &Theme, s: &G, win: (f32, f32)) -> El {
    let w = win.0;
    let main_w = parts::room(w).main_width_alone(w);
    let k = th.text_scale;
    let content = (main_w - 2.0 * space::X8).min(1080.0);
    let head = col()
        .w_full()
        .gap(space::X2)
        .child(text::display(th, "3 decisions are waiting on you").color(th.ink))
        .child(
            para(
                th,
                "14 threads are running on 3 machines. attic has been offline since Tuesday.",
                text::READ,
            )
            .color(th.ink2),
        );
    // Four tiles in a row where each keeps room for its figures, else two by two.
    let per_row = if content >= 900.0 * k { 4 } else { 2 };
    let tile = |i: u32, st: MachineState, name: &str, kind: &str| {
        col()
            .grow(1.0)
            .shrink()
            .w(0.0)
            .child(fixtures::machine(th, id::METER + i, st, name, kind))
    };
    let mut tiles = vec![
        tile(0, MachineState::Online, "stapler", "construct"),
        tile(1, MachineState::Busy, "forge", "linux, 32 cores"),
        tile(2, MachineState::Online, "relay-1", "linux, vps"),
        tile(3, MachineState::Offline, "attic", "linux"),
    ];
    let mut rows = Vec::new();
    while !tiles.is_empty() {
        let rest = tiles.split_off(per_row.min(tiles.len()));
        rows.push(row().w_full().gap(space::X3).children(tiles));
        tiles = rest;
    }
    let machines = col()
        .w_full()
        .child(heading(th, "Machines", "3 of 4 online, last hour"))
        .child(col().w_full().gap(space::X3).children(rows));
    let wide = content >= 760.0 * k;
    let captains = col()
        .w_full()
        .child(heading(th, "Captains", "4 standing"))
        .child(glass::card(
            th,
            col().w_full().children(
                CAPTAINS
                    .iter()
                    .enumerate()
                    .map(|(i, c)| captain_row(th, c, wide, i + 1 == CAPTAINS.len())),
            ),
        ));
    let body = col()
        .w_full()
        .max_w(1080.0)
        .gap(space::X8)
        .child(
            col()
                .w_full()
                .gap(space::X6)
                .child(head)
                .child(fleet_decisions(th, s.decision_focus)),
        )
        .child(machines)
        .child(captains);
    let bar = top_bar(
        th,
        "Fleet",
        if roomy(th, w, false) {
            vec![
                line(th, "stapler runs your construct", text::UI).color(th.ink3),
                el().grow(1.0),
                Button::new("New captain").build(th),
                Button::new("New thread").tone(Tone::Primary).build(th),
            ]
        } else {
            vec![
                el().grow(1.0),
                Button::new("New thread").tone(Tone::Primary).build(th),
            ]
        },
    );
    let mut stage = Stage::new(bar, col().w_full().items_center().child(body));
    if s.presence && main_w >= 900.0 {
        stage = stage.above(fleet_band(th, content));
    }
    frame(th, s, w, Here::Fleet, stage, None, vec![])
}

/// A candidate for Fleet's dither presence: a shallow glyph horizon above the headline, as wide
/// as the content. Nothing is read over it. Judged next to the reference: at the height the
/// dither budget allows it reads as a strip of noise, not a landscape, so the gallery shows it
/// only as `screen/fleet-presence`.
pub fn fleet_band(th: &Theme, width: f32) -> El {
    let spec = Spec::glyphs(th, 11.0)
        .place(dither::Place::App)
        .intensity(0.8)
        .reveal(th, motion::FIELD_REVEAL);
    row()
        .w_full()
        .justify_center()
        .px(space::X8)
        .pt(space::X4)
        .child(dither::slot(th, id::PRESENCE, spec).w(width).h(PRESENCE_BAND))
}

/// The Fleet band's height.
pub const PRESENCE_BAND: f32 = 64.0;

// Needs you

fn ask(
    th: &Theme,
    focused: bool,
    who: &str,
    place: &str,
    ask: &str,
    code: Option<&str>,
    actions: Vec<El>,
) -> El {
    decision_card(th, focused, who, place, ask, code, actions)
}

/// A project's name over its asks: a name, so in Geist and its own case, never a label.
fn project_heading(th: &Theme, name: &str, note: &str) -> El {
    row()
        .w_full()
        .center_y()
        .gap(space::X3)
        .child(line(th, name, text::UI_STRONG).color(th.ink))
        .child(line(th, note, text::FIGURE).color(th.ink3))
}

pub fn needs(th: &Theme, s: &G, win: (f32, f32)) -> El {
    let head = col()
        .w_full()
        .gap(space::X2)
        .child(text::display(th, "Needs you").color(th.ink))
        .child(
            para(
                th,
                "3 waiting, oldest 6 minutes. Answers go straight back to whoever asked.",
                text::READ,
            )
            .color(th.ink2),
        );
    let keys = row().flex_wrap().gap(space::X4).center_y().children(
        [
            ("j k", "move"),
            ("↵", "first action"),
            ("1-4", "pick"),
            ("o", "open source"),
        ]
        .map(|(k, what)| {
            row()
                .gap(space::X2)
                .center_y()
                .child(parts::key_cap(th, Keys::Text(k)))
                .child(line(th, what, text::UI).color(th.ink3))
        }),
    );
    let group_ftll = col()
        .w_full()
        .gap(space::X3)
        .child(project_heading(th, "ftll", "2 waiting"))
        .child(ask(
            th,
            true,
            "Parity",
            "captain, 2 min ago",
            "PR 41 is green on macOS. The Linux check is still queued behind forge. Merge now or wait?",
            None,
            answers(th, "Merge now", "Wait for Linux", true),
        ))
        .child(ask(
            th,
            false,
            "Outbox answers reach the captain",
            "thread on forge, 2 min ago",
            "Wants to run a command outside the worktree.",
            Some("cargo sqlx migrate run --database-url sqlite://$HOME/.ftll/commander.db"),
            vec![
                Button::new("Allow once").build(th),
                Button::new("Always").build(th),
                Button::new("Deny").tone(Tone::Quiet).build(th),
            ],
        ));
    let group_kit = col()
        .w_full()
        .gap(space::X3)
        .child(project_heading(th, "rune-kit", "1 waiting"))
        .child(ask(
            th,
            false,
            "Popover rims",
            "thread on relay-1, 6 min ago",
            "Wants to edit 3 files in ~/.cargo/git/checkouts/rune.",
            None,
            answers(th, "Allow once", "Deny", false),
        ));
    let done = col()
        .w_full()
        .child(heading(th, "Answered today", "4"))
        .child(decision_record(
            th,
            "Release",
            "You chose: stop and report",
            "09:12",
        ))
        .child(decision_record(
            th,
            "Terminal over the protocol",
            "Allowed once: cargo test -p ftll-protocol",
            "08:40",
        ))
        .child(decision_record(
            th,
            "Nightly",
            "You chose: skip the major bump",
            "02:04",
        ))
        .child(decision_record(
            th,
            "Event log in SQLite",
            "Denied: rm -rf target",
            "01:51",
        ));
    let body = col()
        .w_full()
        .max_w(860.0)
        .gap(space::X8)
        .child(col().w_full().gap(space::X4).child(head).child(keys))
        .child(group_ftll)
        .child(group_kit)
        .child(done);
    let bar = top_bar(
        th,
        "Needs you",
        vec![
            el().grow(1.0),
            state_at(th, Status::Waiting, "3 waiting", s.decode.step()),
        ],
    );
    frame(
        th,
        s,
        win.0,
        Here::Needs,
        Stage::new(bar, col().w_full().items_center().child(body)),
        None,
        vec![],
    )
}

/// Needs you with nothing waiting: the one place a dither field fills a card, because there is
/// nothing to read yet. No amber anywhere on the screen.
pub fn empty(th: &Theme, s: &G, win: (f32, f32)) -> El {
    let body = col()
        .w_full()
        .max_w(860.0)
        .gap(space::X6)
        .child(parts::empty_state(
            th,
            id::EMPTY,
            parts::empty_band(
                (parts::room(win.0).main_width_alone(win.0) - 2.0 * space::X8).min(860.0),
                win,
            ),
            "Needs you",
            "Nothing is waiting on you",
            "14 threads are running on 3 machines. When one of them needs a decision it lands here and in the sidebar, and nowhere else.",
            parts::action_with_key(th, "Open Fleet", "⌘1"),
        ))
        .child(
            col()
                .w_full()
                .child(heading(th, "Answered today", "4"))
                .child(decision_record(th, "Release", "You chose: stop and report", "09:12")),
        );
    let bar = top_bar(th, "Needs you", vec![]);
    frame(
        th,
        s,
        win.0,
        Here::Needs,
        Stage::new(bar, col().w_full().items_center().child(body)),
        None,
        vec![],
    )
}

// Thread

fn transcript(th: &Theme, s: &G) -> El {
    let shown = s.reply.words();
    let stream = col()
        .w_full()
        .gap(space::X2)
        .child(
            rune::text(data::streamed(shown))
                .key("streaming")
                .font(th.text(text::READ))
                .color(th.ink)
                .wrap()
                .max_w(size::PROSE)
                .reveal(motion::reveal(th) as f32),
        )
        .children(
            s.writing
                .then(|| running(th, id::THINKING, s.pacer.tick(), "Writing")),
        );
    col()
        .w_full()
        .max_w(size::MEASURE)
        .gap(space::X5)
        .child(user_message(th, "The Fleet screen shows three decisions but the dock badge says two. Which one is right?", Default::default()))
        .child(para(th,
            "Three is right. The badge counts Outbox items only and misses approvals raised directly by a thread. I folded approvals into the same queue the Fleet screen reads, so both now come from one count.",
            text::READ,
        ).color(th.ink).max_w(size::PROSE))
        .child(col().w_full().child(tool_line(th, ToolState::Done, "Edited", "crates/ftll-commander/src/queue.rs", "+22 -14")).child(tool_line(th, ToolState::Done, "Ran", "cargo test -p ftll-commander queue", "12 passed")))
        .child(user_message(th, "When I answer a decision in the Outbox the captain never hears about it. Find where the answer is dropped and wire it through.", Default::default()))
        .child(
            col()
                .w_full()
                .child(tool_line(th, ToolState::Done, "Read", "crates/ftll-commander/src/outbox.rs", "212 lines"))
                .child(tool_line(th, ToolState::Done, "Searched", "rg -n \"Answered\" crates/", "7 matches"))
                .child(tool_line(th, ToolState::Done, "Edited", "crates/ftll-commander/src/outbox.rs", "+34 -9"))
                .child(tool_line(th, ToolState::Done, "Edited", "crates/ftll-commander/src/captain.rs", "+19 -6"))
                .child(tool_line(th, ToolState::Waiting, "Waiting", "cargo sqlx migrate run", "needs you"))
                .child(tool_line(th, ToolState::Running, "Running", "cargo check -p ftll-commander", "8 s")),
        )
        .child(stream)
}

fn diff_panel(th: &Theme, s: &G) -> El {
    let view = kit::diff_view(th, "diff", |s: &G| &s.diff, |s: &mut G| &mut s.diff);
    let edge = s.presence.then(|| {
        let spec = Spec::field(th, 17.0).intensity(0.6).fade(0.2);
        el().w_full()
            .h(PANEL_EDGE)
            .border_sides(glass::BOTTOM, th.line)
            .child(dither::slot(th, id::PRESENCE + 1, spec).w_full().h_full())
    });
    col()
        .w_full()
        .h_full()
        .child(parts::pane_head(
            th,
            tabs(
                th,
                "panel-tabs",
                &["Diff", "Terminal", "Files", "Plan"],
                0,
                None,
                None,
            ),
            line(th, "2 files  +11 -3", text::FIGURE).color(th.ink3),
        ))
        .children(edge)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .px(space::X2)
                .pt(space::X2)
                .child(view.build(s, &kit::kit(th))),
        )
}

/// A candidate dithered top edge for the right panel (`screen/thread-presence`): judged a dotted
/// filler strip that measures nothing, so not used.
pub const PANEL_EDGE: f32 = 20.0;

pub fn thread(th: &Theme, s: &G, win: (f32, f32), palette: Option<El>) -> El {
    let w = win.0;
    let chips = if roomy(th, w, true) {
        vec![
            chip(th, "ftll", false, Look::Rest),
            chip(th, "forge", false, Look::Rest),
            chip(th, "feat/outbox-delivery", true, Look::Rest),
        ]
    } else {
        vec![]
    };
    let top = top_bar(
        th,
        "Outbox answers reach the captain",
        chips
            .into_iter()
            .chain([
                el().grow(1.0),
                state_at(th, Status::Waiting, "Waiting on you", s.decode.step()),
            ])
            .collect(),
    );
    let mut dock = col().w_full().gap(space::X3);
    if s.approval {
        dock = dock.child(fixtures::approval(
            th,
            "Run a command outside the worktree?",
            "forge, 2 min ago",
            "cargo sqlx migrate run --database-url sqlite://$HOME/.ftll/commander.db",
            true,
            false,
        ));
    }
    dock = dock.child(fixtures::composer(
        th,
        "Answer above, or queue a follow-up",
        "",
        Draft::Running,
    ));
    let center = Stage::new(top, col().w_full().items_center().child(transcript(th, s)))
        .dock(dock)
        .pinned(true);
    frame(
        th,
        s,
        w,
        Here::Thread,
        center,
        Some((diff_panel(th, s), size::PANEL)),
        palette.into_iter().collect(),
    )
}

// Captain

pub fn captain(th: &Theme, s: &G, win: (f32, f32)) -> El {
    use Status::*;
    let w = win.0;
    let plan = glass::card(
        th,
        col()
            .w_full()
            .clip_rounded(radius::CARD)
            .child(plan_step(
                th,
                Done,
                "Protocol: decisions and answers",
                "merged, 1 thread",
                false,
            ))
            .child(plan_step(
                th,
                Done,
                "Construct: Outbox store",
                "merged, 1 thread",
                false,
            ))
            .child(plan_step(
                th,
                Done,
                "Outbox view on the Fleet screen",
                "merged, 2 threads",
                false,
            ))
            .child(plan_step(
                th,
                Waiting,
                "Answers resume the captain that asked",
                "1 thread",
                false,
            ))
            .child(spawned_row(
                th,
                Waiting,
                "Outbox answers reach the captain",
                "forge",
                "Wants to run cargo sqlx migrate run",
            ))
            .child(plan_step(
                th,
                Running,
                "Right panel: diff, terminal, files",
                "3 threads",
                false,
            ))
            .child(spawned_row(
                th,
                Running,
                "Right panel: diff tab",
                "forge",
                "Editing crates/ftll-ui/src/panel/diff.rs",
            ))
            .child(spawned_row(
                th,
                Running,
                "Terminal over the protocol",
                "relay-1",
                "Running cargo test -p ftll-protocol",
            ))
            .child(spawned_row(
                th,
                Failed,
                "Checkpoint rollback",
                "stapler",
                "Stopped: hidden ref already exists",
            ))
            .child(plan_step(
                th,
                Idle,
                "Composer pickers: model, mode, machine",
                "not started",
                false,
            ))
            .child(plan_step(th, Idle, "Command palette", "not started", true)),
    );
    let report = col()
        .w_full()
        .gap(space::X2)
        .child(heading(th, "Report", "4 min ago"))
        .child(
            para(
                th,
                "Three of eight steps are merged. The delivery fix is ready but needs a migration on the construct database, which is yours to allow. Rollback failed on stapler and I have not retried it.",
                text::READ,
            )
            .color(th.ink)
            .max_w(size::PROSE),
        );
    let memory = col()
        .w_full()
        .child(parts::pane_head(
            th,
            tabs(th, "captain-tabs", &["Memory", "Transcript", "Artifacts"], 0, None, None),
            el(),
        ))
        .child(
            col().w_full().px(space::X5).pt(space::X5).gap(space::X5).children(
                [
                    ("Merges", "Verified pull requests merge to main without asking. Anything touching the protocol version asks first."),
                    ("Machines", "Linux checks run on forge. relay-1 has no GPU, so no snapshot tests there."),
                    ("Taste", "Dither is texture, never behind text. Amber only for what waits on you."),
                    ("Learned Tuesday", "cargo sqlx needs DATABASE_URL in the worktree, not the repo root."),
                ]
                .map(|(k, v)| {
                    col()
                        .w_full()
                        .gap(space::X1)
                        .child(label(th, k, th.ink3))
                        .child(para(th, v, text::UI).color(th.ink2))
                }),
            ),
        );
    let head = col()
        .w_full()
        .gap(space::X3)
        .child(text::display(th, "Reach feature parity with T3 Code").color(th.ink))
        .child(
            row()
                .gap(space::X3)
                .center_y()
                .child(plan_bar(
                    th,
                    &[Done, Done, Done, Waiting, Running, Idle, Idle, Idle],
                ))
                .child(line(th, "3 of 8 merged, 1 waits on you", text::UI).color(th.ink2)),
        );
    let body = col()
        .w_full()
        .max_w(size::MEASURE + 120.0)
        .gap(space::X6)
        .child(head)
        .child(plan)
        .child(report);
    let top = top_bar(
        th,
        "Parity",
        if roomy(th, w, true) {
            vec![
                chip(th, "captain", false, Look::Rest),
                chip(th, "ftll", false, Look::Rest),
                el().grow(1.0),
                line(th, "3 threads on 3 machines", text::UI).color(th.ink3),
                el().w(space::X2),
                state_at(th, Waiting, "Waiting on you", s.decode.step()),
            ]
        } else {
            vec![
                el().grow(1.0),
                state_at(th, Waiting, "Waiting on you", s.decode.step()),
            ]
        },
    );
    let center = Stage::new(top, col().w_full().items_center().child(body)).dock(fixtures::composer(
        th,
        "Give Parity an order",
        "",
        Draft::Empty,
    ));
    frame(th, s, w, Here::Captain, center, Some((memory, 360.0)), vec![])
}

// Project hub

pub fn project(th: &Theme, s: &G, win: (f32, f32)) -> El {
    use Status::*;
    let w = win.0;
    let card = |st: Status, t: &str, who: &str, tag: &str| board_card(th, st, t, who, tag, BoardLook::Rest);
    let main_w = parts::room(w).main_width_alone(w);
    let content = main_w - 2.0 * space::X8;
    let tab_names = [
        "Overview",
        "Board",
        "Threads",
        "Captains",
        "Artifacts",
        "Memory",
        "Automations",
    ];
    let head = col()
        .w_full()
        .gap(space::X4)
        .child(
            row()
                .w_full()
                .flex_wrap()
                .center_y()
                .gap(space::X3)
                .child(line(th, "ftll", text::DISPLAY).color(th.ink))
                .child(chip(th, "~/src/ftll", true, Look::Rest))
                .child(chip(th, "main", true, Look::Rest)),
        )
        .child(
            col()
                .w_full()
                .child(parts::tabs_within(
                    th,
                    "project-tabs",
                    &tab_names,
                    1,
                    content,
                    |_, t| t,
                    |more, _| more,
                ))
                .child(parts::hairline(th)),
        );
    let board = row()
        .w_full()
        .gap(space::X3)
        .child(lane(
            th,
            "Backlog",
            4,
            vec![
                card(
                    Idle,
                    "Composer pickers: model, mode, machine",
                    "unassigned",
                    "#48",
                ),
                card(Idle, "Command palette", "unassigned", "#49"),
                card(Idle, "Settings", "unassigned", "#50"),
                card(Idle, "Notifications when a decision arrives", "unassigned", "#51"),
            ],
            false,
        ))
        .child(lane(
            th,
            "In flight",
            4,
            vec![
                card(
                    Waiting,
                    "Answers resume the captain that asked",
                    "Parity on forge",
                    "#44",
                ),
                card(Running, "Right panel: diff tab", "Parity on forge", "#45"),
                card(Running, "Terminal over the protocol", "Parity on relay-1", "#46"),
                card(Failed, "Checkpoint rollback", "Parity on stapler", "#47"),
            ],
            false,
        ))
        .child(lane(
            th,
            "In review",
            1,
            vec![card(
                Waiting,
                "Outbox view on the Fleet screen",
                "Parity, 2 of 3 checks",
                "PR 41",
            )],
            false,
        ))
        .child(lane(
            th,
            "Merged",
            3,
            vec![
                card(
                    Done,
                    "Protocol: decisions and answers",
                    "Parity, yesterday",
                    "PR 38",
                ),
                card(Done, "Construct: Outbox store", "Parity, yesterday", "PR 39"),
                card(Done, "Event log in SQLite", "You, Monday", "PR 35"),
            ],
            false,
        ));
    let top = top_bar(
        th,
        "ftll",
        if roomy(th, w, false) {
            vec![
                el().grow(1.0),
                line(th, "9 threads, 5 running", text::UI).color(th.ink3),
                el().w(space::X2),
                state_at(th, Waiting, "2 waiting on you", s.decode.step()),
                el().w(space::X2),
                Button::new("New thread").tone(Tone::Primary).build(th),
            ]
        } else {
            vec![
                el().grow(1.0),
                state_at(th, Waiting, "2 waiting", s.decode.step()),
            ]
        },
    );
    frame(
        th,
        s,
        w,
        Here::Project,
        Stage::new(top, col().w_full().gap(space::X6).child(head).child(board)),
        None,
        vec![],
    )
}

// Settings

fn setting(th: &Theme, name: &str, desc: &str, control: El, last: bool) -> El {
    let r = row()
        .w_full()
        .min_h(56.0)
        .px(space::X5)
        .py(space::X3)
        .center_y()
        .flex_wrap()
        .gap(space::X3)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(180.0 * th.text_scale)
                .gap(2.0)
                .child(line(th, name, text::UI_STRONG).color(th.ink))
                .child(para(th, desc, text::UI).color(th.ink3)),
        )
        .child(control);
    if last {
        r
    } else {
        r.border_sides(glass::BOTTOM, th.line)
    }
}

/// The texture preview: a band showing its own dither, and its name.
fn preview(th: &Theme, i: u32, t: Texture, name: &str, chosen: bool) -> El {
    let pth = th.texture(t);
    let band = dither::slot(&pth, id::PREVIEW + i, Spec::field(&pth, 3.0))
        .w_full()
        .h(56.0);
    let c = glass::card(
        th,
        col()
            .key(format!("texture-{name}"))
            .role("radio")
            .label(name.to_string())
            .hit()
            .grow(1.0)
            .shrink()
            .w(0.0)
            .clip_rounded(radius::CARD)
            .child(band)
            .child(
                row()
                    .w_full()
                    .px(space::X3)
                    .h(36.0)
                    .center_y()
                    .border_sides(glass::TOP, th.line)
                    .child(line(th, name, text::UI_STRONG).color(th.ink))
                    .child(el().grow(1.0))
                    .children(chosen.then(|| parts::glyph(parts::Glyph::Check, th.ink))),
            ),
    );
    if chosen {
        c.border(1.0, th.ink.alpha(crate::theme::tint::CHOSEN_EDGE))
    } else {
        c
    }
}

pub fn settings(th: &Theme, s: &G, win: (f32, f32)) -> El {
    let sections = [
        "General",
        "Appearance",
        "Machines",
        "Providers and accounts",
        "Models",
        "MCP servers",
        "Skills",
        "Keybindings",
        "Notifications",
        "Storage",
        "Set up again",
    ];
    let list = col()
        .w(220.0)
        .gap(2.0)
        .children(sections.iter().map(|n| nav_row(th, n, *n == "Appearance", None)));
    let texture = col()
        .w_full()
        .gap(space::X3)
        .child(heading(th, "Texture", ""))
        .child(
            row()
                .w_full()
                .gap(space::X3)
                .child(preview(th, 0, Texture::Full, "Full", true))
                .child(preview(th, 1, Texture::Quiet, "Quiet", false))
                .child(preview(th, 2, Texture::Off, "Off", false)),
        )
        .child(
            para(
                th,
                "Dither appears in onboarding, empty states, machine load and progress. It never sits behind text you read. Off draws flat fills in its place and costs nothing; meters and progress stay, because they measure something.",
                text::UI,
            )
            .color(th.ink3),
        );
    let appearance = col()
        .w_full()
        .gap(space::X3)
        .child(heading(th, "Theme and motion", ""))
        .child(glass::card(
            th,
            col()
                .w_full()
                .child(setting(
                    th,
                    "Theme",
                    "Paper or dark ground. System follows macOS.",
                    segmented(
                        th,
                        "theme",
                        &["System", "Dark", "Light"],
                        if th.dark { 1 } else { 2 },
                    ),
                    false,
                ))
                .child(setting(
                    th,
                    "Motion",
                    "Springs and the dither reveals. Reduced follows the system setting.",
                    segmented(th, "motion", &["Full", "Reduced"], 0),
                    false,
                ))
                .child(setting(
                    th,
                    "Window translucency",
                    "The desktop shows through the sidebar. Off until it is measured on a 120 Hz display.",
                    switch(th, "translucency", false),
                    true,
                )),
        ));
    let reset = col()
        .w_full()
        .gap(space::X3)
        .child(heading(th, "Reset", ""))
        .child(glass::card(
            th,
            col().w_full().child(setting(
                th,
                "Reset appearance",
                "Theme, motion and texture go back to their defaults.",
                Button::new("Reset").build(th),
                true,
            )),
        ));
    let content = col()
        .grow(1.0)
        .shrink()
        .w(0.0)
        .max_w(760.0)
        .gap(space::X8)
        .child(
            col()
                .w_full()
                .gap(space::X2)
                .child(text::display(th, "Appearance").color(th.ink))
                .child(
                    para(
                        th,
                        "How FTLL looks on stapler. Other machines keep their own.",
                        text::READ,
                    )
                    .color(th.ink2),
                ),
        )
        .child(appearance)
        .child(texture)
        .child(reset);
    let body = row().w_full().gap(space::X10).child(list).child(content);
    frame(
        th,
        s,
        win.0,
        Here::Settings,
        Stage::new(top_bar(th, "Settings", vec![]), body),
        None,
        vec![],
    )
}

// Command palette

pub fn palette(th: &Theme, s: &G, win: (f32, f32)) -> El {
    thread(
        th,
        s,
        win,
        Some(parts::palette_layer(
            th,
            s.palette.then(|| {
                let th = glass::admitted(th, s.palette_glass);
                let field = parts::palette_field(&th, &s.query).on_edit(|s: &mut G| &mut s.query);
                palette_over(&th, field, win)
                    .on_mount(|s: &mut G, _: &mut Tx| BlurSlot::admit(s, "palette", G::palette_seat))
            }),
            win,
            |s: &mut G, _: &mut Tx| s.palette = false,
        )),
    )
}

pub fn palette_over(th: &Theme, input: El, window: (f32, f32)) -> El {
    use Status::*;
    parts::palette(
        th,
        input,
        vec![
            list_group(th, "Waiting on you"),
            palette_item(
                th,
                true,
                Some(Waiting),
                "Outbox answers reach the captain",
                "thread on forge",
                Some(Keys::Return),
            ),
            palette_item(
                th,
                false,
                Some(Waiting),
                "Outbox view on the Fleet screen",
                "PR 41 in ftll",
                None,
            ),
            list_group(th, "Threads"),
            palette_item(
                th,
                false,
                Some(Running),
                "Terminal over the protocol",
                "thread on relay-1",
                None,
            ),
            palette_item(
                th,
                false,
                Some(Done),
                "Construct: Outbox store",
                "thread on stapler",
                None,
            ),
            list_group(th, "Commands"),
            palette_item(
                th,
                false,
                None,
                "Open Needs you",
                "3 waiting",
                Some(Keys::Text("⌘2")),
            ),
            palette_item(th, false, None, "Route this thread to another machine", "", None),
            palette_item(th, false, None, "Check out a pull request", "", None),
        ],
        7,
        window,
    )
}
