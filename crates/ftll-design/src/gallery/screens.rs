use crate::kit;
use crate::parts::{
    self, BoardLook, Button, Glyph, Keys, Look, PaneRow, Panel, Stage, Tone, ToolState, board_card, chip,
    count_pill, decision_card, group, heading, lane, list_group, list_row, mark, nav_row, palette_item,
    plan_bar, plan_step, search_field, side_pane, spawned_row, state_pill, tabs, tool_line, top_bar,
    user_message,
};
use crate::theme::glass::BlurSlot;
use crate::theme::text::{self, clipped, line, para};
use crate::theme::{Status, Theme, glass, motion, size, space};
use rune::{El, Tx, col, el, row};

use super::fixtures::{self, Draft};
use super::{G, data};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Here {
    Fleet,
    Thread,
    Captain,
    Project,
}

pub fn sidebar(th: &Theme, here: Here) -> El {
    use Status::*;
    let title = row()
        .gap(space::X2)
        .child(line(th, "studio", text::UI_STRONG).color(th.ink))
        .child(line(th, "commander", text::UI).color(th.ink3));
    let project = |name: &str, n: &str, on: bool| PaneRow::new(name).meta(n).selected(on).build(th);
    let thread = |name: &str, s: Status, meta: &str, on: bool| {
        PaneRow::new(name)
            .thread()
            .status(s)
            .meta(meta)
            .selected(on)
            .build(th)
    };
    let machine = |name: &str, s: Status, meta: &str| PaneRow::new(name).status(s).meta(meta).build(th);
    let body = col()
        .w_full()
        .child(search_field(th))
        .child(el().h(space::X3))
        .child(nav_row(th, "Fleet", here == Here::Fleet, None))
        .child(nav_row(th, "Needs you", false, Some(count_pill(th, 3))))
        .child(el().h(space::X4))
        .child(group(th, "Projects"))
        .child(project("ftll", "9", here == Here::Project))
        .child(thread("Parity", Running, "captain", here == Here::Captain))
        .child(thread(
            "Outbox answers reach the captain",
            Waiting,
            "2m",
            here == Here::Thread,
        ))
        .child(thread("Right panel: diff tab", Running, "now", false))
        .child(thread("Terminal over the protocol", Running, "now", false))
        .child(thread("Checkpoint rollback", Failed, "14m", false))
        .child(thread("Event log in SQLite", Done, "1h", false))
        .child(thread("Split the protocol into modules", Done, "3h", false))
        .child(el().h(space::X1))
        .child(project("rune-kit", "3", false))
        .child(thread("Glass popover rims", Waiting, "6m", false))
        .child(thread("Markdown table tone", Done, "1d", false))
        .child(el().h(space::X1))
        .child(project("website", "1", false));
    let foot = col()
        .w_full()
        .child(group(th, "Machines"))
        .child(machine("studio", Online, "4 threads"))
        .child(machine("forge", Online, "7 threads"))
        .child(machine("relay-1", Online, "3 threads"))
        .child(machine("attic", Offline, "offline"))
        .child(el().h(space::X2))
        .child(nav_row(
            th,
            "Settings",
            false,
            Some(line(th, "⌘,", text::UI).color(th.ink3)),
        ))
        .child(el().h(space::X2));
    parts::sidebar(title, body, foot)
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
    parts::window(
        th,
        s.look,
        room.sidebar.then(|| sidebar(th, here)),
        main,
        overlays,
    )
}

fn decisions(th: &Theme) -> El {
    col()
        .w_full()
        .gap(space::X2 + 2.0)
        .child(decision_card(
            th,
            true,
            "Parity",
            "captain in ftll, 2 min ago",
            "PR 41 is green on macOS. The Linux check is still queued behind forge. Merge now or wait?",
            None,
            vec![
                Button::new("Merge now")
                    .tone(Tone::Signal)
                    .keys(Keys::Return)
                    .build(th),
                Button::new("Wait for Linux").build(th),
            ],
        ))
        .child(decision_card(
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
        ))
        .child(decision_card(
            th,
            false,
            "Glass popover rims",
            "thread on relay-1, 6 min ago",
            "Wants to edit 3 files in ~/.cargo/git/checkouts/rune.",
            None,
            vec![
                Button::new("Allow once").build(th),
                Button::new("Deny").tone(Tone::Quiet).build(th),
            ],
        ))
}

