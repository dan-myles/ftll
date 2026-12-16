//! Named swarms: a project's other long-lived orchestrators (COMMANDER's captains, unit H7), as
//! the app shows them. The user's word is swarm; no copy here says captain or crew.
//!
//! - Each one not archived is a row in the sidebar's Swarms section, under the project swarms,
//!   filled from `subscribe_hub` ([`ftll_protocol::hub::Hubs::captains`]).
//! - Pressing it opens its page on the swarm page's frame ([`view`]): the overview (its goal, its
//!   threads, its wakes, where it runs) beside its chat, with its Board and
//!   Drive as tabs over the chat.
//! - The create sheet ([`create`]) makes one, or makes a thread one (promote), from a project's
//!   or a thread's menu.
//!
//! Every change is a `captain.*` command; what changed comes back on the stream.

pub mod create;
pub(crate) mod directory;
pub mod drive;
mod form;
mod repositories;
pub mod scenes;
// Batches (H10)
pub mod swarm;
pub mod view;

#[cfg(test)]
mod tests;

use ftll_client::Update;
use ftll_protocol::captain::{self as wire, Captain, CaptainId};
use ftll_protocol::hub::{AlertKind, HubState};
use ftll_protocol::{Command, ProjectId, ThreadId, ThreadStatus};

use crate::app::State;
use crate::sidebar::orchestrators::Orchestrator;
use crate::theme::Status;

/// The tab over a named swarm's chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Tab {
    #[default]
    Chat,
    Board,
    Drive,
}

/// What named swarms hold between frames.
#[derive(Debug, Default)]
pub struct CaptainsUi {
    /// The named swarm whose page shows (with `hub.open` set to its project).
    pub open: Option<CaptainId>,
    pub tab: Tab,
    /// The create sheet, while it shows.
    pub create: Option<create::Create>,
    pub drive: drive::DriveUi,
    repositories: Option<repositories::Edit>,
    /// Delete was pressed once on the open page: the next press deletes.
    pub confirm_delete: bool,
    /// A swarm just made, whose page opens once the stream has it.
    pub pending: Option<CaptainId>,
}

impl State {
    /// The named swarm `id`, as the commander last said.
    pub fn captain(&self, id: &CaptainId) -> Option<&Captain> {
        self.store.hubs.captain(id)
    }

    /// The named swarm whose page shows, if one does.
    pub fn open_captain_page(&self) -> Option<&Captain> {
        self.hub.open.as_ref()?;
        self.captain(self.hub.captains.open.as_ref()?)
    }

    /// Opens named swarm `id`'s page, its chat beside its overview.
    pub fn open_captain(&mut self, id: CaptainId) {
        let Some(captain) = self.captain(&id).cloned() else {
            return;
        };
        let same = self.hub.captains.open.as_ref() == Some(&id);
        self.open_hub(captain.project.clone());
        if !same {
            self.hub.captains.repositories = None;
            self.hub.captains.tab = Tab::Chat;
            self.hub.captains.drive = drive::DriveUi::default();
        }
        self.hub.captains.confirm_delete = false;
        match &captain.thread {
            Some(thread) => self.select(thread.clone()),
            None => self.deselect(),
        }
        // Selecting closes the swarm page; it opens again on the named swarm.
        self.hub.open = Some(captain.project.clone());
        self.hub.captains.open = Some(id);
        self.show_board(false);
        self.hub.memory.open = false;
    }

    /// Switches the tab over the open named swarm's chat.
    pub fn captain_tab(&mut self, tab: Tab) {
        let Some(captain) = self.open_captain_page().cloned() else {
            return;
        };
        let label = captain.label();
        self.hub.captains.tab = tab;
        self.hub.captains.confirm_delete = false;
        // The swarm's label selects its tasks on the project Board.
        if tab == Tab::Board {
            self.board_opened(&captain.project);
            self.hub.board.labels = vec![label];
            self.hub.board.offset = 0;
            self.show_board(true);
        } else {
            self.hub.board.labels.retain(|l| *l != label);
            self.show_board(false);
        }
        if tab == Tab::Drive {
            self.drive_open(captain.id.clone());
        }
    }

    fn captain_send(&mut self, command: wire::Command) -> bool {
        self.send(Command::Captain(command)).is_some()
    }

    pub fn wake_captain(&mut self, captain: CaptainId) {
        self.captain_send(wire::Command::Wake { captain });
    }

    pub fn resume_captain(&mut self, captain: CaptainId) {
        self.captain_send(wire::Command::Reset { captain });
    }

    /// Archives it: its loop stops and its row goes, until it is restored from its project's menu.
    pub fn archive_captain(&mut self, captain: CaptainId) {
        if self.captain_send(wire::Command::Archive {
            captain: captain.clone(),
        }) {
            self.leave_captain(&captain);
        }
    }

    pub fn restore_captain(&mut self, captain: CaptainId) {
        if self.captain_send(wire::Command::Restore {
            captain: captain.clone(),
        }) {
            self.open_captain(captain);
        }
    }

    /// Makes it an ordinary thread again: its chat stays, in Threads.
    pub fn demote_captain(&mut self, captain: CaptainId) {
        if self.captain_send(wire::Command::Demote {
            captain: captain.clone(),
        }) {
            self.leave_captain(&captain);
        }
    }

