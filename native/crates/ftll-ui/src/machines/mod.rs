//! Machines: the fleet the commander runs, as a screen the rail opens, and the places a machine
//! shows up elsewhere in the app.
//!
//! - [`view`]: the Machines screen. Each machine with its status, route, load, backend and
//!   loadout; devices waiting for approval; paired apps.
//! - [`dialogs`]: pairing a new machine (QR and link), approving one with its phrase, revoking,
//!   and connecting this app to another commander.
//! - [`ssh`]: adding a machine over SSH, its steps as they go, and what to fix when it fails.
//! - [`picker`]: which machine a new thread runs on.
//! - [`thread`]: the open thread's machine, and what the app offers while that machine is offline.
//!
//! Everything comes from the commander's fleet stream ([`ftll_client::Topic::Fleet`]); every
//! action is a command to the commander. Results are bound to the request that asked for them,
//! so a reply that arrives after its dialog closed changes nothing.

use crate::i18n::Translate;
mod actions;
mod connect;
pub mod dialogs;
mod overview;
mod satellite;
pub(crate) use overview::{page_header, shows_minutes};
pub(crate) mod tools;
// Host picker (U6)
pub mod host;
pub mod picker;
// Self-update (U6)
pub mod update;
// Thread transfer (H9)
pub mod transfer;
// Dogfood follow-ups (F3)
pub mod reach;
pub mod scenes;
// SSH bootstrap (P2)
pub mod ssh;
pub mod thread;
pub mod view;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;

use ftll_client::Update;
use ftll_protocol::link::Role;
use ftll_protocol::machine::{self, DeviceId, Fleet, FleetMachine, MachineStatus, Pairing};
use ftll_protocol::placement::Place;
use ftll_protocol::{Command, MachineId, ProjectId, Reply, RequestId};
use rune::TextEdit;

use crate::app::State;

/// How the app reaches a commander other than this machine's: pairs with the one a link names,
/// or goes back to this machine's. The host runs it off the UI thread and reports back with
/// [`State::joined`].
pub trait Connector {
    /// Pairs this app with the commander `link` names and switches to it. `attempt` comes back
    /// with the outcome, so a later attempt's answer is the one that counts.
    fn join(&self, link: String, attempt: u64);
    /// Forgets the other commander and connects to this machine's again.
    fn go_local(&self);
    /// The commander this app is paired with, when it isn't this machine's.
    fn remote(&self) -> Option<String>;
    // Roles (O2)
    /// Makes this Mac the commander: keeps the role and starts `ftll up`, then connects to it.
    fn commander(&self);
    /// Starts (or with `false` stops) looking for commanders on this LAN; each change comes
    /// back through [`State::nearby_seen`].
    fn browse(&self, on: bool);
    /// Asks `nearby` to let this app join with no code. The phrase comes back through
    /// [`State::asked_phrase`], the outcome through [`State::joined`] with `attempt`.
    fn ask(&self, nearby: ftll_client::Nearby, attempt: u64);
    /// Stops waiting for an approval.
    fn stop_ask(&self);
    /// Makes this Mac's FTLL a login service and hands the running `ftll up` over to it; the
    /// outcome comes back through [`State::kept_running`].
    fn keep_running(&self);
    /// Lists what FTLL keeps on this Mac; the answer comes back through [`State::surveyed`].
    fn survey(&self);
    /// Show this app's own data folder in Finder. Preview connectors do nothing.
    fn show_data_folder(&self) {}
    /// Removes everything `found` lists from this Mac; the outcome comes back through
    /// [`State::removed_from_mac`].
    fn remove_from_mac(&self, found: ftll_client::this_mac::Footprint);
    /// Stops this Mac's commander and makes it a client; the outcome comes back through
    /// [`State::became_client`].
    fn become_client(&self, found: ftll_client::this_mac::Footprint);
    /// Connection lamp (O2): forgets the commander this client is paired with and closes the
    /// link. The app then picks one again.
    fn disconnect(&self);
    /// The paired commander's key, short (its iroh key or pinned fingerprint), for the card.
    fn remote_key(&self) -> Option<String>;
}