fn fleet_bar(th: &Theme, roomy: bool) -> El {
    let note = roomy.then(|| line(th, "studio is the commander", text::UI).color(th.ink3));
    top_bar(
        th,
        "Fleet",
        note.into_iter()
            .chain([
                el().grow(1.0),
                Button::new("New thread").build(th),
                Button::new("New captain").build(th),
            ])
            .collect(),
    )
}

fn fleet_head(th: &Theme) -> El {
    col()
        .w_full()
        .gap(space::X1 + 2.0)
        .child(text::display(th, "3 decisions are waiting on you").color(th.ink))
        .child(
            para(
                th,
                "14 threads are running on 3 machines. attic has been offline since Tuesday.",
                text::READ,
            )
            .color(th.ink2),
        )
}

fn projects(th: &Theme) -> El {
    col()
        .w_full()
        .child(heading(th, "Projects", ""))
        .child(glass::card(
            th,
            col().w_full().padding(space::X1 + 2.0).children(
                [
                    ("ftll", "~/src/ftll", "9 threads, 5 running", "now"),
                    ("rune-kit", "~/src/rune-kit", "3 threads, 1 running", "6 min ago"),
                    ("website", "~/src/ftll.dev", "1 thread", "2 days ago"),
                ]
                .map(|(name, path, threads, when)| {
                    list_row(
                        th,
                        name,
                        vec![
                            line(th, name, text::UI_STRONG).color(th.ink).w(84.0),
                            line(th, path, text::CODE).color(th.ink3).w(180.0),
                            line(th, threads, text::UI).color(th.ink2),
                            el().grow(1.0),
                            line(th, when, text::UI).color(th.ink3),
                        ],
                    )
                }),
            ),
        ))
}

/// A bar shows its chips only in a main column at least this wide.
const ROOMY_BAR: f32 = 720.0;

struct Captain {
    status: Status,
    name: &'static str,
    mission: &'static str,
    steps: &'static [Status],
    count: &'static str,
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
            count: "5 of 12 steps",
            project: "ftll",
        },
        Captain {
            status: Running,
            name: "Kit",
            mission: "Glass theme for rune-kit",
            steps: &[Done, Done, Running, Waiting, Idle],
            count: "2 of 5 steps",
            project: "rune-kit",
        },
        Captain {
            status: Running,
            name: "Nightly",
            mission: "Dependency bumps and the changelog at 02:00",
            steps: &[Done, Running, Idle],
            count: "1 of 3 steps",
            project: "ftll",
        },
        Captain {
            status: Failed,
            name: "Release",
            mission: "Cut 0.1.0 for macOS and Linux",
            steps: &[Done, Done, Failed, Idle, Idle, Idle],
            count: "Stopped at notarisation",
            project: "ftll",
        },
    ]
};

