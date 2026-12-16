//! Self-update (U6): machines on another build than the commander's. The commander is the
//! fleet's update source; a machine announcing another build shows "Update", the screen "Update
//! all", and a machine being updated says so until it is back on the commander's build (or back on
//! its own after a rollback, which the commander's answer and the build it announces show).

use crate::i18n::Translate;
use ftll_design::theme::brand;
use ftll_protocol::machine::{Machine, MachineStatus};
use ftll_protocol::update::build_of;
use ftll_protocol::{Command, MachineId};
use rune::{El, col, row};

use super::{Asked, fleet};
use crate::app::State;
use crate::theme::parts::{Lamp, Tone};
use crate::theme::{self, Theme, glass, motion, parts, text};

/// Whether `machine` runs another build than its commander: both name one, and they differ.
pub fn behind(s: &State, machine: &Machine) -> bool {
    let ours = fleet(s).and_then(|f| f.software.as_deref()).and_then(build_of);
    match (ours, build_of(&machine.software)) {
        (Some(ours), Some(theirs)) => ours != theirs,
        _ => false,
    }
}

/// "Build 3f2a91c, the commander has 8c04d1e", for a machine that's behind.
pub fn behind_words(s: &State, machine: &Machine) -> Option<String> {
    if !behind(s, machine) {
        return None;
    }
    let ours = fleet(s)?.software.as_deref().and_then(build_of)?;
    let theirs = build_of(&machine.software)?;
    let short = |b: &str| b.chars().take(7).collect::<String>();
    Some(localized!(
        s,
        "Build {}, the construct has {}",
        "Versión {}, el constructo tiene {}",
        short(theirs),
        short(ours)
    ))
}

// OpenCode versions
/// The version `m`'s agent should be on, when it isn't: the newest it supports.
pub fn opencode_wanted(m: &ftll_protocol::machine::FleetMachine) -> Option<&str> {
    let backend = m.backend.as_ref()?;
    let wanted = backend.supported.last()?;
    let current = backend.version.as_deref();
    (!backend.supported.iter().any(|v| Some(v.as_str()) == current)).then_some(wanted.as_str())
}

impl State {
    /// Installs OpenCode `version` on `machine`, a version it supports.
    pub fn install_opencode(&mut self, machine: MachineId, version: String) {
        if !self.machines.installing.insert(machine.clone()) {
            return;
        }
        self.ask(
            Command::Update(ftll_protocol::update::Command::Opencode {
                machine: machine.clone(),
                version,
            }),
            Asked::Opencode(machine),
        );
    }

    /// Hands `machine` the commander's build.
    pub fn update_machine(&mut self, machine: MachineId) {
        if !eligible(self).any(|m| m.id == machine) {
            return;
        }
        self.send_update(machine);
    }

    fn send_update(&mut self, machine: MachineId) {
        let request = self.ask(
            Command::Update(ftll_protocol::update::Command::Machine {
                machine: machine.clone(),
            }),
            Asked::Update(machine.clone()),
        );
        if request.is_some() {
            self.machines.updating.insert(machine, false);
        }
    }

    /// Hands every online machine on another build the commander's.
    pub fn update_all(&mut self) {
        let behind: Vec<_> = eligible(self).map(|m| m.id.clone()).collect();
        for machine in behind {
            self.send_update(machine);
        }
    }

    /// A machine being updated is done once it announces the commander's build, or is back
    /// online after restarting (rolled back to its own).
    pub(crate) fn updates_settled(&mut self) {
        let Some(fleet) = fleet(self) else { return };
        let mut done = Vec::new();
        let mut restarted = Vec::new();
        for (id, went) in &self.machines.updating {
            let Some(m) = fleet.machine(id) else { continue };
            let online = m.machine.status == MachineStatus::Online;
            if !behind(self, &m.machine) || (*went && online) {
                done.push(id.clone());
            } else if !online {
                restarted.push(id.clone());
            }
        }
        for id in done {
            self.machines.updating.remove(&id);
        }
        for id in restarted {
            self.machines.updating.insert(id, true);
        }
    }
}

/// The machine's "Update" button, or what it is doing: `None` when it runs the commander's build.
pub fn button(s: &State, th: &Theme, machine: &Machine) -> Option<El> {
    if !behind(s, machine) {
        return None;
    }
    let id = machine.id.clone();
    if s.machines.updating.contains_key(&id) {
        return Some(
            theme::button(th, &format!("update-{id}"), th.tr("Updating"), Tone::Quiet).disabled(true),
        );
    }
    let button = theme::button(th, &format!("update-{id}"), th.tr("Update"), Tone::Secondary);
    Some(if machine.status == MachineStatus::Online {
        button.help(th.tr("Install this construct's build on it and restart it; it goes back to its own if the new one doesn't start").to_owned())
            .on_press(move |s: &mut State| s.update_machine(id.clone()))
    } else {
        button.disabled(true).opacity(0.55).help(localized!(
            th,
            "Reconnect this machine to update it.",
            "Vuelve a conectar este equipo para actualizarlo."
        ))
    })
}