/// What the Machines screen and its dialogs hold.
#[derive(Default)]
pub struct Machines {
    /// The screen is showing in the main column.
    pub open: bool,
    page: overview::Page,
    pub pair: Option<Pair>,
    /// A pending device whose phrase is being compared.
    pub approve: Option<DeviceId>,
    /// A device about to be revoked.
    pub revoke: Option<DeviceId>,
    action: Option<actions::Action>,
    pub connect: Option<Connect>,
    connect_attempt: u64,
    pub picker: Option<picker::Picker>,
    /// A first checkout requested for a new thread.
    pub(crate) preparing: Option<(RequestId, ProjectId, MachineId)>,
    /// Where each project's last new thread was asked to run.
    pub places: HashMap<ProjectId, Place>,
    /// Requests in flight, and what each was for.
    asked: HashMap<RequestId, Asked>,
    /// The last thing that went wrong, said on the screen.
    pub error: Option<String>,
    pub connector: Option<Arc<dyn Connector + Send + Sync>>,
    /// Transport and public target, never a pairing link or credentials.
    pub(crate) commander_route: Option<String>,
    pub(crate) fixed_commander: bool,
    // Dogfood follow-ups (F3)
    /// Who can reach the commander.
    pub reach: reach::Reach,
    // SSH bootstrap (P2)
    /// The "Add a machine over SSH" sheet.
    pub ssh: Option<ssh::SshSheet>,
    /// Tiles whose Details are open.
    pub details: std::collections::HashSet<MachineId>,
    // Thread transfer (H9)
    /// "Move to which machine?", while it asks.
    pub mover: Option<transfer::Mover>,
    /// Moves whose line the user dismissed, by move id.
    pub dismissed: std::collections::HashSet<String>,
    // Host picker (U6)
    /// The composer's machine menu is open.
    pub host_menu: bool,
    /// An empty thread being started over on another machine.
    pub moving: Option<host::Moving>,
    // Self-update (U6)
    /// Machines being handed the commander's build, and whether each has gone offline to restart
    /// since: back online, it is done, on the new build or rolled back to its own.
    pub updating: HashMap<MachineId, bool>,
    /// Machines installing a supported OpenCode, until they answer.
    pub installing: std::collections::HashSet<MachineId>,
}

/// The pairing dialog: which kind of device, and the link once the commander made one.
#[derive(Debug, Clone, PartialEq)]
pub struct Pair {
    view: dialogs::PairView,
    pub role: Role,
    // Fleet roles (F1)
    /// For a machine: which preset (thread satellite, build and simulator machine, custom).
    pub preset: usize,
    /// The roles the machine starts with, carried by the link.
    pub duties: Vec<ftll_protocol::fleet::Duty>,
    /// The request whose answer this dialog shows; any other is stale.
    pub request: Option<RequestId>,
    pub pairing: Option<Pairing>,
    pub error: Option<String>,
}

/// The "Connect to a commander" dialog.
#[derive(Debug, Default)]
pub struct Connect {
    pub link: TextEdit,
    /// The attempt running, when one is.
    pub busy: Option<u64>,
    pub mismatch: Option<(u64, ftll_client::app_update::Skew)>,
    pub error: Option<String>,
    // Keep the selection by key even if its announcement expires. A replacement
    // with the same name must not receive a request meant for the original.
    selected: Option<[u8; 32]>,
    hidden: bool,
    // Roles (O2)
    /// Commanders on this LAN, in the order they were found.
    pub nearby: Vec<ftll_client::Nearby>,
    /// Asking one of them to let this app in.
    pub asking: Option<Asking>,
}

// Roles (O2)
/// An ask under way, or the one that just failed.
#[derive(Debug, Clone)]
pub struct Asking {
    pub nearby: ftll_client::Nearby,
    /// The six words, once the commander said it holds this app as pending.
    pub words: Option<String>,
    /// The app clock when it asked.
    pub since: f64,
    /// Why it stopped: denied, timed out, unreachable.
    pub failed: Option<String>,
}

