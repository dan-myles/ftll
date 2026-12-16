//! Swarms on the rail (B1): every swarm across repos, and how to start one, a screen of their own.
//! The user (2026-12-15, on a client Mac): "are swarms not on my build right now? how to make
//! one?". They lived only in a project's menu and on a swarm's own page.
//!
//! - **The rail** has a Swarms entry beside Issues.
//! - **The screen** ([`view::view`]) lists every swarm (each repo's own and the named ones, as the
//!   sidebar has them in `State::orchestrators`) with its running batches under it, and offers New
//!   swarm and Start a batch. With none, it says in a line each what a swarm and a batch are; with
//!   no repo yet, it offers to add one instead of a dead end.
//! - **New swarm** opens the named-swarm sheet with a choice of repo (`captains::create`);
//!   **Start a batch** opens the batch sheet, which picks its swarm (`captains::swarm::start`).
//!
//! Everything here reads the commander's hub stream and sends its commands, so a client Mac works
//! as the commander's own machine does. Words are K2's (C1): "swarm" for both kinds, "batch" for
//! one fan-out, and "Commander" for the one you talk to.

pub mod scenes;
#[cfg(test)]
mod tests;
pub mod view;

use ftll_protocol::swarm::{Batch, BatchState, Owner};

use crate::app::State;
use crate::sidebar::orchestrators::Orchestrator;

/// What the Swarms screen holds between frames.
#[derive(Debug, Default)]
pub struct SwarmsUi {
    /// The screen takes the main column.
    pub open: bool,
    filter: Filter,
    pub(crate) named: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Filter {
    #[default]
    All,
    Active,
    Paused,
    Finished,
}

impl State {
    /// Shows the Swarms screen: one screen in the main column at a time.
    pub fn open_swarms(&mut self) {
        self.swarms.open = true;
        self.swarms.filter = Filter::All;
        self.swarms.named = false;
        self.machines.open = false;
        self.feedback.open = false;
        self.sidebar.settings = false;
        self.hub.open = None;
        self.hub.captains.open = None;
        self.close_pulls();
    }

    pub fn close_swarms(&mut self) {
        self.swarms.open = false;
    }

    pub fn toggle_swarms(&mut self) {
        if self.swarms.open {
            self.close_swarms();
        } else {
            self.open_swarms();
        }
    }

    /// Opens `swarm`'s page from the Swarms screen.
    pub fn open_swarm_from_list(&mut self, swarm: &Orchestrator) {
        self.swarms.open = false;
        swarm.open(self);
        if swarm.captain.is_none() {
            self.show_project_overview();
        }
    }

    /// Leave the request in the composer for the user to finish.
    pub fn ask_commander_for_swarm(&mut self) -> bool {
        self.open_commander(true);
        self.chief_selected()
    }
}

fn belongs(swarm: &Orchestrator, batch: &Batch) -> bool {
    match (&swarm.captain, &batch.owner) {
        (Some(id), Owner::Named { captain }) => id == captain,
        (None, Owner::Project) => batch.project.as_str() == swarm.id,
        _ => false,
    }
}

/// `swarm`'s batches still running, newest first.
pub fn running<'a>(s: &'a State, swarm: &Orchestrator) -> Vec<&'a Batch> {
    let mut batches: Vec<&Batch> = s
        .store
        .hubs
        .batches
        .iter()
        .filter(|b| b.state == BatchState::Running)
        .filter(|b| belongs(swarm, b))
        .collect();
    batches.sort_by_key(|b| std::cmp::Reverse(b.created_at));
    batches
}

/// The repo a swarm works in, by name.
pub fn repo_of(s: &State, swarm: &Orchestrator) -> String {
    let project = match &swarm.captain {
        Some(captain) => s.captain(captain).map(|c| c.project.as_str().to_owned()),
        None => Some(swarm.id.clone()),
    };
    project
        .and_then(|id| s.store.shell.projects.iter().find(|p| p.id.as_str() == id))
        .map(|p| p.name.clone())
        .unwrap_or_default()
}
