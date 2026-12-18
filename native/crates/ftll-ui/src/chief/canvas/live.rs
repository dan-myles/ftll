//! Readings for the canvas from the current link's snapshots.
use std::collections::HashSet;

use ftll_protocol::{
    RunStatus, TodoStatus, TurnItemBody,
    canvas::{Binding, Source},
    fleet::{Build, BuildState, Want},
    git::{PrChecks, PrReview, PrState, ThreadPr},
    hub::HubState,
    machine::FleetMachine,
    transfer::Step,
};

use super::LiveData;

impl<'a> LiveData<'a> {
    pub(super) fn machine(&self, id: &str) -> Option<&'a FleetMachine> {
        let fleet = self.store.fleet.as_ref()?;
        fleet
            .machines
            .iter()
            .find(|m| m.machine.id.as_str() == id)
            .or_else(|| fleet.machines.iter().find(|m| m.machine.name == id))
    }

    fn build(&self, id: &str) -> Option<&'a Build> {
        self.store
            .fleet
            .as_ref()?
            .activity
            .builds
            .iter()
            .find(|b| b.id == id)
    }

    fn pull(&self, id: &str) -> Option<&'a ThreadPr> {
        let (project, number) = id.rsplit_once('/')?;
        let number = number.parse::<u64>().ok()?;
        self.store
            .shell
            .threads
            .iter()
            .filter(|t| t.project.as_str() == project)
            .find_map(|t| t.pr.as_ref().filter(|pr| pr.number == number))
    }

    // The queue is shared. Unplaced builds have no host yet. Count the ones whose
    // advertised requirements match this host, as well as any queued for it by id.
    pub(super) fn queued(&self, m: &FleetMachine) -> Option<f32> {
        let host = m.host.as_ref().filter(|host| host.roles.build)?;
        let builds = &self.store.fleet.as_ref()?.activity.builds;
        Some(
            builds
                .iter()
                .filter(|b| {
                    b.state == BuildState::Queued
                        && match &b.host {
                            Some(id) => id == &m.machine.id,
                            None => b
                                .labels
                                .iter()
                                .all(|label| Want::parse(label).is_ok_and(|w| w.met_by(&host.labels))),
                        }
                })
                .count() as f32,
        )
    }

    fn step(&self, id: &str) -> Option<Step> {
        Some(self.store.fleet.as_ref()?.move_of(&id.into())?.step)
    }

    pub(super) fn costs<T>(&self, id: &str, read: impl FnOnce(&[f32]) -> T) -> Option<T> {
        self.costs
            .borrow_mut()
            .entry(id.to_owned())
            .or_insert_with(|| self.reported_costs(id))
            .as_deref()
            .map(read)
    }

    // Recent reported costs for this swarm on this device. A project can have
    // several swarms, so the project's role totals cannot answer this binding.
    // Look back only as far as the hub's usage reader in each loaded thread.
    fn reported_costs(&self, id: &str) -> Option<Vec<f32>> {
        let c = self.store.hubs.captain(&id.into())?;
        let mut threads = HashSet::new();
        let mut runs = HashSet::new();
        let mut samples = Vec::new();
        for thread in c
            .thread
            .iter()
            .chain(c.sessions.iter().rev().take(16))
            .chain(c.crew.iter().take(50).map(|worker| &worker.thread))
        {
            if !threads.insert(thread) {
                continue;
            }
            let Some(view) = self.store.threads.get(thread) else {
                continue;
            };
            for item in view.items.iter().rev().take(64) {
                if let TurnItemBody::Usage { usage } = &item.body
                    && item.parent.is_none()
                    && let Some(run) = &item.run
                    && runs.insert((thread, run))
                    && usage.cost.is_finite()
                    && usage.cost >= 0.
                {
                    samples.push((item.ended_at.or(item.started_at), usage.cost));
                }
            }
        }
        if samples.is_empty() {
            return None;
        }
        // Items were collected newest first. Keep their transcript order when
        // two runs have the same timestamp (or the backend omitted both).
        samples.reverse();
        samples.sort_by_key(|s| s.0);
        let mut total = 0.0_f64;
        Some(
            samples
                .iter()
                .skip(samples.len().saturating_sub(ftll_protocol::canvas::MAX_LIST))
                .map(|(_, cost)| {
                    total += cost;
                    total as f32
                })
                .collect(),
        )
    }

    fn run(&self, b: &Binding) -> Option<f32> {
        let id: ftll_protocol::ThreadId = b.id.as_str().into();
        let view = self.store.threads.get(&id)?;
        let run = view.runs.last()?;
        let items = || {
            view.items
                .iter()
                .rev()
                .take(64)
                .filter(|item| item.run.as_ref() == Some(&run.id) && item.parent.is_none())
        };
        match b.field.as_str() {
            "elapsed" => Some(
                (run.ended_at
                    .unwrap_or_else(|| self.sidebar.now())
                    .saturating_sub(run.started_at))
                .max(0) as f32
                    / 1000.,
            ),
            "progress" if run.status == RunStatus::Completed => Some(1.),
            "progress" => items().find_map(|item| {
                let TurnItemBody::TodoList { todos } = &item.body else {
                    return None;
                };
                let done = todos.iter().filter(|t| t.status == TodoStatus::Completed).count();
                (!todos.is_empty()).then(|| done as f32 / todos.len() as f32)
            }),
            "tokens" => items().find_map(|item| match &item.body {
                TurnItemBody::Usage { usage } => Some(
                    usage.input as f32
                        + usage.output as f32
                        + usage.reasoning as f32
                        + usage.cache_read as f32
                        + usage.cache_write as f32,
                ),
                _ => None,
            }),
            _ => None,
        }
    }

    pub(super) fn reading(&self, b: &Binding) -> Option<f32> {
        match b.source {
            Source::Run => self.run(b),
            Source::Move if b.field == "progress" => Some(match self.step(&b.id)? {
                Step::Done => 1.,
                Step::Failed => 0.,
                step => (step.number() - 1) as f32 / Step::ALL.len() as f32,
            }),
            Source::Swarm if b.field == "spend" => self.costs(&b.id, |values| values.last().copied())?,
            Source::Swarm => {
                let c = self.store.hubs.captain(&b.id.as_str().into())?;
                match b.field.as_str() {
                    "running" => Some(f32::from(c.state == HubState::Working)),
                    "waiting" => Some(f32::from(c.state == HubState::Waiting)),
                    _ => None,
                }
            }
            Source::Build if b.field == "progress" => {
                let build = self.build(&b.id)?;
                match build.state {
                    BuildState::Succeeded => Some(1.),
                    BuildState::Queued => Some(0.),
                    _ => {
                        let p = build.progress.as_ref()?;
                        (p.total > 0).then(|| p.completed.min(p.total) as f32 / p.total as f32)
                    }
                }
            }
            Source::Usage if b.id == "today" => {
                let t = self.today?;
                match b.field.as_str() {
                    "tokens" => Some(t.tokens as f32),
                    "budget" => Some(t.budget as f32),
                    "share" if t.budget > 0 => Some(t.tokens as f32 / t.budget as f32),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub(super) fn description(&self, b: &Binding) -> Option<String> {
        let value = match (b.source, b.field.as_str()) {
            (Source::Move, "state") => match self.step(&b.id)? {
                Step::Freezing => "Freezing",
                Step::Exporting => "Exporting",
                Step::Carrying => "Transferring",
                Step::Importing => "Importing",
                Step::Switching => "Switching",
                Step::CleaningUp => "Cleaning up",
                Step::Done => "Done",
                Step::Failed => "Failed",
            },
            (Source::Thread, "status") => match self.store.shell.thread(&b.id.as_str().into())?.status {
                ftll_protocol::ThreadStatus::Idle => "Idle",
                ftll_protocol::ThreadStatus::Running => "Running",
                ftll_protocol::ThreadStatus::NeedsApproval => "Needs approval",
                ftll_protocol::ThreadStatus::NeedsInput => "Needs input",
                ftll_protocol::ThreadStatus::Failed => "Failed",
                ftll_protocol::ThreadStatus::Interrupted => "Interrupted",
            },
            (Source::Swarm, "name") => {
                return Some(self.store.hubs.captain(&b.id.as_str().into())?.name.clone());
            }
            (Source::Swarm, "state") => match self.store.hubs.captain(&b.id.as_str().into())?.state {
                HubState::Off => "Off",
                HubState::Starting => "Starting",
                HubState::Idle => "Idle",
                HubState::Working => "Working",
                HubState::Waiting => "Waiting",
            },
            (Source::Pr, "state") => match self.pull(&b.id)?.state {
                PrState::Open => "Open",
                PrState::Draft => "Draft",
                PrState::Merged => "Merged",
                PrState::Closed => "Closed",
            },
            (Source::Pr, "checks") => match self.pull(&b.id)?.checks {
                PrChecks::Pending => "Pending",
                PrChecks::Passing => "Passing",
                PrChecks::Failing => "Failing",
                PrChecks::None => "No checks",
            },
            (Source::Pr, "reviews") => match self.pull(&b.id)?.review {
                PrReview::Approved => "Approved",
                PrReview::ChangesRequested => "Changes requested",
                PrReview::None => "No decision",
            },
            (Source::Build, "state") => match self.build(&b.id)?.state {
                BuildState::Queued => "Queued",
                BuildState::Syncing => "Syncing",
                BuildState::Running => "Running",
                BuildState::Succeeded => "Succeeded",
                BuildState::Failed => "Failed",
                BuildState::Cancelled => "Cancelled",
                BuildState::Lost => "Lost",
            },
            _ => return None,
        };
        Some(value.to_owned())
    }
}
