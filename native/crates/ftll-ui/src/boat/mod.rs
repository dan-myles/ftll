//! Boat machines (V1, `docs/BOAT.md`): Linux VMs the commander rents from Boat, in two places.
//!
//! - Settings › Machines: a Boat page to connect, replace or disconnect the scoped key (typed into
//!   a secure field and wiped as it is sent), the guardrails and this month's spend.
//! - The Machines screen: a Boat section, one tile per rented machine with its **provider state
//!   and FTLL health as two separate readouts**, its auto-stop and cost so far, and Stop, Resume,
//!   Drain and Delete, each confirmed with a sentence that says what happens to running work.
//!
//! Everything shown comes from the fleet stream (`Fleet::rent`, admin only); every action is a
//! `provision.*` command. Answers are bound to the request that asked; a late one changes nothing
//! it no longer applies to.

pub(crate) mod list;
pub(crate) mod sheets;
pub mod view;

#[cfg(test)]
mod tests;

pub mod scenes;

use std::collections::HashMap;

use ftll_client::Update;
use ftll_protocol::credential::Secret;
use ftll_protocol::provision::{After, Command, Rent, Rented, Reply, valid_name};
use ftll_protocol::{Command as Any, Reply as AnyReply, RequestId};
use rune::TextEdit;

use crate::app::State;
use crate::i18n::Translate;

/// The auto-stops offered when adding a machine, in hours; only those within the maximum show.
pub const TTL_HOURS: [u64; 4] = [1, 2, 4, 8];

/// What a confirm is about to do to a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Stop,
    Resume,
    Drain,
    Delete,
}

/// The add form's choices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddForm {
    pub size: String,
    pub ttl_secs: u64,
    picker: Option<Picker>,
    pub threads: bool,
    pub builds: bool,
    pub devices: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Asked {
    Connect,
    Disconnect,
    Add,
    Act(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Picker {
    Size,
    AutoStop,
}

enum Sheet {
    Add(AddForm),
    Setup { id: String, confirm: bool },
    DeleteStopped(String),
}

#[derive(Default)]
pub struct Boat {
    /// The key being typed: drawn as dots, wiped as it is sent.
    pub key: TextEdit,
    /// Showing the key field to replace a connected key.
    pub replacing: bool,
    /// Asked to disconnect; waiting for the confirm.
    pub disconnecting: bool,
    /// A connect is on its way.
    pub connecting: bool,
    pub(crate) limits: bool,
    name: TextEdit,
    sheet: Option<Sheet>,
    /// The machine and the act a confirm is showing for.
    pub confirm: Option<(String, Act)>,
    /// What the commander refused, said once.
    pub error: Option<String>,
    /// What a disconnect left behind.
    pub note: Option<String>,
    asked: HashMap<RequestId, Asked>,
}

/// Boat as the fleet last said, for an admin.
pub fn rent(s: &State) -> Option<&Rent> {
    s.store.fleet.as_ref()?.rent.as_ref()
}

/// The rented machine whose satellite is fleet machine `id`, if it is one.
pub fn rented_as<'a>(
    s: &'a State,
    id: &ftll_protocol::MachineId,
) -> Option<&'a ftll_protocol::provision::Rented> {
    rent(s)?.machines.iter().find(|m| m.machine.as_ref() == Some(id))
}

/// Whether a rented machine has a tile of its own in the fleet: its satellite joined.
pub fn in_fleet(s: &State, m: &ftll_protocol::provision::Rented) -> bool {
    m.machine
        .as_ref()
        .is_some_and(|id| s.store.fleet.as_ref().is_some_and(|f| f.machine(id).is_some()))
}

fn stopped<'a>(rent: &'a Rent, id: &str) -> Option<&'a Rented> {
    rent.machines
        .iter()
        .find(|m| m.id == id && m.provider_state == "stopped" && m.op.is_none())
}

fn setting_up(m: &Rented) -> bool {
    !m.ready && matches!(m.op.as_deref(), Some("create" | "bootstrap"))
}

impl Boat {
    pub(crate) fn dialog(&self) -> bool {
        self.sheet.is_some()
    }

