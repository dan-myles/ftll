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
use ftll_protocol::fleet::{self, CapState, Capability, Host};
use ftll_protocol::machine::FleetMachine;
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

/// The machine names' column; the tools share what is left, equally.
const NAMES: f32 = 104.0;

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
            vec![text::para(th, th.tr("Waiting for the commander's settings…"), text::UI).color(th.ink3)],
        )];
    };
    let machines: Vec<&FleetMachine> = s
        .store
        .fleet
        .as_ref()
        .map(|f| f.machines.iter().collect())
        .unwrap_or_default();
    let admin = s.store.fleet.as_ref().is_some_and(|f| f.admin);
    let mut grid = col().key("worker-tools-grid").w_full().gap(0.0);
    // The head: tool names over each default's switch.
    let mut head = row()
        .key("worker-tools-head")
        .w_full()
        .py(space::X2)
        .gap(space::X2)
        .center_y()
        .border_sides(theme::glass::BOTTOM, th.line)
        .child(
            el().w(NAMES)
                .child(text::caption(th, th.tr("Every machine")).wrap().color(th.ink2)),
        );
    for tool in &TOOLS {
        let on = values
            .resolve(tool.setting, None, None)
            .value
            .as_bool()
            .unwrap_or(false);
        let key = tool.setting;
        head = head.child(
            col()
                .key(format!("tools-{}", tool.key))
                .w(0.0)
                .grow(1.0)
                .gap(space::X1)
                .child(text::caption(th, th.tr(tool.name)).color(th.ink))
                .child(
                    parts::switch(th, &format!("tools-default-{}", tool.key), on)
                        .label(localized!(
                            th,
                            "{} on every machine",
                            "{} en cada equipo",
                            th.tr(tool.name)
                        ))
                        .on_press(move |s: &mut State| s.set_tool_default(key, !on)),
                ),
        );
    }
    grid = grid.child(head);
    if machines.is_empty() {
        grid = grid.child(
            text::para(
                th,
                th.tr("No machines yet. Pair one on the Machines screen."),
                text::UI,
            )
            .key("worker-tools-none")
            .color(th.ink3),
        );
    }
    for m in machines {
        let id = m.machine.id.clone();
        let host = m.host.clone().unwrap_or_default();
        let mut line = row()
            .key(format!("worker-tools-{id}"))
            .w_full()
            .py(space::X2)
            .gap(space::X2)
            .border_sides(theme::glass::BOTTOM, th.line)
            .child(
                el().w(NAMES).child(
                    text::clipped(th, m.machine.name.clone(), text::UI_STRONG)
                        .key(format!("worker-tools-name-{id}"))
                        .color(th.ink),
                ),
            );
        let channels = crate::fleet::view::channels(s, th, &id, &host, admin);
        for tool in &TOOLS {
            line = line.child(cell(th, values, &id, &host, &channels, tool));
        }
        grid = grid.child(line);
    }
    vec![super::view::card(th, th.tr("Roles and tools"), vec![grid])]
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
    machine: &MachineId,
    host: &Host,
    channels: &[crate::fleet::view::Channel],
    tool: &Tool,
) -> El {
    let key = format!("tools-{}-{machine}", tool.key);
    let carried = tool.carried_by.and_then(|t| capability(host, t));
    let Some(channel) = channels.iter().find(|c| c.kind == tool.channel) else {
        return col().key(key).w(0.0).grow(1.0);
    };
    if channel.mark == Some(Status::Offline) && !channel.switchable {
        return col().key(key.clone()).w(0.0).grow(1.0).child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(crate::fleet::view::channel_lamp(th, channel))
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
        );
    }
    let resolved = values.resolve(tool.setting, Some(machine), None);
    // On as the tile shows it (the machine's roles, which the commander resolves from these same
    // settings), so the two never read differently.
    let on = channel.on;
    let own = matches!(resolved.from, Some(Level::Machine { .. }));
    let setting = tool.setting;
    let (id, flip) = (machine.clone(), !on);
    let mut cell = col().key(key.clone()).w(0.0).grow(1.0).gap(space::X1).child(
        row()
            .gap(space::X2)
            .center_y()
            .child(
                parts::switch(th, &format!("{key}-switch"), on)
                    .label(localized!(
                        th,
                        "{} on {machine}",
                        "{} en {machine}",
                        th.tr(tool.name)
                    ))
                    .on_press(move |s: &mut State| s.set_tool_for(id.clone(), setting, Some(flip))),
            )
            // The switch says on or off; the figure says how busy (the tile's lamp is its control,
            // not repeated here).
            .child(
                text::caption(th, channel.figure.clone())
                    .key(format!("{key}-figure"))
                    .color(if channel.busy { th.live } else { th.ink3 }),
            ),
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
        cell = cell.child(
            line.child(
                text::caption(th, words)
                    .key(format!("{key}-state"))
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
    if own {
        let id = machine.clone();
        cell = cell.child(
            col()
                .gap(0.0)
                .child(text::caption(th, th.tr("Set here")).color(th.ink3))
                .child(
                    el().key(format!("{key}-reset"))
                        .role("button")
                        .label(th.tr("Use default"))
                        .hit()
                        .cursor(rune::Cursor::Pointer)
                        .on_press(move |s: &mut State| s.set_tool_for(id.clone(), setting, None))
                        .child(text::caption(th, th.tr("Use default")).color(th.action)),
                ),
        );
    }
    cell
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
