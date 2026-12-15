//! Self-update (U6): machines on another build than the commander's. The commander is the
//! fleet's update source; a machine announcing another build shows "Update", the screen "Update
//! all", and a machine being updated says so until it is back on the commander's build (or back on
//! its own after a rollback, which the commander's answer and the build it announces show).

use crate::i18n::Translate;
use ftll_protocol::machine::{Machine, MachineStatus};
use ftll_protocol::update::build_of;
use ftll_protocol::{Command, MachineId};
use rune::El;

use super::{Asked, fleet};
use crate::app::State;
use crate::theme::parts::Tone;
use crate::theme::{self, Theme};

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
        "Build {}, the commander has {}",
        "Versión {}, el coordinador tiene {}",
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
        if self.machines.updating.insert(machine.clone(), false).is_some() {
            return;
        }
        self.ask(
            Command::Update(ftll_protocol::update::Command::Machine {
                machine: machine.clone(),
            }),
            Asked::Update(machine),
        );
    }

    /// Hands every online machine on another build the commander's.
    pub fn update_all(&mut self) {
        let behind: Vec<MachineId> = fleet(self)
            .map(|f| {
                f.machines
                    .iter()
                    .map(|m| &m.machine)
                    .filter(|m| m.status == MachineStatus::Online && behind(self, m))
                    .map(|m| m.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        for machine in behind {
            self.update_machine(machine);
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
    let online = machine.status == MachineStatus::Online;
    Some(
        theme::button(th, &format!("update-{id}"), th.tr("Update"), Tone::Secondary)
            .help(th.tr("Install this commander's build on it and restart it; it goes back to its own if the new one doesn't start").to_owned())
            .disabled(!online)
            .on_press(move |s: &mut State| s.update_machine(id.clone())),
    )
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

/// "Update all", for the screen's header, when two or more online machines are on another build.
pub fn all(s: &State, th: &Theme) -> Option<El> {
    let count = fleet(s)?
        .machines
        .iter()
        .filter(|m| m.machine.status == MachineStatus::Online && behind(s, &m.machine))
        .count();
    (count >= 2).then(|| {
        theme::button(
            th,
            "update-all",
            &localized!(th, "Update {count} machines", "Actualizar {count} equipos"),
            Tone::Secondary,
        )
        .on_press(State::update_all)
    })
}