    fn adding(&self) -> bool {
        self.asked.values().any(|a| matches!(a, Asked::Add))
    }

    /// Motion (A1): whether `request` is one of Boat's, still unanswered: its answer (a key
    /// checked, a disconnect, a machine's act) is a beat the card and tiles move to.
    pub(crate) fn waits_on(&self, request: &RequestId) -> bool {
        self.asked.contains_key(request)
    }
}

impl State {
    fn ask_boat(&mut self, command: Command, asked: Asked) -> bool {
        match self.send(Any::Provision(command)) {
            Some(id) => {
                self.boat.asked.insert(id, asked);
                true
            }
            None => {
                self.boat.error = self.notice.take();
                false
            }
        }
    }

    pub(crate) fn boat_replace_visible(&self) -> bool {
        self.boat.replacing
            && self.sidebar.settings
            && self.settings.shows_machines()
            && self.settings.preference == Some("boat")
            && rent(self).is_some_and(|r| r.provider.connected)
    }

    pub(crate) fn dismiss_boat_key(&mut self) {
        self.boat.key = TextEdit::default().secure();
        self.boat.replacing = false;
        self.boat.error = None;
    }

    pub(crate) fn leave_boat_settings(&mut self) {
        if self.settings.preference == Some("boat") {
            self.dismiss_boat_key();
            self.boat.disconnecting = false;
            self.boat.limits = false;
            self.settings.preference = None;
        }
    }

    /// Sends the typed key, and wipes the field at once.
    pub fn connect_boat(&mut self) {
        if self.boat.connecting
            || self.boat.disconnecting
            || !rent(self).is_some_and(|r| r.provider.connected == self.boat.replacing)
        {
            return;
        }
        let typed = self.boat.key.text.trim().to_owned();
        self.boat.key = TextEdit::default().secure();
        if typed.is_empty() {
            self.boat.error = Some(localized!(self, "Paste the key first.", "Pega la clave primero."));
            return;
        }
        self.boat.error = None;
        self.boat.note = None;
        self.boat.connecting = self.ask_boat(
            Command::Connect {
                provider: "boat".into(),
                key: Secret::new(typed),
            },
            Asked::Connect,
        );
    }

    pub fn toggle_boat_replace(&mut self) {
        if self.boat.replacing {
            self.dismiss_boat_key();
        } else if !self.boat.connecting && !self.boat.disconnecting {
            self.boat.key = TextEdit::default().secure();
            self.boat.error = None;
            self.boat.replacing = true;
        }
    }

    pub fn ask_boat_disconnect(&mut self) {
        if !self.boat.connecting && !self.boat.replacing {
            self.boat.disconnecting = true;
        }
    }

    pub fn cancel_boat_disconnect(&mut self) {
        self.boat.disconnecting = false;
    }

    pub fn disconnect_boat(&mut self) {
        self.boat.disconnecting = false;
        self.ask_boat(
            Command::Disconnect {
                provider: "boat".into(),
            },
            Asked::Disconnect,
        );
    }

    /// Opens the add form on the guardrails' defaults.
    pub fn open_boat_add(&mut self) {
        let Some(rent) = rent(self).filter(|r| r.provider.connected && !self.boat.adding()) else {
            return;
        };
        let guard = &rent.provider.guard;
        let size = if guard.sizes.iter().any(|s| s == "default") {
            "default".to_owned()
        } else {
            guard.sizes.first().cloned().unwrap_or_else(|| "small".into())
        };
        let ttl_secs = guard.ttl_default_secs;
        let next = (1..=rent.machines.len() + 1)
            .rev()
            .map(|i| format!("boat-{i}"))
            .find(|name| rent.machines.iter().all(|m| &m.name != name))
            .expect("one more name than live rentals");
        self.boat.name = TextEdit::new(next);
        self.boat.sheet = Some(Sheet::Add(AddForm {
            picker: None,
            size,
            ttl_secs,
            threads: false,
            builds: true,
            devices: false,
        }));
        self.boat.error = None;
    }

    fn toggle_boat_picker(&mut self, picker: Picker) {
        if let Some(Sheet::Add(form)) = &mut self.boat.sheet {
            form.picker = (form.picker != Some(picker)).then_some(picker);
        }
    }