/// Fleet: decisions on top, then one dense table of machines and captains, then projects.
pub fn fleet(th: &Theme, s: &G, win: (f32, f32)) -> El {
    let w = win.0;
    use Status::*;
    let main_w = parts::room(w).main_width(w);
    let content = main_w - 2.0 * space::X8;
    let k = th.text_scale;
    let (wide, medium) = (content >= 760.0 * k, content >= 560.0 * k);
    let cols = move |a: El, b: El, c: El, d: El, e: El| {
        let r = row()
            .w_full()
            .min_h(size::ROW + 4.0)
            .px(space::X3)
            .center_y()
            .gap(space::X4)
            .child(a.w(168.0 * k));
        match (wide, medium) {
            (true, _) => r
                .child(b.grow(1.0).shrink().w(0.0))
                .child(c.w(124.0 * k))
                .child(d.w(150.0 * k))
                .child(e.w(96.0 * k)),
            (false, true) => r
                .child(el().grow(1.0))
                .child(c.w(124.0 * k))
                .child(d.w(150.0 * k)),
            _ => r.child(el().grow(1.0)).child(c.w(124.0 * k)),
        }
    };
    let head = |a: &str, b: &str, c: &str, d: &str, e: &str| {
        let h = |t: &str| line(th, t, text::UI).color(th.ink3);
        cols(h(a), h(b), h(c), h(d), h(e))
    };
    let name = |s: Status, n: &str, dim: bool| {
        row()
            .gap(space::X2 + 2.0)
            .center_y()
            .child(mark(th, s))
            .child(line(th, n, text::UI_STRONG).color(if dim { th.ink2 } else { th.ink }))
    };
    let meter = |frac: f32, value: &str| {
        row()
            .gap(space::X2)
            .center_y()
            .child(
                glass::well(th, row(), crate::theme::radius::round(4.0))
                    .w(64.0)
                    .h(4.0)
                    .child(
                        el().grow(frac)
                            .h_full()
                            .radius(crate::theme::radius::round(4.0))
                            .fill(if frac > 0.85 { th.signal } else { th.ink2 }),
                    )
                    .child(el().grow(1.0 - frac)),
            )
            .child(line(th, value, text::UI).color(th.ink2))
    };
    let marks = |ms: &[Status]| {
        row()
            .gap(space::X1 + 1.0)
            .center_y()
            .children(ms.iter().map(|s| mark(th, *s)))
    };
    let machine =
        |s: Status, n: &str, kind: &str, threads: &[Status], cpu: Option<(f32, &str)>, mem: &str| {
            motion::hover(
                cols(
                    name(s, n, s == Offline),
                    clipped(th, kind, text::UI).color(th.ink2),
                    if threads.is_empty() {
                        line(th, "none", text::UI).color(th.ink3)
                    } else {
                        marks(threads)
                    },
                    match cpu {
                        Some((f, v)) => meter(f, v),
                        None => line(th, "last seen Tuesday", text::UI).color(th.ink3),
                    },
                    line(th, mem, text::UI).color(th.ink3),
                )
                .key(format!("machine-{n}"))
                .role("button")
                .label(n.to_string())
                .hit()
                .radius(crate::theme::radius::CONTROL)
                .continuous_corners(),
                th.hover,
            )
        };
    let captain = |c: &Captain| {
        motion::hover(
            cols(
                name(c.status, c.name, false),
                clipped(th, c.mission, text::UI).color(th.ink2),
                line(th, c.project, text::UI).color(th.ink3),
                plan_bar(th, &c.steps[..c.steps.len().min(7)]),
                clipped(th, c.count, text::UI).color(th.ink3),
            )
            .key(format!("captain-{}", c.name))
            .role("button")
            .label(c.name)
            .hit()
            .radius(crate::theme::radius::CONTROL)
            .continuous_corners(),
            th.hover,
        )
    };
    let table = glass::card(
        th,
        col()
            .w_full()
            .padding(space::X1 + 2.0)
            .child(head("Machines", "Kind", "Threads", "CPU", "Memory"))
            .child(machine(
                Online,
                "studio",
                "macOS, commander",
                &[Running, Running, Waiting, Done],
                Some((0.38, "38%")),
                "21 GB",
            ))
            .child(machine(
                Online,
                "forge",
                "Linux, 32 cores",
                &[Running, Running, Running, Waiting, Running, Failed, Running],
                Some((0.91, "91%")),
                "44 GB",
            ))
            .child(machine(
                Online,
                "relay-1",
                "Linux, VPS",
                &[Running, Waiting, Done],
                Some((0.12, "12%")),
                "3 GB",
            ))
            .child(machine(
                Offline,
                "attic",
                "Linux, 2 messages queued",
                &[],
                None,
                "",
            ))
            .child(el().h(space::X3))
            .child(head("Captains", "Mission", "Project", "Plan", "Progress"))
            .children(CAPTAINS.iter().map(captain)),
    );
    let body = col()
        .w_full()
        .max_w(1120.0)
        .gap(space::X8)
        .child(
            col()
                .w_full()
                .gap(space::X5)
                .child(fleet_head(th))
                .child(decisions(th)),
        )
        .child(
            col()
                .w_full()
                .child(heading(
                    th,
                    "Machines and captains",
                    "3 of 4 machines online, 4 captains",
                ))
                .child(table),
        )
        .child(projects(th));
    frame(
        th,
        s,
        w,
        Here::Fleet,
        Stage::new(
            fleet_bar(th, main_w >= ROOMY_BAR * k),
            col().w_full().items_center().child(body),
        ),
        None,
        vec![],
    )
}

