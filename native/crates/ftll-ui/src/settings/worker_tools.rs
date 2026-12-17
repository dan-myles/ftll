//! Settings › Worker tools (B1.6, docs/FLEET.md §9.5): what agents get on each machine, as one
//! grid of machines × tools. The top row holds each tool's default for every machine (the
//! setting at `Level::Global`); a cell sets one machine its own way (`Level::Machine`), and
//! "Use default" takes that back. These are the same machine settings the Machines tile switches,
//! so the two never disagree.
//!
//! A cell reads the machine's capability for the tool (`fleet::Host::capabilities`): a tool this
//! machine can't have is muted with the offline machine's dotted mark and its reason, and has no
//! switch (`crate::fleet::view::unavailable_line`).

use crate::i18n::Translate;
use ftll_design::theme::brand;
use ftll_protocol::fleet::{self, CapState, Capability, Host};
use ftll_protocol::machine::{FleetMachine, MachineStatus};
use ftll_protocol::settings::{self, Level};
use ftll_protocol::{Command, MachineId};
use rune::{El, col, el, row};
use serde_json::Value;

use super::Asked;
use crate::app::State;
use crate::theme::{self, Status, Theme, parts, space, text};

/// One column of the grid: a role or tool, the setting that turns it on, and the capability that
/// says where it can run.
pub struct Tool {
    /// The capability's key, which also names the column (`tools-<key>`).
    pub key: &'static str,
    /// The Machines tile's channel for it (`fleet::view::Channel::kind`).
    pub channel: &'static str,
    pub setting: &'static str,
    pub name: &'static str,
    /// The tool that carries it, whose install state shows in the cell (`baku`, `simlock`).
    pub carried_by: Option<&'static str>,
}

/// The columns, in the capability matrix's order.
pub const TOOLS: [Tool; 4] = [
    Tool {
        key: "threads",
        channel: "threads",
        setting: fleet::THREADS,
        name: "Runs threads",
        carried_by: None,
    },
    Tool {
        key: "builds",
        channel: "build",
        setting: fleet::BUILD,
        name: "Builds",
        carried_by: None,
    },
    Tool {
        key: "devices",
        channel: "devices",
        setting: fleet::DEVICES,
        // The tile's channel and F1's rows call it Devices.
        name: "Devices",
        carried_by: Some("simlock"),
    },
    Tool {
        key: "3d",
        channel: "3d",
        setting: fleet::THREE_D,
        name: "3D",
        carried_by: Some("baku"),
    },
];

fn names() -> El {
    col().w(0.).grow(220.).min_w(0.).shrink().gap(3.)
}

fn column() -> El {
    col().w(0.).grow(195.).min_w(0.).shrink().pl(16.).gap(7.)
}

/// Motion (A1): how far behind the row above a row's switches follow a default that flips, and
/// the most any row waits, so a long fleet still settles in a beat.
const ROW_TURN: f32 = 0.04;
const MOST_WAIT: f32 = 0.24;

impl State {
    /// Sets `key`'s default for every machine.
    pub fn set_tool_default(&mut self, key: &str, on: bool) {
        self.set_tool_at(key, Level::Global, Some(Value::Bool(on)));
    }

    /// Sets `key` for `machine` alone; `None` takes its own value away, so the default shows.
    pub fn set_tool_for(&mut self, machine: MachineId, key: &str, on: Option<bool>) {
        self.set_tool_at(key, Level::Machine { machine }, on.map(Value::Bool));
    }

    fn set_tool_at(&mut self, key: &str, level: Level, value: Option<Value>) {
        let expect = self.settings.commander.as_ref().map(|values| values.rev);
        let command = Command::Settings(settings::Command::Set {
            key: key.to_owned(),
            level: level.clone(),
            value,
            expect,
        });
        match self.send(command) {
            Some(id) => {
                self.settings.asked.insert(
                    id,
                    Asked::Set {
                        key: key.to_owned(),
                        level,
                    },
                );
            }
            None => self.settings.error = self.notice.take(),
        }
    }
}