/// Roles (O2): an ask waits for someone on the commander, so the waiting line moves.
pub fn asking_live(s: &State) -> bool {
    s.machines
        .connect
        .as_ref()
        .filter(|c| !c.hidden)
        .and_then(|c| c.asking.as_ref())
        .is_some_and(|a| a.failed.is_none())
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Asked {
    Pair,
    Approve(DeviceId),
    Revoke(DeviceId),
    Rename(MachineId),
    // SSH bootstrap (P2)
    Ssh(String),
    Remirror(MachineId),
    // Self-update (U6)
    Update(MachineId),
    Opencode(MachineId),
}

/// The pending devices, the machines and the apps, as the screen lists them.
pub fn fleet(s: &State) -> Option<&Fleet> {
    s.store.fleet.as_ref()
}

/// The commander this app is a client of, when it isn't this machine's own (O2).
pub fn remote_commander(s: &State) -> Option<String> {
    s.machines.connector.as_ref().and_then(|c| c.remote())
}

/// The machine `id` as the fleet last said, if it knows it.
pub fn machine<'a>(s: &'a State, id: &MachineId) -> Option<&'a FleetMachine> {
    fleet(s)?.machine(id)
}

/// The name the app calls machine `id`.
pub fn name_of(s: &State, id: &MachineId) -> String {
    machine(s, id).map_or_else(|| id.to_string(), |m| m.machine.display_name().to_owned())
}

/// Whether machine `id` is known to be offline. Unknown machines are not: nothing says so.
pub fn is_offline(s: &State, id: &MachineId) -> bool {
    machine(s, id).is_some_and(|m| m.machine.status == MachineStatus::Offline)
}

/// The fleet's home machine: `ftll up`'s own satellite.
pub fn home(s: &State) -> Option<&MachineId> {
    fleet(s)?.home.as_ref()
}

/// How long ago `then` was, at `now`, in a few characters: "4 min", "2 h", "3 d".
pub fn ago(language: crate::theme::Language, now: i64, then: i64) -> String {
    let minutes = (now - then).max(0) / 60_000;
    match minutes {
        0 => language.tr("under a minute").into(),
        1..60 => format!("{minutes} min"),
        60..1_440 => format!("{} h", minutes / 60),
        _ => format!("{} d", minutes / 1_440),
    }
}

impl Machines {
    /// Motion (A1): whether `request` is an act the Machines screen waits on. Every one it asks
    /// is: pairing, approving or revoking a device, a rename, an SSH add, a remirror, an update.
    pub(crate) fn waits_on(&self, request: &RequestId) -> bool {
        self.asked.contains_key(request)
    }
}

impl State {
    // The screen

    /// Opens or closes a machine tile's Details.
    pub fn toggle_machine_details(&mut self, machine: &MachineId) {
        if !self.machines.details.remove(machine) {
            self.machines.details.insert(machine.clone());
        }
    }

    pub fn open_machines(&mut self) {
        self.machines.open = true;
        // Issues agents file (I1): one screen in the main column at a time.
        self.feedback.open = false;
        // Swarms on the rail (B1): one screen in the main column at a time.
        self.swarms.open = false;
        // Settings and providers: one screen in the main column at a time.
        self.sidebar.settings = false;
        self.machines.error = None;
        // Pull requests (N3)
        self.close_pulls();
    }

    pub fn close_machines(&mut self) {
        self.machines.open = false;
        self.machines.action = None;
    }

    pub fn toggle_machines(&mut self) {
        if self.machines.open {
            self.close_machines();
        } else {
            self.open_machines();
        }
    }

    pub(super) fn ask(&mut self, command: Command, asked: Asked) -> Option<RequestId> {
        let id = self.send(command)?;
        self.machines.asked.insert(id.clone(), asked);
        Some(id)
    }

    // Pairing

    /// Opens the pairing dialog and asks the commander for a link for a new machine.
    pub fn pair_machine(&mut self) {
        self.pair(Role::Satellite);
    }

    /// Asks for a link for a device in `role`, replacing any the dialog showed. A machine starts
    /// as a thread satellite.
    pub fn pair(&mut self, role: Role) {
        self.machines.pair = Some(Pair {
            view: dialogs::PairView::Link,
            role,
            preset: 0,
            duties: ftll_protocol::fleet::PRESETS[0].1.to_vec(),
            request: None,
            pairing: None,
            error: None,
        });
        self.ask_pair();
    }