    /// Deletes it, after a second press: its Drive and its own chat go; its agents' threads stay.
    pub fn delete_captain(&mut self, captain: CaptainId) {
        if !self.hub.captains.confirm_delete {
            self.hub.captains.confirm_delete = true;
            return;
        }
        self.hub.captains.confirm_delete = false;
        if self.captain_send(wire::Command::Delete {
            captain: captain.clone(),
        }) {
            self.leave_captain(&captain);
        }
    }

    /// Adds `thread` to named swarm `captain`'s threads, or releases it.
    pub fn captain_thread(&mut self, captain: CaptainId, thread: ThreadId, add: bool) {
        self.captain_send(if add {
            wire::Command::CrewAdd { captain, thread }
        } else {
            wire::Command::CrewRelease { captain, thread }
        });
    }

    /// Leaves `captain`'s page if it shows.
    fn leave_captain(&mut self, captain: &CaptainId) {
        if self.hub.captains.open.as_ref() == Some(captain) && self.hub.open.is_some() {
            self.hub.open = None;
            self.hub.captains.open = None;
            self.show_board(false);
            self.deselect();
        }
    }

    /// The named swarm `thread` runs, if it runs one.
    pub fn captain_of_thread(&self, thread: &ThreadId) -> Option<&Captain> {
        self.store.hubs.captain_of(thread)
    }

    /// The named swarm whose threads `thread` is one of, if any.
    pub fn captain_with(&self, thread: &ThreadId) -> Option<&Captain> {
        self.store
            .hubs
            .captains
            .iter()
            .find(|c| c.crew.iter().any(|w| &w.thread == thread))
    }

    /// Called from [`State::hub_sync`]: named swarms' rows after the project swarms', their own
    /// chats hidden from Threads, and an open page kept on its current chat.
    pub(crate) fn captains_sync(&mut self) {
        let rows: Vec<Orchestrator> = self
            .store
            .hubs
            .captains
            .iter()
            .filter(|c| !c.archived)
            .map(|c| orchestrator(self, c))
            .collect();
        self.orchestrators.extend(rows);
        let chats: Vec<ThreadId> = self
            .store
            .hubs
            .captains
            .iter()
            .flat_map(|c| c.sessions.iter().chain(c.thread.iter()).cloned())
            .collect();
        self.sidebar.hidden.extend(chats);
        self.drive_sync();
        self.captains_open_pending();
        let Some(id) = self.hub.captains.open.clone() else {
            return;
        };
        if self.hub.open.is_none() {
            return;
        }
        match self.captain(&id).map(|c| (c.archived, c.thread.clone())) {
            // Gone, or archived elsewhere: the page closes.
            None | Some((true, _)) => self.leave_captain(&id),
            Some((false, Some(thread))) if self.selected.as_ref() != Some(&thread) => {
                let project = self.hub.open.clone();
                self.select(thread);
                self.hub.open = project;
                self.hub.captains.open = Some(id);
            }
            _ => {}
        }
    }

    /// Answers to the Drive's reads and saves, and the create sheet's.
    pub(crate) fn captains_update(&mut self, update: &Update) {
        self.repositories_update(update);
        self.drive_update(update);
        self.create_update(update);
        // Batches (H10)
        self.batches_update(update);
    }
}

/// Its threads waiting on you (an approval or a question).
pub fn waiting(captain: &Captain) -> usize {
    captain
        .crew
        .iter()
        .filter(|w| matches!(w.status, ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput))
        .count()
}

/// Its state in one mark and word, as its row, its page and the top bar show it. Amber only for
/// what waits on you.
pub fn display(captain: &Captain) -> (Status, &'static str) {
    let stopped = captain.alert.as_ref().filter(|alert| alert.kind.stops());
    match (captain.state, stopped) {
        (HubState::Off, _) => (Status::Offline, "Archived"),
        (_, Some(alert)) if alert.kind == AlertKind::Failures => (Status::Waiting, "Stopped, waiting on you"),
        (_, Some(_)) | (HubState::Waiting, None) => (Status::Waiting, "Paused"),
        _ if waiting(captain) > 0 => (Status::Waiting, "Waiting on you"),
        (HubState::Working, None) => (Status::Running, "Working"),
        (HubState::Starting, None) => (Status::Idle, "Starting"),
        (HubState::Idle, None) => (Status::Idle, "Idle"),
    }
}

/// The sidebar row key of a named swarm.
pub fn row_id(id: &CaptainId) -> String {
    format!("named-{id}")
}

fn orchestrator(_: &State, captain: &Captain) -> Orchestrator {
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let (status, _) = display(captain);
    Orchestrator {
        id: row_id(&captain.id),
        name: captain.name.clone(),
        goal: captain.settings.goal.clone().unwrap_or_default(),
        agents: count(captain.crew.len()),
        waiting: count(waiting(captain)),
        paused: captain.alert.as_ref().is_some_and(|alert| alert.kind.stops()),
        running: status == Status::Running,
        captain: Some(captain.id.clone()),
        // Hub finish (H11)
        unread: 0,
    }
}

/// Archived named swarms of `project`, for its menu's Restore entries.
pub fn archived(s: &State, project: &ProjectId) -> Vec<(CaptainId, String)> {
    s.store
        .hubs
        .captains
        .iter()
        .filter(|c| c.archived && &c.project == project)
        .map(|c| (c.id.clone(), c.name.clone()))
        .collect()
}