fn transcript(th: &Theme, s: &G) -> El {
    let shown = s.reply.words();
    col()
        .w_full()
        .max_w(size::MEASURE)
        .gap(space::X4)
        .child(user_message(th, "The Fleet screen shows three decisions but the dock badge says two. Which one is right?", Default::default()))
        .child(para(th,
            "Three is right. The badge counts Outbox items only and misses approvals raised directly by a thread. I folded approvals into the same queue the Fleet screen reads, so both now come from one count.",
            text::READ,
        ).color(th.ink).max_w(size::PROSE))
        .child(col().w_full().child(tool_line(th, ToolState::Done, "Edited", "crates/ftll-commander/src/queue.rs", "+22 −14")).child(tool_line(th, ToolState::Done, "Ran", "cargo test -p ftll-commander queue", "12 passed")))
        .child(user_message(th, "When I answer a decision in the Outbox the captain never hears about it. Find where the answer is dropped and wire it through.", Default::default()))
        .child(
            col()
                .w_full()
                .child(tool_line(th, ToolState::Done, "Read", "crates/ftll-commander/src/outbox.rs", "212 lines"))
                .child(tool_line(th, ToolState::Done, "Searched", "rg -n \"Answered\" crates/", "7 matches"))
                .child(tool_line(th, ToolState::Done, "Edited", "crates/ftll-commander/src/outbox.rs", "+34 −9"))
                .child(tool_line(th, ToolState::Done, "Edited", "crates/ftll-commander/src/captain.rs", "+19 −6")),
        )
        .child(para(th,
            "The answer is recorded and then goes nowhere. Outbox::answer removes the pending decision and returns nothing, so the captain that asked is never resumed. I changed answer to return the effect that delivers it, and taught the captain to resume on Answered.",
            text::READ,
        ).color(th.ink).max_w(size::PROSE))
        .child(col().w_full().child(tool_line(th, ToolState::Waiting, "Waiting to run", "cargo sqlx migrate run", "needs you")).child(tool_line(th, ToolState::Running, "Running", "cargo check -p ftll-commander", "8 s")))
        .child(rune::text(data::streamed(shown)).key("streaming").font(th.text(text::READ)).color(th.ink).wrap().max_w(size::PROSE).reveal(crate::theme::motion::reveal(th) as f32))
}

fn diff_panel(th: &Theme, s: &G) -> El {
    let view = kit::diff_view(th, "diff", |s: &G| &s.diff, |s: &mut G| &mut s.diff);
    col()
        .child(parts::pane_head(
            tabs(
                th,
                "panel-tabs",
                &["Diff", "Terminal", "Files", "Plan"],
                0,
                None,
                None,
            ),
            line(th, "2 files, +12 −3", text::UI).color(th.ink3),
        ))
        .child(
            col()
                .w_full()
                .grow(1.0)
                .shrink()
                .px(space::X2)
                .child(view.build(s, &kit::kit(th))),
        )
}