    pub fn pick_boat_size(&mut self, size: String) {
        if let Some(Sheet::Add(form)) = &mut self.boat.sheet {
            form.size = size;
            form.picker = None;
        }
    }

    pub fn pick_boat_ttl(&mut self, seconds: u64) {
        if let Some(Sheet::Add(form)) = &mut self.boat.sheet {
            form.ttl_secs = seconds;
            form.picker = None;
        }
    }

    pub fn toggle_boat_role(&mut self, role: &str) {
        if let Some(Sheet::Add(form)) = &mut self.boat.sheet {
            match role {
                "threads" => form.threads = !form.threads,
                "builds" => form.builds = !form.builds,
                "devices" => form.devices = !form.devices,
                _ => {}
            }
        }
    }

    pub fn add_boat_machine(&mut self) {
        let Some(Sheet::Add(form)) = &self.boat.sheet else {
            return;
        };
        if self.boat.adding() {
            return;
        }
        let name = self.boat.name.text.trim().to_owned();
        if !valid_name(&name) {
            self.boat.error = Some(localized!(
                self,
                "Use 1 to 40 lowercase letters, digits or hyphens. Start and end with a letter or digit.",
                "Usa de 1 a 40 letras minúsculas, números o guiones. Empieza y termina con una letra o un número."
            ));
            return;
        }
        if !rent(self).is_some_and(|r| {
            r.provider.connected
                && r.provider.guard.sizes.contains(&form.size)
                && form.ttl_secs <= r.provider.guard.ttl_max_secs
        }) {
            self.boat.error = Some(localized!(
                self,
                "Check the Boat connection and limits in Settings.",
                "Revisa la conexión y los límites de Boat en Ajustes."
            ));
            return;
        }
        let duties = [
            ("threads", form.threads),
            ("builds", form.builds),
            ("devices", form.devices),
        ]
        .into_iter()
        .filter(|(_, on)| *on)
        .map(|(duty, _)| duty.to_owned())
        .collect();
        self.boat.error = None;
        self.ask_boat(
            Command::Add {
                name: Some(name),
                provider: "boat".into(),
                size: form.size.clone(),
                ttl_secs: Some(form.ttl_secs),
                duties,
            },
            Asked::Add,
        );
    }

    fn show_boat_setup(&mut self, id: String) {
        self.boat.error = None;
        self.boat.sheet = Some(Sheet::Setup { id, confirm: false });
    }

    pub(crate) fn dismiss_boat_sheet(&mut self) {
        match &mut self.boat.sheet {
            Some(Sheet::Add(form)) if form.picker.is_some() => form.picker = None,
            Some(Sheet::Setup { confirm: true, .. }) => self.confirm_setup_cancel(false),
            _ => self.close_boat_sheet(),
        }
    }

    fn close_boat_sheet(&mut self) {
        if matches!(self.boat.sheet, Some(Sheet::Add(_))) {
            self.boat.error = None;
        }
        self.boat.sheet = None;
    }

    fn confirm_setup_cancel(&mut self, asking: bool) {
        if let Some(Sheet::Setup { confirm, .. }) = &mut self.boat.sheet {
            *confirm = asking;
        }
    }

    fn can_cancel_setup(&self, id: &str) -> bool {
        rent(self)
            .is_some_and(|r| r.provider.connected && r.machines.iter().any(|m| m.id == id && setting_up(m)))
            && !self
                .boat
                .asked
                .values()
                .any(|a| matches!(a, Asked::Act(target) if target == id))
    }

    fn cancel_boat_setup(&mut self) {
        let Some(Sheet::Setup { id, confirm: true }) = &self.boat.sheet else {
            return;
        };
        if !self.can_cancel_setup(id) {
            self.close_boat_sheet();
            return;
        }
        let id = id.clone();
        self.close_boat_sheet();
        self.ask_boat(Command::Cancel { id: id.clone() }, Asked::Act(id));
    }