/// The page's cards: each tool's default, then every machine's row.
pub fn page(s: &State, th: &Theme) -> Vec<El> {
    let Some(values) = s.settings.commander.as_ref() else {
        return vec![super::view::card(
            th,
            th.tr("Worker tools"),
            vec![text::para(th, th.tr("Waiting for the construct's settings…"), text::UI).color(th.ink3)],
        )];
    };
    let machines: Vec<&FleetMachine> = s
        .store
        .fleet
        .as_ref()
        .map(|f| f.machines.iter().collect())
        .unwrap_or_default();
    let admin = s.store.fleet.as_ref().is_some_and(|f| f.admin);
    let mut head = row()
        .key("worker-tools-head")
        .w_full()
        .min_h(44.)
        .center_y()
        .child(names().child(text::line(th, th.tr("Machine"), brand::geist(14., 480., 21.)).color(th.ink2)));
    let mut defaults = row()
        .key("worker-tools-defaults")
        .w_full()
        .min_h(65.)
        .center_y()
        .fill(th.panel)
        .border_sides(theme::glass::TOP, th.line)
        .child(
            names().child(
                text::para(
                    th,
                    localized!(th, "Fleet defaults", "Valores de la flota"),
                    brand::geist(15., 540., 23.),
                )
                .pl(14.)
                .color(th.ink),
            ),
        );
    for tool in &TOOLS {
        let key = tool.setting;
        let on = values.resolve(key, None, None).value.as_bool().unwrap_or(false);
        head = head.child(
            column()
                .key(format!("tools-{}", tool.key))
                .child(text::para(th, th.tr(tool.name), brand::geist(14., 480., 21.)).color(th.ink2)),
        );
        defaults = defaults.child(
            column().child(
                row()
                    .gap(12.)
                    .center_y()
                    .flex_wrap()
                    .children(admin.then(|| {
                        parts::compact_switch(th, &format!("tools-default-{}", tool.key), on, 0.)
                            .label(localized!(
                                th,
                                "{} on every machine",
                                "{} en cada equipo",
                                th.tr(tool.name)
                            ))
                            .on_press(move |s: &mut State| s.set_tool_default(key, !on))
                    }))
                    .child(
                        text::line(
                            th,
                            th.tr(if on { "On" } else { "Off" }),
                            brand::geist(14., 400., 21.),
                        )
                        .color(th.ink),
                    ),
            ),
        );
    }
    let mut grid = col()
        .key("worker-tools-grid")
        .w_full()
        .child(head)
        .child(defaults);
    if machines.is_empty() {
        return vec![
            grid.child(
                text::para(
                    th,
                    th.tr("No machines yet. Pair one on the Machines screen."),
                    text::UI,
                )
                .key("worker-tools-none")
                .pt(18.)
                .color(th.ink3),
            ),
        ];
    }
    let online = machines
        .iter()
        .filter(|m| m.machine.status == MachineStatus::Online)
        .count();
    for (row_n, m) in machines.into_iter().enumerate() {
        let id = &m.machine.id;
        let host = m.host.clone().unwrap_or_default();
        let icon = crate::machines::view::machine_icon(s, m);
        let role = if m.machine.status != MachineStatus::Online {
            th.tr("Offline")
        } else if crate::machines::home(s) == Some(id) {
            th.tr("Construct")
        } else if icon == brand::MachineIcon::Vm {
            th.tr("Boat VM")
        } else if host.roles.dedicated() {
            th.tr("Build host")
        } else {
            th.tr("Satellite")
        };
        let mut line = row()
            .key(format!("worker-tools-{id}"))
            .w_full()
            .min_h(100.)
            .py(10.)
            .center_y()
            .border_sides(theme::glass::TOP, th.line)
            .child(
                names().child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(12.)
                        .child(icon.icon(42.).key(format!("worker-tools-art-{id}")))
                        .child(
                            col()
                                .min_w(0.)
                                .shrink()
                                .gap(3.)
                                .child(
                                    text::clipped(th, m.machine.display_name(), brand::geist(15., 530., 23.))
                                        .key(format!("worker-tools-name-{id}"))
                                        .help(m.machine.display_name())
                                        .color(th.ink),
                                )
                                .child(text::clipped(th, role, brand::geist(12., 400., 18.)).color(th.ink2)),
                        ),
                ),
            );
        let channels = crate::fleet::view::channels(s, th, m, &host, admin);
        let turn = (row_n as f32 * ROW_TURN).min(MOST_WAIT);
        for tool in &TOOLS {
            line = line.child(cell(th, values, m, &host, &channels, tool, turn));
        }
        grid = grid.child(line);
    }
    let total = if online == 1 {
        localized!(th, "1 machine online", "1 equipo en línea")
    } else {
        localized!(th, "{online} machines online", "{online} equipos en línea")
    };
    vec![
        grid.child(
            row()
                .w_full()
                .border_sides(theme::glass::TOP, th.line)
                .pt(18.)
                .center_y()
                .gap(8.)
                .child(parts::lamp(th, parts::Lamp::Unavailable, 7.))
                .child(
                    text::para(
                        th,
                        localized!(th, "Unavailable on this machine", "No disponible en este equipo"),
                        brand::geist(13., 400., 20.),
                    )
                    .color(th.ink2),
                )
                .child(el().grow(1.))
                .child(
                    text::line(th, total, brand::mono(12., 400., 18.)).color(if online > 0 {
                        th.live
                    } else {
                        th.ink2
                    }),
                ),
        ),
    ]
}

