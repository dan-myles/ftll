//! Placement: logical projects, which machine runs what, and filling in what a client sees.
//!
//! - **Logical projects.** A project is one id across the fleet: each satellite holding a folder
//!   of it has a project of that id in its log (the first made it; the rest were attached with
//!   `project.attach`). The commander's view merges them: the earliest-made copy gives the name
//!   and sidebar state, and every copy adds a [`Checkout`].
//! - **Where things run.** A thread runs on the machine whose log holds it. A new thread goes
//!   where [`Place`] says, defaulting to the home satellite. Commands that make something new
//!   with nothing to go by go to the home satellite.
//! - **Decoration.** Threads gain their [`Thread::machine`] and projects their checkouts in
//!   everything the commander serves. The mirrors themselves stay byte for byte the satellites'.

use std::collections::HashMap;

use ftll_protocol::fleet::Roles;
use ftll_protocol::placement::{Checkout, Place};
use ftll_protocol::{ErrorCode, Event, LogId, MachineId, Project, ProjectId, RpcError, Thread, ThreadId};

use crate::Result;
use crate::core::Core;

/// One machine's copy of a logical project.
#[derive(Debug, Clone)]
pub struct Held {
    pub machine: MachineId,
    pub log: LogId,
    pub project: Project,
    pub online: bool,
    pub running: u32,
    pub running_threads: u32,
}

fn not_found(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::NotFound, message)
}

fn bad_request(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, message)
}

/// Folds `project` from `machine` into `merged`: the earliest-made copy names it.
fn merge(merged: &mut Project, project: Project, machine: MachineId) {
    let checkout = Checkout {
        machine,
        path: project.path.clone(),
    };
    if project.created_at < merged.created_at {
        let checkouts = std::mem::take(&mut merged.checkouts);
        *merged = project;
        merged.checkouts = checkouts;
    }
    merged.checkouts.push(checkout);
    merged.checkouts.sort();
    merged.checkouts.dedup();
}

fn first(project: Project, machine: MachineId) -> Project {
    let checkout = Checkout {
        machine,
        path: project.path.clone(),
    };
    Project {
        checkouts: vec![checkout],
        ..project
    }
}

/// Why a machine takes no new thread now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Closed {
    /// Draining: what runs there finishes, nothing new starts.
    Draining,
    /// Runs threads is off: a build and simulator machine.
    NoThreads,
    /// Every thread slot is in use.
    Full,
}

/// Whether a machine with `roles`, running `running_threads` threads, takes a new one. Every
/// path that places a thread asks this, so a role, a drain or a slot limit holds for all of them.
pub(crate) fn takes_thread(roles: &Roles, running_threads: u32) -> std::result::Result<(), Closed> {
    if roles.cordon {
        Err(Closed::Draining)
    } else if !roles.threads {
        Err(Closed::NoThreads)
    } else if roles.full(running_threads) {
        Err(Closed::Full)
    } else {
        Ok(())
    }
}

impl Core {
    /// The machine that runs `ftll up`'s commander beside it, which new things go to by default.
    pub fn set_home(&mut self, home: Option<MachineId>) {
        self.home = home;
    }

    pub fn home(&self) -> Option<&MachineId> {
        self.home.as_ref()
    }

    /// The machine whose mirror `log` is.
    pub fn machine_of(&self, log: &LogId) -> Option<&MachineId> {
        self.mirrors.get(log).map(|mirror| &mirror.machine)
    }

    /// Whether `log` is its machine's log now, not one the machine had before it was wiped.
    fn is_current_log(&self, log: &LogId) -> bool {
        self.machine_of(log)
            .and_then(|machine| self.registry.get(machine))
            .is_some_and(|known| &known.log == log)
    }

    /// Every project on every mirror, merged by id, with its checkouts.
    pub fn projects(&self) -> Result<Vec<Project>> {
        let mut merged: Vec<Project> = Vec::new();
        let mut at: HashMap<ProjectId, usize> = HashMap::new();
        for mirror in self.mirrors.values() {
            for project in mirror.store()?.projects()? {
                match at.get(&project.id) {
                    Some(&index) => merge(&mut merged[index], project, mirror.machine.clone()),
                    None => {
                        at.insert(project.id.clone(), merged.len());
                        merged.push(first(project, mirror.machine.clone()));
                    }
                }
            }
        }
        Ok(merged)
    }

    /// One logical project, merged, if any mirror holds it.
    pub fn project(&self, id: &ProjectId) -> Result<Option<Project>> {
        let mut merged: Option<Project> = None;
        for mirror in self.mirrors.values() {
            if let Some(project) = mirror.store()?.project(id)? {
                match &mut merged {
                    Some(merged) => merge(merged, project, mirror.machine.clone()),
                    None => merged = Some(first(project, mirror.machine.clone())),
                }
            }
        }
        Ok(merged)
    }

