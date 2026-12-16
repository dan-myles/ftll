//! Boat machines (V1, `docs/BOAT.md`): Linux VMs the commander rents from Boat, in two places.
//!
//! - Settings › Machines: a Boat card to connect, replace or disconnect the scoped key (typed into
//!   a secure field and wiped as it is sent), the guardrails and this month's spend.
//! - The Machines screen: a Boat section, one tile per rented machine with its **provider state
//!   and FTLL health as two separate readouts**, its auto-stop and cost so far, and Stop, Resume,
//!   Drain and Delete, each confirmed with a sentence that says what happens to running work.
//!
//! Everything shown comes from the fleet stream (`Fleet::rent`, admin only); every action is a
//! `provision.*` command. Answers are bound to the request that asked; a late one changes nothing
//! it no longer applies to.

pub mod view;

#[cfg(test)]
mod tests;

pub mod scenes;

use std::collections::HashMap;

use ftll_client::Update;
use ftll_protocol::credential::Secret;
use ftll_protocol::provision::{After, Command, Rent, Reply};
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
    pub ttl_hours: u64,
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
    pub add: Option<AddForm>,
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

impl Boat {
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

    /// Sends the typed key, and wipes the field at once.
    pub fn connect_boat(&mut self) {
        let typed = self.boat.key.text.trim().to_owned();
        self.boat.key.clear();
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
        self.boat.replacing = !self.boat.replacing;
        self.boat.key.clear();
        self.boat.error = None;
    }

    pub fn ask_boat_disconnect(&mut self) {
        self.boat.disconnecting = true;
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
        let Some(rent) = rent(self) else { return };
        let guard = &rent.provider.guard;
        let size = if guard.sizes.iter().any(|s| s == "default") {
            "default".to_owned()
        } else {
            guard.sizes.first().cloned().unwrap_or_else(|| "small".into())
        };
        let ttl_hours = (guard.ttl_default_secs / 3600).clamp(1, 8);
        self.boat.add = Some(AddForm {
            size,
            ttl_hours,
            threads: false,
            builds: true,
            devices: false,
        });
        self.boat.error = None;
    }

    pub fn close_boat_add(&mut self) {
        self.boat.add = None;
    }

    pub fn pick_boat_size(&mut self, size: String) {
        if let Some(form) = self.boat.add.as_mut() {
            form.size = size;
        }
    }

    pub fn pick_boat_ttl(&mut self, hours: u64) {
        if let Some(form) = self.boat.add.as_mut() {
            form.ttl_hours = hours;
        }
    }

    pub fn toggle_boat_role(&mut self, role: &str) {
        if let Some(form) = self.boat.add.as_mut() {
            match role {
                "threads" => form.threads = !form.threads,
                "builds" => form.builds = !form.builds,
                "devices" => form.devices = !form.devices,
                _ => {}
            }
        }
    }

    pub fn add_boat_machine(&mut self) {
        let Some(form) = self.boat.add.clone() else { return };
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
                name: None,
                provider: "boat".into(),
                size: form.size,
                ttl_secs: Some(form.ttl_hours * 3600),
                duties,
            },
            Asked::Add,
        );
    }

    pub fn confirm_boat(&mut self, id: String, act: Act) {
        self.boat.confirm = Some((id, act));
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
            (Asked::Add, Ok(_)) => b.add = None,
            (Asked::Disconnect | Asked::Add | Asked::Act(_), Err(error)) => {
                b.error = Some(error.message.clone())
            }
            (_, Ok(_)) => {}
        }
    }
}