    // Fleet roles (F1)
    /// The machine's preset: 0 a thread satellite, 1 a build and simulator machine, 2 custom
    /// (the roles as they are, each with a switch). A new link carries it.
    pub fn pair_preset(&mut self, preset: usize) {
        let Some(pair) = &mut self.machines.pair else {
            return;
        };
        pair.preset = preset.min(2);
        if let Some((_, duties)) = ftll_protocol::fleet::PRESETS.get(preset) {
            pair.duties = duties.to_vec();
        }
        self.ask_pair();
    }

    /// Custom: turns one role on or off for the machine being paired, with a new link.
    pub fn pair_duty(&mut self, duty: ftll_protocol::fleet::Duty) {
        let Some(pair) = &mut self.machines.pair else {
            return;
        };
        pair.preset = 2;
        match pair.duties.iter().position(|d| *d == duty) {
            Some(at) => {
                pair.duties.remove(at);
            }
            None => {
                pair.duties.push(duty);
                pair.duties.sort();
            }
        }
        self.ask_pair();
    }

    /// Asks the commander for a link for the dialog as it stands.
    fn ask_pair(&mut self) {
        let Some(pair) = &mut self.machines.pair else {
            return;
        };
        if pair.view == dialogs::PairView::Code {
            pair.view = dialogs::PairView::Link;
        }
        pair.pairing = None;
        pair.error = None;
        let role = pair.role;
        let fleet = (role == Role::Satellite).then(|| pair.duties.clone());
        let request = self.ask(
            Command::Machine(machine::Command::DevicePair {
                role,
                scopes: Vec::new(),
                ttl_secs: None,
                host: None,
                transport: None,
                fleet,
            }),
            Asked::Pair,
        );
        if let Some(pair) = &mut self.machines.pair {
            pair.request = request;
            if pair.request.is_none() {
                pair.error = self.notice.take();
            }
        }
    }

    pub fn close_pair(&mut self) {
        self.machines.pair = None;
    }

    // Approval

    /// Opens the comparison for pending device `device`.
    pub fn review(&mut self, device: DeviceId) {
        self.machines.approve = Some(device);
    }

    pub fn cancel_review(&mut self) {
        self.machines.approve = None;
    }

    /// Admits the device under review: its phrase matched.
    pub fn approve(&mut self) {
        let Some(device) = self.machines.approve.take() else {
            return;
        };
        self.ask(
            Command::Machine(machine::Command::DeviceApprove {
                device: device.clone(),
                scopes: None,
            }),
            Asked::Approve(device),
        );
    }

    // Revocation

    pub fn ask_revoke(&mut self, device: DeviceId) {
        self.machines.revoke = Some(device);
    }

    pub fn cancel_revoke(&mut self) {
        self.machines.revoke = None;
    }

    pub fn revoke(&mut self) {
        let Some(device) = self.machines.revoke.take() else {
            return;
        };
        self.ask(
            Command::Machine(machine::Command::DeviceRevoke {
                device: device.clone(),
            }),
            Asked::Revoke(device),
        );
    }

    // Answers