fn capability<'a>(host: &'a Host, key: &str) -> Option<&'a Capability> {
    host.capabilities.iter().find(|c| c.key == key)
}

/// One machine's cell for one tool, read from the same channel the Machines tile draws
/// (`fleet::view::channels`): why it can't run here (the channel's dotted lamp and reason, no
/// switch), or its switch, whether it follows the default, its figure, and its tool's
/// install state.
fn cell(
    th: &Theme,
    values: &settings::Values,
    member: &FleetMachine,
    host: &Host,
    channels: &[crate::fleet::view::Channel],
    tool: &Tool,
    turn: f32,
) -> El {
    let machine = &member.machine.id;
    let key = format!("tools-{}-{machine}", tool.key);
    let carried = tool.carried_by.and_then(|t| capability(host, t));
    let Some(channel) = channels.iter().find(|c| c.kind == tool.channel) else {
        return column().key(key);
    };
    // A switch replaces its unavailable reason in the same space. Keep the slot covered
    // while the row changes height. Fading through the ground here flashes between forms.
    if channel.mark == Some(Status::Offline) && !channel.switchable {
        return column().key(key.clone()).child(theme::motion::replace(
            row()
                .key(format!("{key}.form-unavailable"))
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(parts::lamp(th, parts::Lamp::Unavailable, 7.))
                .child(
                    // A short form in the cell, the whole reason in its tooltip, as the tile's
                    // channels show it.
                    text::caption(
                        th,
                        short(&channel.words).map_or_else(|| channel.words.clone(), |s| th.tr(s).to_owned()),
                    )
                    .key(format!("{key}-why"))
                    .help(channel.words.clone())
                    .wrap()
                    .color(th.ink3)
                    .grow(1.0)
                    .shrink(),
                ),
        ));
    }
    let threads = tool.setting == fleet::THREADS;
    let figure = if threads && (channel.on || member.machine.load.is_some_and(|l| l.running_threads > 0)) {
        crate::machines::view::thread_load(th, member).unwrap_or_else(|| counted(th, channel))
    } else {
        counted(th, channel)
    };
    let resolved = values.resolve(tool.setting, Some(machine), None);
    // On as the tile shows it (the machine's roles, which the commander resolves from these same
    // settings), so the two never read differently.
    let on = channel.on;
    let own = matches!(resolved.from, Some(Level::Machine { .. }));
    let setting = tool.setting;
    let (id, flip) = (machine.clone(), !on);
    // A cell that follows the default takes its row's turn when the default flips; one set here
    // changes at once, as it changed by your hand.
    let after = if own { 0.0 } else { turn };
    // The figure beside the switch names what it counts. The tooltip and screen reader
    // get the full description.
    // Motion (A1): it changes as words. Where the row waits its turn, a holder per on or off makes
    // a flip wait with the switch (the old figure clears, the new one shows as the switch moves),
    // while a count still changes at once.
    let words = theme::motion::words(
        th,
        text::line(th, figure.clone(), brand::geist(13., 400., 20.))
            .key(format!("{key}-figure.{on}.{figure}"))
            .color(if on { th.ink } else { th.ink2 }),
    );
    let description = if threads && channel.words != figure {
        format!("{}, {figure}", channel.words)
    } else {
        channel.words.clone()
    };
    let mut figure_line = row()
        .key(format!("{key}-figure"))
        .help(description.clone())
        .label(description)
        .child(if after > 0.0 {
            theme::motion::screen(row().key(format!("{key}-figure.{on}")).child(words)).enter_delay(after)
        } else {
            words
        });
    if threads && channel.switchable {
        let machine = machine.clone();
        figure_line = theme::motion::hover(
            figure_line
                .role("button")
                .focusable(true)
                .hit()
                .help(th.tr("Threads at once"))
                .on_press_tx(move |s: &mut State, tx: &mut rune::Tx| {
                    s.settings_page(settings::Page::Machines);
                    s.settings_context(Level::Machine {
                        machine: machine.clone(),
                    });
                    s.settings.preference = Some("machine");
                    tx.scroll_into_view(format!("setting-{}", fleet::THREAD_SLOTS));
                }),
            th.hover,
        );
    }
    let mut form = col()
        .key(format!("{key}.form-tool"))
        .w_full()
        .gap(space::X1)
        .child(
            row()
                .w_full()
                .gap(9.)
                .center_y()
                .flex_wrap()
                .children(channel.switchable.then(|| {
                    parts::compact_switch(th, &format!("{key}-switch"), on, after)
                        .label(localized!(
                            th,
                            "{} on {machine}",
                            "{} en {machine}",
                            th.tr(tool.name)
                        ))
                        .on_press(move |s: &mut State| s.set_tool_for(id.clone(), setting, Some(flip)))
                }))
                .child(figure_line),
        );
    // What the tool itself is doing: its version, installing, or why it failed.
    let state = carried.map(|t| match t.state {
        CapState::Available => (
            None,
            t.version
                .clone()
                .map(|v| localized!(th, "Version {v}", "Versión {v}")),
        ),
        CapState::Installing => (Some(Status::Running), Some(th.tr("Installing…").to_owned())),
        CapState::Failed => (
            Some(Status::Failed),
            Some(
                t.reason
                    .clone()
                    .unwrap_or_else(|| th.tr("Didn't install").to_owned()),
            ),
        ),
        CapState::Unavailable => (None, t.reason.clone()),
        CapState::Off => (None, None),
    });
    if let Some((mark, Some(words))) = state {
        let mut line = row().gap(space::X1).center_y();
        if let Some(mark) = mark {
            line = line.child(parts::mark(th, mark));
        }
        // Motion (A1): the tool's state (installing, its version) changes as words.
        form = form.child(
            line.child(
                text::caption(th, words.clone())
                    .key(format!("{key}-state.{words}"))
                    .color(if mark == Some(Status::Failed) {
                        th.ink
                    } else {
                        th.ink3
                    })
                    .wrap()
                    .shrink(),
            ),
        );
    }
    // Set for this machine alone: says so, and offers the default back.
    // Motion (A1): it unfolds under the switch and folds away when the default is taken back.
    if own && channel.switchable {
        let id = machine.clone();
        form = form.child(theme::motion::unfold(
            col()
                .key(format!("{key}-own"))
                .w_full()
                .gap(0.0)
                .child(text::caption(th, th.tr("Set here")).color(th.ink3))
                .child(
                    el().key(format!("{key}-reset"))
                        .role("button")
                        .label(th.tr("Use default"))
                        .focusable(true)
                        .hit()
                        .cursor(rune::Cursor::Pointer)
                        .on_press(move |s: &mut State| s.set_tool_for(id.clone(), setting, None))
                        .child(text::caption(th, th.tr("Use default")).color(th.action)),
                ),
        ));
    }
    column().key(key).child(theme::motion::cut(form))
}

/// A channel's figure with what it counts, short enough for the column: "1/4 busy", "1/6
/// leased", "1/2 open". "on", "off" and "wait" say what they are already.
fn counted(th: &Theme, channel: &crate::fleet::view::Channel) -> String {
    let figure = &channel.figure;
    if !figure.contains('/') {
        return figure.clone();
    }
    match channel.kind {
        "build" => localized!(th, "{figure} busy", "{figure} ocupadas"),
        "devices" => localized!(th, "{figure} leased", "{figure} asignados"),
        "3d" => localized!(th, "{figure} open", "{figure} abiertas"),
        _ => figure.clone(),
    }
}

/// A reason short enough for a grid cell: what the machine lacks, in a few words. The whole
/// reason is the cell's tooltip.
fn short(reason: &str) -> Option<&'static str> {
    if reason.contains("Xcode") || reason.contains("Android SDK") {
        Some("Needs Xcode or Android SDK")
    } else if reason.contains("Apple silicon") || reason.contains("x86_64") {
        Some("Needs Apple silicon or x86_64")
    } else if reason.starts_with("Not enough disk") {
        Some("Not enough disk")
    } else {
        None
    }
}

/// The tools a cell names, for scenes and tests.
pub fn tool(key: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.key == key)
}