pub fn thread(th: &Theme, s: &G, win: (f32, f32), palette: Option<El>) -> El {
    let w = win.0;
    let main_w = parts::room(w).main_width(w);
    let roomy = main_w >= ROOMY_BAR * th.text_scale;
    let chips = if roomy {
        vec![
            chip(th, Some(Glyph::Folder), "ftll", false, Look::Rest),
            chip(th, None, "forge", false, Look::Rest),
            chip(th, Some(Glyph::Branch), "feat/outbox-delivery", true, Look::Rest),
        ]
    } else {
        vec![]
    };
    let top = top_bar(
        th,
        "Outbox answers reach the captain",
        chips
            .into_iter()
            .chain([el().grow(1.0), state_pill(th, Status::Waiting, "Waiting on you")])
            .collect(),
    );
    let dock_w = main_w - 2.0 * space::X8;
    let approval_h = if dock_w < fixtures::APPROVAL_ONE_ROW * th.text_scale {
        fixtures::APPROVAL_WRAPPED_H
    } else {
        fixtures::APPROVAL_H
    };
    let glass = parts::dock_glass(th, win, main_w, &[fixtures::COMPOSER_H, approval_h]);
    let mut dock = col().w_full().gap(space::X2 + 2.0);
    if s.approval {
        dock = dock.child(fixtures::approval(
            &glass[1],
            "Run a command outside the worktree?",
            "forge, 2 min ago",
            "cargo sqlx migrate run --database-url sqlite://$HOME/.ftll/commander.db",
            true,
            false,
        ));
    }
    dock = dock.child(fixtures::composer(
        &glass[0],
        "Answer above, or queue a follow-up",
        "",
        Draft::Running,
    ));
    let room = if s.approval { 326.0 } else { 150.0 } * th.text_scale;
    let center = Stage::new(top, col().w_full().items_center().child(transcript(th, s)))
        .dock(dock, room)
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

pub fn captain(th: &Theme, s: &G, win: (f32, f32)) -> El {
    let w = win.0;
    let main_w = parts::room(w).main_width(w);
    use Status::*;
    let plan = glass::card(
        th,
        col()
            .w_full()
            .padding(space::X1 + 2.0)
            .child(plan_step(
                th,
                Done,
                "Protocol: decisions and answers",
                "Merged, 1 thread",
            ))
            .child(plan_step(th, Done, "Commander: Outbox store", "Merged, 1 thread"))
            .child(plan_step(
                th,
                Done,
                "Outbox view on the Fleet screen",
                "Merged, 2 threads",
            ))
            .child(plan_step(
                th,
                Waiting,
                "Answers resume the captain that asked",
                "1 thread",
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
                "studio",
                "Stopped: hidden ref already exists",
            ))
            .child(plan_step(
                th,
                Idle,
                "Composer pickers: model, mode, machine",
                "Not started",
            ))
            .child(plan_step(th, Idle, "Command palette", "Not started"))
            .child(plan_step(th, Idle, "Settings", "Not started")),
    );
    let report = col()
        .w_full()
        .gap(space::X2)
        .child(row().gap(space::X2).center_y().child(line(th, "Parity", text::UI_STRONG).color(th.ink)).child(line(th, "reported 4 min ago", text::UI).color(th.ink3)))
        .child(para(th,
            "Three of eight steps are merged. The delivery fix is ready but needs a migration on the commander database, which is yours to allow. Rollback failed on studio and I have not retried it.",
            text::READ,
        ).color(th.ink).max_w(size::PROSE));
    let memory = col()
        .child(parts::pane_head(tabs(th, "captain-tabs", &["Memory", "Transcript", "Artifacts"], 0, None, None), el()))
        .child(
            col().w_full().px(space::X4).pt(space::X2).gap(space::X5).children(
                [
                    ("Merges", "Verified pull requests merge to main without asking. Anything touching the protocol version asks first."),
                    ("Machines", "Linux checks run on forge. relay-1 has no GPU, so no snapshot tests there."),
                    ("Taste", "Glass only where something floats over content. Blur never sits over streaming text. Amber only for what waits on the commander."),
                    ("Learned Tuesday", "cargo sqlx needs DATABASE_URL in the worktree, not the repo root."),
                ]
                .map(|(k, v)| col().w_full().gap(space::X1).child(line(th, k, text::UI_STRONG).color(th.ink)).child(para(th, v, text::UI).color(th.ink2))),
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
                .child(line(th, "3 of 8 steps merged, 1 waiting on you", text::UI).color(th.ink2)),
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
        if main_w >= ROOMY_BAR * th.text_scale {
            vec![
                chip(th, None, "Captain", false, Look::Rest),
                chip(th, Some(Glyph::Folder), "ftll", false, Look::Rest),
                el().grow(1.0),
                line(th, "3 threads on 3 machines", text::UI).color(th.ink3),
                el().w(space::X1),
                state_pill(th, Waiting, "Waiting on you"),
            ]
        } else {
            vec![el().grow(1.0), state_pill(th, Waiting, "Waiting on you")]
        },
    );
    let glass = parts::dock_glass(th, win, main_w, &[fixtures::COMPOSER_H]);
    let center = Stage::new(top, col().w_full().items_center().child(body)).dock(
        fixtures::composer(&glass[0], "Give Parity an order", "", Draft::Empty),
        150.0 * th.text_scale,
    );
    frame(th, s, w, Here::Captain, center, Some((memory, 380.0)), vec![])
}

pub fn project(th: &Theme, s: &G, win: (f32, f32)) -> El {
    let w = win.0;
    use Status::*;
    let card = |s: Status, t: &str, who: &str, tag: &str| board_card(th, s, t, who, tag, BoardLook::Rest);
    let main_w = parts::room(w).main_width(w);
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
    let head = row()
        .w_full()
        .flex_wrap()
        .center_y()
        .gap(space::X4)
        .child(line(th, "ftll", text::DISPLAY).color(th.ink))
        .child(el().grow(1.0))
        .child(parts::tabs_within(
            th,
            "project-tabs",
            &tab_names,
            1,
            content,
            |more, _| more,
        ));
    let board = row()
        .w_full()
        .gap(space::X2 + 2.0)
        .child(lane(
            th,
            "Backlog",
            4,
            vec![
                card(
                    Idle,
                    "Composer pickers: model, mode, machine",
                    "Unassigned",
                    "#48",
                ),
                card(Idle, "Command palette", "Unassigned", "#49"),
                card(Idle, "Settings", "Unassigned", "#50"),
                card(Idle, "Notifications when a decision arrives", "Unassigned", "#51"),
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
                card(Failed, "Checkpoint rollback", "Parity on studio", "#47"),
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
                card(Done, "Commander: Outbox store", "Parity, yesterday", "PR 39"),
                card(Done, "Event log in SQLite", "You, Monday", "PR 35"),
            ],
            false,
        ));
    let top = top_bar(
        th,
        "ftll",
        if main_w >= ROOMY_BAR * th.text_scale {
            vec![
                chip(th, Some(Glyph::Folder), "~/src/ftll", true, Look::Rest),
                chip(th, Some(Glyph::Branch), "main", true, Look::Rest),
                el().grow(1.0),
                line(th, "9 threads, 5 running", text::UI).color(th.ink3),
                el().w(space::X1),
                state_pill(th, Waiting, "2 waiting on you"),
            ]
        } else {
            vec![el().grow(1.0), state_pill(th, Waiting, "2 waiting on you")]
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
                "Thread on forge",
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
            el().h(space::X1),
            list_group(th, "Threads"),
            palette_item(
                th,
                false,
                Some(Running),
                "Terminal over the protocol",
                "Thread on relay-1",
                None,
            ),
            palette_item(
                th,
                false,
                Some(Done),
                "Commander: Outbox store",
                "Thread on studio",
                None,
            ),
            el().h(space::X1),
            list_group(th, "Commands"),
            palette_item(
                th,
                false,
                None,
                "Open Needs you",
                "3 waiting",
                Some(Keys::Text("⌘ 2")),
            ),
            palette_item(th, false, None, "Route this thread to another machine", "", None),
            palette_item(th, false, None, "Check out a pull request", "", None),
        ],
        7,
        window,
    )
}