    pub(crate) fn machines_update(&mut self, update: &Update) {
        if let Update::Stream {
            item: ftll_protocol::StreamItem::Fleet(fleet),
            ..
        } = update
            && self.machines.action.as_ref().is_some_and(|a| !a.available(fleet))
        {
            self.machines.action = None;
        }
        let language = self.keys.remembered.language;
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let Some(asked) = self.machines.asked.remove(request) else {
            return;
        };
        let m = &mut self.machines;
        match (asked, outcome) {
            (Asked::Pair, outcome) => {
                // Only the dialog's own request: a closed or re-asked dialog drops the old answer.
                let Some(pair) = m.pair.as_mut().filter(|p| p.request.as_ref() == Some(request)) else {
                    return;
                };
                match outcome {
                    Ok(Reply::Pairing { pairing }) => pair.pairing = Some(pairing.clone()),
                    Ok(other) => {
                        pair.error = Some(localized!(
                            language,
                            "The construct answered {other:?}.",
                            "El constructo respondió {other:?}."
                        ))
                    }
                    Err(error) => pair.error = Some(error.message.clone()),
                }
            }
            (Asked::Approve(_) | Asked::Revoke(_), Ok(_)) => m.error = None,
            (Asked::Approve(device), Err(error)) => {
                m.error = Some(localized!(
                    language,
                    "Could not approve {device}: {}",
                    "No se pudo autorizar {device}: {}",
                    error.message
                ));
            }
            (Asked::Revoke(device), Err(error)) => {
                m.error = Some(localized!(
                    language,
                    "Could not revoke {device}: {}",
                    "No se pudo revocar {device}: {}",
                    error.message
                ));
            }
            // SSH bootstrap (P2): the steps come in the fleet; only a refusal comes here.
            (Asked::Ssh(_), Ok(_)) => {}
            (Asked::Ssh(target), Err(error)) => self.ssh_refused(&target, error.message.clone()),
            (Asked::Rename(_) | Asked::Remirror(_), Ok(_)) => m.error = None,
            (Asked::Remirror(id), Err(error)) => {
                m.error = Some(localized!(
                    language,
                    "Could not mirror {id} again: {}",
                    "No se pudo volver a sincronizar {id}: {}",
                    error.message
                ));
            }
            (Asked::Rename(id), Err(error)) => {
                m.error = Some(localized!(
                    language,
                    "Could not rename {id}: {}",
                    "No se pudo cambiar el nombre de {id}: {}",
                    error.message
                ));
            }
            // Self-update (U6): accepted, it shows as updating until it announces the new build.
            (Asked::Update(_), Ok(_)) => m.error = None,
            (Asked::Opencode(id), Ok(_)) => {
                m.installing.remove(&id);
                m.error = None;
            }
            (Asked::Opencode(id), Err(error)) => {
                m.installing.remove(&id);
                m.error = Some(localized!(
                    language,
                    "Could not install OpenCode on {id}: {}",
                    "No se pudo instalar OpenCode en {id}: {}",
                    error.message
                ));
            }
            (Asked::Update(id), Err(error)) => {
                m.updating.remove(&id);
                m.error = Some(localized!(
                    language,
                    "Could not update {id}: {}",
                    "No se pudo actualizar {id}: {}",
                    error.message
                ));
            }
        }
    }

    // Connecting to a commander

    pub fn open_connect(&mut self) {
        if let Some(connect) = &mut self.machines.connect {
            if !connect.hidden {
                return;
            }
            connect.hidden = false;
        } else {
            self.machines.connect = Some(Connect {
                link: TextEdit::default().secure(),
                ..Default::default()
            });
        }
        // Roles (O2): commanders on this LAN, while the dialog is open.
        if let Some(connector) = &self.machines.connector {
            connector.browse(true);
        }
    }

    pub fn close_connect(&mut self) {
        if let Some(connect) = self.machines.connect.take()
            && let Some(connector) = &self.machines.connector
        {
            if !connect.hidden {
                connector.browse(false);
            }
            if connect.asking.is_some() {
                connector.stop_ask();
            }
        }
    }

    // Roles (O2)

    /// A commander found on this LAN, or one gone.
    pub fn nearby_seen(&mut self, seen: ftll_client::Seen) {
        let Some(connect) = &mut self.machines.connect else {
            return;
        };
        if connect.hidden {
            return;
        }
        match seen {
            ftll_client::Seen::Found(nearby) => {
                connect.selected.get_or_insert(*nearby.id.as_bytes());
                let full = connect.nearby.len() >= ftll_client::nearby::MAX_FOUND;
                match connect.nearby.iter_mut().find(|n| n.id == nearby.id) {
                    Some(known) => *known = nearby,
                    None if !full => connect.nearby.push(nearby),
                    None => {}
                }
            }
            ftll_client::Seen::Gone(id) => connect.nearby.retain(|n| n.id != id),
        }
    }

    /// Asks the `index`th commander on the LAN to let this app in.
    pub fn ask_nearby(&mut self, index: usize) {
        let nearby = self
            .machines
            .connect
            .as_ref()
            .and_then(|c| c.nearby.get(index).cloned());
        if let Some(nearby) = nearby {
            self.ask_to_join(nearby);
        }
    }

    /// Asks the commander that refused or timed out again.
    pub fn ask_again(&mut self) {
        let nearby = self
            .machines
            .connect
            .as_ref()
            .and_then(|c| c.asking.as_ref())
            .map(|a| a.nearby.clone());
        if let Some(nearby) = nearby {
            self.ask_to_join(nearby);
        }
    }