/// "Install OpenCode 2.4.6" on a card whose OpenCode isn't one FTLL supports, or that it is.
pub fn opencode_button(s: &State, th: &Theme, m: &ftll_protocol::machine::FleetMachine) -> Option<El> {
    let wanted = opencode_wanted(m)?.to_owned();
    let id = m.machine.id.clone();
    if s.machines.installing.contains(&id) {
        return Some(
            theme::button(
                th,
                &format!("opencode-{id}"),
                &localized!(th, "Installing OpenCode {wanted}", "Instalando OpenCode {wanted}"),
                Tone::Quiet,
            )
            .disabled(true),
        );
    }
    let online = m.machine.status == MachineStatus::Online;
    Some(
        theme::button(
            th,
            &format!("opencode-{id}"),
            &localized!(th, "Install OpenCode {wanted}", "Instalar OpenCode {wanted}"),
            Tone::Secondary,
        )
        .disabled(!online)
        .on_press(move |s: &mut State| s.install_opencode(id.clone(), wanted.clone())),
    )
}

fn eligible(s: &State) -> impl Iterator<Item = &Machine> {
    fleet(s)
        .filter(|f| f.admin)
        .into_iter()
        .flat_map(|f| &f.machines)
        .map(|m| &m.machine)
        .filter(|m| {
            m.status == MachineStatus::Online && behind(s, m) && !s.machines.updating.contains_key(&m.id)
        })
}

pub fn all(s: &State, th: &Theme) -> Option<El> {
    let count = eligible(s).count();
    (count >= 2).then(|| {
        let title = if count == 2 {
            localized!(th, "Update both", "Actualizar ambos")
        } else {
            localized!(th, "Update {count} machines", "Actualizar {count} equipos")
        };
        theme::button(th, "update-all", &title, Tone::Primary).on_press(State::update_all)
    })
}

pub(super) fn page(s: &State, th: &Theme, fleet: &ftll_protocol::machine::Fleet) -> El {
    let p = brand::palette(th);
    let name = &fleet.commander;
    let build = fleet.software.as_deref().and_then(build_of);
    let line = match build {
        Some(id) => localized!(th, "{name} runs build {id}.", "{name} usa la versión {id}."),
        None => localized!(
            th,
            "{name} hasn’t reported a build.",
            "{name} no ha indicado su versión."
        ),
    };
    let header = row()
        .w_full()
        .gap(12.)
        .center_y()
        .child(
            col()
                .grow(1.)
                .w(0.)
                .gap(6.)
                .child(
                    text::para(
                        th,
                        localized!(th, "Update machines", "Actualizar equipos"),
                        brand::PAGE_TITLE,
                    )
                    .color(p.foreground),
                )
                .child(
                    text::para(th, line, brand::BODY.lh(23.))
                        .key("fleet-build")
                        .color(p.muted_foreground),
                ),
        )
        .children(all(s, th));
    let mut rows = col().w_full();
    let mut machines: Vec<_> = fleet.machines.iter().collect();
    machines.sort_by_key(|m| (m.machine.status != MachineStatus::Online, !behind(s, &m.machine)));
    for m in machines {
        let machine = &m.machine;
        let id = &machine.id;
        let online = machine.status == MachineStatus::Online;
        let different = behind_words(s, machine);
        let current = build.is_some() && build == build_of(&machine.software);
        let (lamp, label) = if !online {
            (Lamp::Offline, th.tr("Offline").to_owned())
        } else if let Some(reason) = different {
            (Lamp::Signal, reason)
        } else if current {
            (Lamp::Live, localized!(th, "Current", "Actual"))
        } else {
            (
                Lamp::Unavailable,
                localized!(th, "Build unknown", "Versión desconocida"),
            )
        };
        let action = button(s, th, machine).or_else(|| {
            (current && online).then(|| {
                row()
                    .px(8.)
                    .py(3.)
                    .radius(theme::radius::EXCERPT)
                    .border(1., p.border)
                    .child(
                        text::line(th, th.tr("Up to date"), brand::mono(12., 400., 18.))
                            .color(p.muted_foreground),
                    )
            })
        });
        rows = rows.child(
            row()
                .w_full()
                .min_h(68.)
                .center_y()
                .gap(13.)
                .border_sides(glass::TOP, p.border)
                .key(format!("fleet-version-{id}"))
                .child(parts::lamp(th, lamp, 7.))
                .child(
                    col()
                        .w(0.)
                        .grow(1.)
                        .gap(3.)
                        .child(
                            text::clipped(th, machine.display_name(), brand::geist(15., 500., 23.))
                                .color(p.foreground),
                        )
                        .child(
                            text::para(th, label, brand::geist(13., 400., 20.))
                                .key(format!("build-status-{id}"))
                                .color(p.muted_foreground),
                        ),
                )
                .children(action),
        );
    }
    motion::page(
        th,
        col()
            .key("fleet-updates")
            .w_full()
            .gap(21.)
            .child(header)
            .child(rows),
    )
}