    /// The machines holding a checkout of `project` now, home first, then by id.
    pub fn checkouts(&self, project: &ProjectId) -> Result<Vec<Held>> {
        let mut held = Vec::new();
        for (log, mirror) in &self.mirrors {
            if !self.is_current_log(log) {
                continue;
            }
            if let Some(found) = mirror.store()?.project(project)? {
                let known = self.registry.get(&mirror.machine);
                held.push(Held {
                    machine: mirror.machine.clone(),
                    log: log.clone(),
                    project: found,
                    online: known.is_some_and(|m| m.status == ftll_protocol::machine::MachineStatus::Online),
                    running_threads: known.and_then(|m| m.load).map_or(0, |load| load.running_threads),
                    running: known.and_then(|m| m.load).map_or(0, |load| load.running_runs),
                });
            }
        }
        let home = self.home.clone();
        held.sort_by(|a, b| {
            (Some(&b.machine) == home.as_ref())
                .cmp(&(Some(&a.machine) == home.as_ref()))
                .then_with(|| a.machine.cmp(&b.machine))
        });
        Ok(held)
    }

    /// The machine a command about `thread` goes to.
    pub fn thread_machine(&self, thread: &ThreadId) -> Result<MachineId, RpcError> {
        let log = self
            .thread_log(thread)
            .ok_or_else(|| not_found(format!("no such thread {thread}")))?;
        let machine = self
            .machine_of(log)
            .cloned()
            .ok_or_else(|| not_found(format!("no machine holds thread {thread}")))?;
        if !self.is_current_log(log) {
            return Err(not_found(format!(
                "thread {thread} was on {machine} before its data was wiped; it can be read, not changed"
            )));
        }
        Ok(machine)
    }

    /// Only a machine with every checkout can run a grouped thread.
    pub(crate) fn together(&self, members: &[ftll_protocol::git::Repository]) -> Result<Vec<Held>> {
        let mut held = Vec::new();
        for (i, member) in members.iter().enumerate() {
            let copies = self.checkouts(&member.project)?;
            if i == 0 {
                held = copies;
            } else {
                held.retain(|h| copies.iter().any(|c| c.machine == h.machine));
            }
            if held.is_empty() {
                break;
            }
        }
        Ok(held)
    }

    /// Where a new thread of `project` runs.
    pub fn place(&self, project: &ProjectId, on: &Place) -> Result<MachineId, RpcError> {
        self.place_with_layout(project, on, true)
    }

    /// Where a thread the construct starts on its own goes: the machine its owner pinned, else
    /// wherever [`Place::Auto`] puts a thread of `project`.
    pub fn place_pinned(
        &self,
        project: &ProjectId,
        pinned: Option<&MachineId>,
    ) -> Result<MachineId, RpcError> {
        let on = match pinned {
            Some(machine) => Place::Machine {
                machine: machine.clone(),
            },
            None => Place::Auto,
        };
        self.place(project, &on)
    }