    fn ask_to_join(&mut self, nearby: ftll_client::Nearby) {
        let since = self.onboarding.now;
        let connector = self.machines.connector.clone();
        let (Some(connect), Some(connector)) = (&mut self.machines.connect, connector) else {
            return;
        };
        if connect.busy.is_some() || connect.mismatch.is_some() {
            return;
        }
        self.machines.connect_attempt += 1;
        connect.busy = Some(self.machines.connect_attempt);
        connect.error = None;
        connect.asking = Some(Asking {
            nearby: nearby.clone(),
            words: None,
            since,
            failed: None,
        });
        connector.ask(nearby, self.machines.connect_attempt);
    }

    /// The six words for ask `attempt`, to compare with the commander's.
    pub fn asked_phrase(&mut self, attempt: u64, phrase: String) {
        if let Some(connect) = self.machines.connect.as_mut().filter(|c| c.busy == Some(attempt))
            && let Some(asking) = &mut connect.asking
        {
            asking.words = Some(phrase);
        }
    }

    /// Stops waiting for the commander to approve this app.
    pub fn stop_asking(&mut self) {
        let Some(connect) = &mut self.machines.connect else {
            return;
        };
        if connect.asking.take().is_some() {
            connect.busy = None;
            if let Some(connector) = &self.machines.connector {
                connector.stop_ask();
            }
        }
    }

    /// Pairs with the commander the pasted link names. The link is checked here first, so a
    /// typo says so at once.
    pub fn connect(&mut self) {
        let language = self.keys.remembered.language;
        let connector = self.machines.connector.clone();
        let Some(connect) = &mut self.machines.connect else {
            return;
        };
        if connect.busy.is_some() || connect.mismatch.is_some() {
            return;
        }
        let link = connect.link.text.trim().to_owned();
        if let Err(error) = ftll_client::remote::check(&link) {
            connect.error = Some(error);
            return;
        }
        let Some(connector) = connector else {
            connect.error = Some(
                language
                    .tr("This app can't reach another construct from here.")
                    .into(),
            );
            return;
        };
        self.machines.connect_attempt += 1;
        connect.busy = Some(self.machines.connect_attempt);
        connect.error = None;
        connector.join(link, self.machines.connect_attempt);
    }

    /// What became of join `attempt`: `Ok` with the commander's name once linked.
    pub fn joined(&mut self, attempt: u64, outcome: Result<String, ftll_client::remote::JoinError>) {
        use ftll_client::remote::JoinError;
        let Some(connect) = self.machines.connect.as_mut().filter(|c| c.busy == Some(attempt)) else {
            return;
        };
        connect.busy = None;
        match outcome {
            Err(JoinError::Version(skew)) => {
                if connect.hidden {
                    self.notice = Some(localized!(
                        self.keys.remembered.language,
                        "An update is needed to join. Open Machines to review it.",
                        "Se necesita una actualización para conectarte. Revísala en Equipos."
                    ));
                }
                connect.asking = None;
                connect.mismatch = Some((attempt, skew));
            }
            // Roles (O2): a failed ask stays on its page, saying why, with Ask again.
            Err(JoinError::Message(error)) if connect.asking.is_some() => {
                if let Some(asking) = &mut connect.asking {
                    if connect.hidden {
                        let name = &asking.nearby.name;
                        self.notice = Some(localized!(
                            self.keys.remembered.language,
                            "Couldn’t join {name}. Review the request in Machines.",
                            "No se pudo conectar a {name}. Revisa la solicitud en Equipos."
                        ));
                    }
                    asking.failed = Some(error);
                }
            }
            Ok(commander) => {
                self.close_connect();
                if self.onboarding_linked(&commander) {
                    return;
                }
                self.notice = Some(localized!(
                    self,
                    "Connected to your construct on {commander}.",
                    "Conectado a tu constructo en {commander}."
                ));
            }
            Err(JoinError::Message(error)) => connect.error = Some(error),
        }
    }

    /// Back to this machine's commander.
    pub fn go_local(&mut self) {
        if let Some(connector) = self.machines.connector.clone() {
            connector.go_local();
        }
        self.close_connect();
    }
}