    pub fn confirm_boat(&mut self, id: String, act: Act) {
        if act == Act::Delete && rent(self).and_then(|r| stopped(r, &id)).is_some() {
            self.boat.confirm = None;
            self.boat.sheet = Some(Sheet::DeleteStopped(id));
        } else {
            self.boat.confirm = Some((id, act));
        }
    }

    fn delete_stopped(&mut self) {
        let Some(Sheet::DeleteStopped(id)) = &self.boat.sheet else {
            return;
        };
        let id = id.clone();
        self.close_boat_sheet();
        if rent(self).and_then(|r| stopped(r, &id)).is_some() {
            self.boat.error = None;
            self.ask_boat(Command::Delete { id: id.clone() }, Asked::Act(id));
        }
    }

    pub fn cancel_boat_confirm(&mut self) {
        self.boat.confirm = None;
    }

    /// Sends the act the confirm showed.
    pub fn boat_act(&mut self) {
        let Some((id, act)) = self.boat.confirm.take() else {
            return;
        };
        let command = match act {
            Act::Stop => Command::Stop { id: id.clone() },
            Act::Resume => Command::Resume { id: id.clone() },
            Act::Drain => Command::Drain {
                id: id.clone(),
                then: After::Stop,
            },
            Act::Delete => Command::Delete { id: id.clone() },
        };
        self.boat.error = None;
        self.ask_boat(command, Asked::Act(id));
    }

    pub fn retry_boat(&mut self, id: String) {
        self.boat.error = None;
        self.ask_boat(Command::Retry { id: id.clone() }, Asked::Act(id));
    }

    pub(crate) fn boat_update(&mut self, update: &Update) {
        if let Update::Stream {
            item: ftll_protocol::StreamItem::Fleet(fleet),
            ..
        } = update
        {
            let connected = |r: &Rent| r.provider.connected;
            if fleet.rent.as_ref().map(connected) != rent(self).map(connected) {
                self.dismiss_boat_key();
                self.boat.disconnecting = false;
            }
            // A stop confirmed after a fleet change must still target the same running machine.
            if let Some((id, Act::Stop)) = &self.boat.confirm
                && !fleet.rent.as_ref().is_some_and(|r| {
                    r.provider.connected
                        && r.machines
                            .iter()
                            .any(|m| &m.id == id && m.provider_state == "running" && m.op.is_none())
                })
            {
                self.cancel_boat_confirm();
            }
            if let Some(Sheet::DeleteStopped(id)) = &self.boat.sheet
                && fleet.rent.as_ref().and_then(|r| stopped(r, id)).is_none()
            {
                self.close_boat_sheet();
            }
            let Some(Sheet::Setup { id, confirm }) = &mut self.boat.sheet else {
                return;
            };
            match fleet
                .rent
                .as_ref()
                .and_then(|r| r.machines.iter().find(|m| &m.id == id))
            {
                Some(m) if !setting_up(m) => *confirm = false,
                None if self
                    .store
                    .fleet
                    .as_ref()
                    .and_then(|f| f.rent.as_ref())
                    .is_some_and(|r| r.machines.iter().any(|m| &m.id == id)) =>
                {
                    self.close_boat_sheet()
                }
                _ => {}
            }
            return;
        }
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let Some(asked) = self.boat.asked.remove(request) else {
            return;
        };
        let b = &mut self.boat;
        match (asked, outcome) {
            (Asked::Connect, Ok(_)) => {
                b.connecting = false;
                b.replacing = false;
            }
            (Asked::Connect, Err(error)) => {
                b.connecting = false;
                b.error = Some(error.message.clone());
            }
            (Asked::Disconnect, Ok(AnyReply::Provision(Reply::Disconnected { message, .. }))) => {
                b.note = Some(message.clone());
                b.replacing = false;
            }
            (Asked::Add, Ok(AnyReply::Provision(Reply::Machine { machine }))) => {
                if matches!(b.sheet, Some(Sheet::Add(_))) {
                    self.show_boat_setup(machine.id.clone());
                }
            }
            (Asked::Disconnect | Asked::Add | Asked::Act(_), Err(error)) => {
                b.error = Some(error.message.clone())
            }
            (_, Ok(_)) => {}
        }
    }
}