    /// A batch item has exactly one repository. It can run on a host that lacks the
    /// other members of the layout used for interactive threads.
    pub(crate) fn place_with_layout(
        &self,
        project: &ProjectId,
        on: &Place,
        use_layout: bool,
    ) -> Result<MachineId, RpcError> {
        let internal = |e: crate::Error| RpcError::new(ErrorCode::Internal, e.to_string());
        let settings = crate::settings::store::load(self.conn()).map_err(internal)?;
        let layout = if use_layout {
            crate::settings::layout(&settings, project)?
        } else {
            Vec::new()
        };
        let held = if layout.is_empty() {
            self.checkouts(project).map_err(internal)?
        } else {
            self.together(&layout).map_err(internal)?
        };
        if held.is_empty() {
            return Err(not_found(format!("no machine holds project {project}")));
        }
        // Repos, not folders (G1): a folder that isn't a git repository takes no new thread until
        // it is made one. The Commander's scratch projects are its own.
        if let Some(found) = held
            .iter()
            .find(|h| h.project.git == Some(false) && !h.project.sidebar.scratch)
        {
            return Err(bad_request(format!(
                "{} isn't a git repo. Make it a repo, or remove it from FTLL.",
                found.project.name
            )));
        }
        let takes = |h: &Held| {
            takes_thread(
                &ftll_protocol::fleet::roles(&settings, &h.machine),
                h.running_threads,
            )
        };
        let name = |machine: &MachineId| {
            self.registry
                .get(machine)
                .map_or_else(|| machine.to_string(), |m| m.name.clone())
        };
        match on {
            Place::Machine { machine } => {
                let found = held.iter().find(|h| &h.machine == machine).ok_or_else(|| {
                    bad_request(format!(
                        "{machine} needs a checkout of every repository in this project"
                    ))
                })?;
                // A machine picked by name that is full takes the thread, which waits there for a
                // slot.
                match takes(found) {
                    Err(Closed::Draining) => Err(bad_request(format!(
                        "{} is draining: it takes no new threads until it's turned back on, on the Machines screen.",
                        name(machine)
                    ))),
                    Err(Closed::NoThreads) => Err(bad_request(format!(
                        "{} doesn't run threads: it's set up for builds and simulators. Turn on Runs threads for it on the Machines screen, or pick another machine.",
                        name(machine)
                    ))),
                    Ok(()) | Err(Closed::Full) => Ok(found.machine.clone()),
                }
            }
            Place::Auto => {
                let mut eligible = held
                    .iter()
                    .filter(|h| matches!(takes(h), Ok(()) | Err(Closed::Full)))
                    .peekable();
                if eligible.peek().is_none() {
                    return Err(bad_request(
                        "No machine holding this project runs threads. Turn on Runs threads for one on the Machines screen.",
                    ));
                }
                let mut available = eligible.filter(|h| takes(h).is_ok()).peekable();
                let Some(&first) = available.peek() else {
                    return Err(RpcError::new(
                        ErrorCode::NoThreadSlot,
                        "All machines holding this project are full. Pick a machine to wait for a free slot.",
                    ));
                };
                // Home first (the list puts it first), else the least busy online machine, else
                // whichever holds it, offline.
                if Some(&first.machine) == self.home.as_ref() {
                    return Ok(first.machine.clone());
                }
                let online = available
                    .filter(|h| h.online)
                    .min_by(|a, b| a.running.cmp(&b.running).then_with(|| a.machine.cmp(&b.machine)));
                Ok(online.unwrap_or(first).machine.clone())
            }
        }
    }

    /// The machine a command about `project` that is not a new thread goes to: the one holding
    /// the copy that names the project.
    pub fn project_machine(&self, project: &ProjectId) -> Result<MachineId, RpcError> {
        let held = self
            .checkouts(project)
            .map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string()))?;
        held.iter()
            .min_by(|a, b| a.project.created_at.cmp(&b.project.created_at))
            .map(|h| h.machine.clone())
            .ok_or_else(|| not_found(format!("no machine holds project {project}")))
    }

    /// Where something new with nothing to go by is made: the home satellite, or the only
    /// machine there is.
    pub fn home_machine(&self) -> Result<MachineId, RpcError> {
        if let Some(home) = &self.home {
            return Ok(home.clone());
        }
        let machines = self.registry.machines();
        let online: Vec<_> = machines
            .iter()
            .filter(|m| m.status == ftll_protocol::machine::MachineStatus::Online)
            .collect();
        match (online.as_slice(), machines.as_slice()) {
            ([only], _) => Ok(only.id.clone()),
            ([], [only]) => Ok(only.id.clone()),
            ([], []) => Err(RpcError::new(
                ErrorCode::Unreachable,
                "no machine has joined this construct yet",
            )),
            _ => Err(bad_request(
                "this construct has several machines and no home one: name a machine with placement.project_add",
            )),
        }
    }

    /// `thread` as a client sees it: with the machine of the mirror it came from.
    pub fn decorate_thread(&self, log: &LogId, thread: &mut Thread) {
        thread.machine = self.machine_of(log).cloned();
    }

    /// `event` as a client sees it. Threads gain their machine and projects their merged state
    /// with checkouts, as of now.
    pub fn decorate(&self, event: &mut Event) -> Result<()> {
        match event {
            // Thread transfer (H9): an imported thread as a created one.
            Event::ThreadCreated { thread } | Event::ThreadImported { thread, .. } => {
                if let Some(log) = self.thread_log(&thread.id).cloned() {
                    self.decorate_thread(&log, thread);
                }
            }
            Event::ProjectAdded { project } | Event::ProjectUpdated { project } => {
                if let Some(merged) = self.project(&project.id)? {
                    *project = merged;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Whether a client sees `event` differently from the mirror ([`Core::decorate`]).
    pub fn decorates(event: &Event) -> bool {
        matches!(
            event,
            Event::ThreadCreated { .. }
                | Event::ThreadImported { .. }
                | Event::ProjectAdded { .. }
                | Event::ProjectUpdated { .. }
        )
    }
}
