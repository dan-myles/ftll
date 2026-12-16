//! Swarms in the one action registry (`crate::keys::actions`): starting a project's swarm,
//! opening it, and waking, resuming, stopping or dreaming on the open one, in ⌘K, the app menu and the
//! keybindings. The project they act on is [`State::swarm_project`]: the project a menu asked
//! for, else the open swarm's, else the open thread's.

use ftll_protocol::ProjectId;
use rune::Tx;

use crate::app::State;
use crate::keys::actions::{Action, Group};

/// Its actions' ids, stable for the keybindings file.
pub const START: &str = "swarm.start";
pub const OPEN: &str = "swarm.open";
pub const BOARD: &str = "swarm.board";
pub const WAKE: &str = "swarm.wake";
pub const RESUME: &str = "swarm.resume";
pub const STOP: &str = "swarm.stop";
// Dreaming (H8)
pub const DREAM: &str = "swarm.dream";
// Batches (H10)
pub const BATCH: &str = "swarm.batch";

fn on_project(s: &mut State, f: fn(&mut State, ProjectId)) {
    if let Some(project) = s.swarm_project() {
        f(s, project);
    }
}

/// The swarm slice of [`crate::keys::actions::AREAS`].
pub const SWARMS: &[Action] = &[
    Action {
        id: START,
        title: "Start a swarm for this project",
        group: Group::Swarms,
        keys: &[],
        when: Some("connected && swarmStartable"),
        palette: true,
        run: |s, _| on_project(s, State::start_swarm),
    },
    Action {
        id: OPEN,
        title: "Open this project's swarm",
        group: Group::Swarms,
        keys: &[],
        when: Some("swarmOn && !swarmOpen"),
        palette: true,
        run: |s, _| on_project(s, State::open_hub),
    },
    Action {
        id: BOARD,
        title: "Open swarm Board",
        group: Group::Swarms,
        keys: &[],
        when: Some("swarmOpen && !settingsOpen"),
        palette: true,
        run: |s, _| s.open_swarm_board(),
    },
    Action {
        id: WAKE,
        title: "Wake the swarm",
        group: Group::Swarms,
        keys: &[],
        when: Some("swarmOpen && swarmOn && !swarmPaused"),
        palette: true,
        run: |s, _| on_project(s, State::wake_swarm),
    },
    Action {
        id: RESUME,
        title: "Resume the swarm",
        group: Group::Swarms,
        keys: &[],
        when: Some("swarmOpen && swarmPaused"),
        palette: true,
        run: |s, _| on_project(s, State::resume_swarm),
    },
    Action {
        id: STOP,
        title: "Stop the swarm",
        group: Group::Swarms,
        keys: &[],
        when: Some("swarmOpen && swarmOn"),
        palette: true,
        run: |s, _| on_project(s, State::stop_swarm),
    },
    // Dreaming (H8): the commander refuses it while a dream runs, and the Memory tab says so.
    Action {
        id: DREAM,
        title: "Dream now",
        group: Group::Swarms,
        keys: &[],
        when: Some("swarmOpen && swarmOn"),
        palette: true,
        run: |s, _| on_project(s, State::dream_now),
    },
    // Batches (H10): the sheet, on the open swarm's, else the first there is.
    Action {
        id: BATCH,
        title: "Start a batch",
        group: Group::Swarms,
        keys: &[],
        when: Some("connected && batchStartable"),
        palette: true,
        run: |s, _| s.start_batch(None),
    },
];

/// What the `swarm*` when-names say now.
#[derive(Debug, Clone, Copy, Default)]
pub struct Facts {
    /// A swarm's page shows.
    pub open: bool,
    /// The project in question has its swarm on.
    pub on: bool,
    /// Its swarm is paused or stopped, waiting for you to resume it.
    pub paused: bool,
    /// It has no swarm on and could start one: the app talks to a commander.
    pub startable: bool,
}

impl State {
    /// The Board tab and its palette action share the same filters and close the same panes.
    pub(crate) fn open_swarm_board(&mut self) {
        self.close_batch();
        if self.open_captain_page().is_some() {
            self.captain_tab(crate::captains::Tab::Board);
        } else {
            self.close_artifacts();
            self.show_threads(false);
            self.show_board(true);
        }
    }

    /// The project a swarm action acts on: the one a menu asked for, else the open swarm's, else
    /// the open thread's.
    pub fn swarm_project(&self) -> Option<ProjectId> {
        self.hub
            .target
            .clone()
            .or_else(|| self.hub.open.clone())
            .or_else(|| {
                let thread = self.selected.as_ref()?;
                self.store.shell.thread(thread).map(|t| t.project.clone())
            })
    }

    /// What the `swarm*` when-names say now.
    pub fn swarm_facts(&self) -> Facts {
        let project = self.swarm_project();
        let hub = project
            .as_ref()
            .and_then(|p| self.hub_of(p))
            .filter(|h| h.enabled);
        Facts {
            open: self.hub.open.is_some() && !self.machines.open,
            on: hub.is_some(),
            paused: hub.is_some_and(|h| h.paused || h.alert.as_ref().is_some_and(|a| a.kind.stops())),
            startable: hub.is_none() && project.is_some() && self.store.fleet.is_some(),
        }
    }

    /// Runs swarm action `id` for `project`, as a menu of that project does: the same action ⌘K
    /// runs, with the same `when`.
    pub(crate) fn run_swarm_action(&mut self, project: ProjectId, id: &str, tx: &mut Tx) {
        self.hub.target = Some(project);
        if let Some(index) = crate::keys::find(id) {
            self.run_action(index, tx);
        }
        self.hub.target = None;
    }
}
