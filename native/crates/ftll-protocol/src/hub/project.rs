//! A project's hub as clients see it, its settings, and the context its threads' sessions get.

use serde::{Deserialize, Serialize};

use super::inbox::{InboxEvent, Wake};
use crate::Millis;
use crate::ids::{MachineId, ProjectId, ThreadId};
use crate::model::ThreadStatus;

/// How long inbox events gather before they wake the PM, by default.
pub const COALESCE_MS: u64 = 10_000;
/// Wakes an hour at most, by default.
pub const WAKES_PER_HOUR: u32 = 50;
/// The tight-loop guard: this many wakes for the same source within [`TIGHT_WINDOW_MS`] pause
/// the loop for [`COOLDOWN_MS`].
pub const TIGHT_WAKES: u32 = 5;
pub const TIGHT_WINDOW_MS: i64 = 3 * 60 * 1000;
pub const COOLDOWN_MS: i64 = 5 * 60 * 1000;
/// Wakes in a row whose PM turn failed before the loop stops for a person.
pub const FAILED_WAKES: u32 = 5;
/// A PM session is replaced after this many turns, or this many hours, by default.
pub const ROTATE_TURNS: u32 = 40;
pub const ROTATE_HOURS: u32 = 24;
/// PM turns in a row that failed before the PM moves to the fallback model.
pub const FALLBACK_AFTER: u32 = 3;
/// The model a PM falls back to when its own keeps failing, by default: free, needing no login.
pub const FALLBACK_MODEL: &str = "opencode/big-pickle";
/// The most characters of the context block a thread's session gets.
pub const CONTEXT_CAP: usize = 3_800;
/// The line every PM's context block carries, so a backend reading a session's entry back can
/// tell it runs the planner profile (`ftll-captain`).
pub const PLANNER_LINE: &str = "Role: orchestrator (ftll-captain: plan and delegate; no edits, no shell).";
/// The most characters of a goal.
pub const MAX_GOAL: usize = 2_000;

/// A hub's settings. In `hub.configure`, a field left out keeps its value; here, a field left out
/// takes its default (the constants in this module).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Settings {
    /// What the project is working toward, in the user's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    /// The machine the PM runs on. Left out: the home satellite with a checkout, else the least
    /// busy online machine with one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineId>,
    /// The PM's model, `provider/model`; the machine's default when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coalesce_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wakes_per_hour: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotate_turns: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotate_hours: Option<u32>,
    /// Models the PM should prefer for the workers it launches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_models: Option<Vec<String>>,
    // Hub finish (H11)
    /// The models workers the orchestrator launches run on, by purpose, when a launch names none.
    /// Boxed: most swarms set none, and the settings ride inside commands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_preferences: Option<Box<WorkerPreferences>>,
    /// Whether other projects' orchestrators may message this one (`message_project`) and
    /// bootstrap it. On when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accept_messages: Option<bool>,
    // Issues agents file (I1)
    /// Whether this swarm's orchestrator may triage the issues agents file (status, priority,
    /// tags, merging duplicates) through `ftll_issue`. Off when left out: people always can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triage_issues: Option<bool>,
}

impl Settings {
    /// `self` with every field `change` sets replaced.
    pub fn merged(&self, change: &Settings) -> Settings {
        Settings {
            goal: change.goal.clone().or_else(|| self.goal.clone()),
            machine: change.machine.clone().or_else(|| self.machine.clone()),
            model: change.model.clone().or_else(|| self.model.clone()),
            fallback_model: change
                .fallback_model
                .clone()
                .or_else(|| self.fallback_model.clone()),
            coalesce_ms: change.coalesce_ms.or(self.coalesce_ms),
            wakes_per_hour: change.wakes_per_hour.or(self.wakes_per_hour),
            rotate_turns: change.rotate_turns.or(self.rotate_turns),
            rotate_hours: change.rotate_hours.or(self.rotate_hours),
            worker_models: change
                .worker_models
                .clone()
                .or_else(|| self.worker_models.clone()),
            // Hub finish (H11)
            worker_preferences: match (&self.worker_preferences, &change.worker_preferences) {
                (Some(kept), Some(new)) => Some(Box::new(WorkerPreferences {
                    implementation: new.implementation.clone().or_else(|| kept.implementation.clone()),
                    review: new.review.clone().or_else(|| kept.review.clone()),
                })),
                (kept, new) => new.clone().or_else(|| kept.clone()),
            },
            accept_messages: change.accept_messages.or(self.accept_messages),
            // Issues agents file (I1)
            triage_issues: change.triage_issues.or(self.triage_issues),
        }
    }

    /// Why these settings can't be taken, if they can't.
    pub fn check(&self) -> Result<(), String> {
        if self
            .goal
            .as_ref()
            .is_some_and(|goal| goal.chars().count() > MAX_GOAL)
        {
            return Err(format!("a goal is at most {MAX_GOAL} characters"));
        }
        if self.rotate_turns == Some(0) || self.rotate_hours == Some(0) || self.wakes_per_hour == Some(0) {
            return Err("turns, hours and wakes an hour are at least 1".into());
        }
        if self.coalesce_ms.is_some_and(|ms| ms > 60 * 60 * 1000) {
            return Err("events gather for an hour at most".into());
        }
        if self
            .worker_models
            .as_ref()
            .is_some_and(|models| models.len() > 8 || models.iter().any(|m| m.len() > 200))
        {
            return Err("at most 8 worker models".into());
        }
        // Hub finish (H11)
        let preferred = self.worker_preferences.as_deref();
        if [
            self.model.as_ref(),
            self.fallback_model.as_ref(),
            preferred.and_then(|p| p.implementation.as_ref()),
            preferred.and_then(|p| p.review.as_ref()),
        ]
        .into_iter()
        .flatten()
        .any(|m| m.is_empty() || m.len() > 200)
        {
            return Err("a model is `provider/model`, at most 200 characters".into());
        }
        Ok(())
    }

    pub fn coalesce_ms(&self) -> u64 {
        self.coalesce_ms.unwrap_or(COALESCE_MS)
    }

    pub fn wakes_per_hour(&self) -> u32 {
        self.wakes_per_hour.unwrap_or(WAKES_PER_HOUR)
    }

    pub fn rotate_turns(&self) -> u32 {
        self.rotate_turns.unwrap_or(ROTATE_TURNS)
    }

    pub fn rotate_hours(&self) -> u32 {
        self.rotate_hours.unwrap_or(ROTATE_HOURS)
    }

    pub fn fallback_model(&self) -> &str {
        self.fallback_model.as_deref().unwrap_or(FALLBACK_MODEL)
    }

    // Hub finish (H11)
    pub fn accepts_messages(&self) -> bool {
        self.accept_messages.unwrap_or(true)
    }

    /// The model a worker launched for `purpose` runs on when its launch names none.
    pub fn worker_model(&self, purpose: Purpose) -> Option<&str> {
        let preferred = self.worker_preferences.as_deref()?;
        match purpose {
            Purpose::Implementation => preferred.implementation.as_deref(),
            Purpose::Review => preferred.review.as_deref(),
        }
    }
}

// Hub finish (H11)
/// The models a swarm's workers run on, by what they are launched for.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WorkerPreferences {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub implementation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
}

/// What the orchestrator launches a worker for, which picks its preferred model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    #[default]
    Implementation,
    Review,
}

/// Who spent tokens in a swarm: its orchestrator, a worker it launched, a thread a worker launched
/// in turn (a delegate), or a dream's worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageRole {
    Orchestrator,
    Worker,
    Delegate,
    Dream,
}

impl UsageRole {
    pub const ALL: [UsageRole; 4] = [
        UsageRole::Orchestrator,
        UsageRole::Worker,
        UsageRole::Delegate,
        UsageRole::Dream,
    ];

    pub fn name(self) -> &'static str {
        match self {
            UsageRole::Orchestrator => "orchestrator",
            UsageRole::Worker => "worker",
            UsageRole::Delegate => "delegate",
            UsageRole::Dream => "dream",
        }
    }

    pub fn parse(text: &str) -> Option<UsageRole> {
        UsageRole::ALL.into_iter().find(|role| role.name() == text)
    }
}

/// Tokens and cost one role spent in a swarm, over the runs that finished since it started.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RoleUsage {
    pub role: Option<UsageRole>,
    pub runs: u32,
    pub input: u64,
    pub output: u64,
    /// US dollars, when the providers charge.
    pub cost: f64,
}

/// A swarm's numbers for its overview: the last day's wakes and turns, its Board, and what each
/// role spent.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Metrics {
    /// Wakes in the last 24 hours.
    pub wakes_day: u32,
    /// Workers' runs that finished in the last 24 hours, and how many of them failed.
    pub finished_day: u32,
    pub failed_day: u32,
    /// Board tasks open (to do, in progress or in review) and done.
    pub tasks_open: u32,
    pub tasks_done: u32,
    /// Spending by role, in [`UsageRole::ALL`]'s order; roles that spent nothing are left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub usage: Vec<RoleUsage>,
}

/// Where a hub stands, for its row and page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HubState {
    /// Turned off; its data stays.
    #[default]
    Off,
    /// On, its PM thread not made yet: no machine with a checkout is online, or it is being made.
    Starting,
    Idle,
    /// The PM or one of its workers is running.
    Working,
    /// Stopped for a person: the circuit breaker tripped.
    Waiting,
}

/// Why the wake loop stopped, for the person who can start it again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alert {
    pub kind: AlertKind,
    pub message: String,
    pub at: Millis,
    /// When the loop goes on by itself, if it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Millis>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    /// The same source woke the PM too often in a few minutes.
    Churn,
    /// The hour's wakes are spent.
    Hourly,
    /// Wakes in a row failed.
    Failures,
    /// The PM moved to its fallback model after its own kept failing. Nothing is stopped.
    Fallback,
}

impl AlertKind {
    /// Whether the loop waits for a person (or the alert's `until`) while this alert stands.
    pub fn stops(self) -> bool {
        !matches!(self, AlertKind::Fallback)
    }
}

/// A thread the PM launched, as the hub page lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worker {
    pub thread: ThreadId,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineId>,
    pub status: ThreadStatus,
}

/// One project's hub.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hub {
    pub project: ProjectId,
    pub enabled: bool,
    /// A user pause is independent of a circuit breaker and survives a restart.
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub pause_revision: u64,
    pub state: HubState,
    pub settings: Settings,
    /// The PM thread now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pm: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineId>,
    /// The model of the PM's session now, when it names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Turns in the PM's session now, and when it started.
    pub turns: u32,
    pub session_started_at: Millis,
    /// Every PM thread the hub has had, oldest first, the current one last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<ThreadId>,
    /// Inbox events waiting to wake the PM, oldest first (the first 50).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<InboxEvent>,
    /// The latest wakes, newest first (the last 20).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wakes: Vec<Wake>,
    /// The threads the PM launched, newest first (the last 50).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub workers: Vec<Worker>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert: Option<Alert>,
    // Memory (H2)
    /// Its memory in brief: a client reads it again when `revision` moves.
    #[serde(default)]
    pub memory: super::memory::Summary,
    // Board
    /// What on its Board waits on the user. Part of the one count of what waits on you.
    #[serde(default)]
    pub board: super::board::Summary,
    // Artifacts (H5)
    /// Its artifacts in brief: a client reads them again when `revision` moves.
    #[serde(default)]
    pub artifacts: super::artifact::Summary,
    // Dreaming (H8)
    /// Its dreams: the config and the latest runs.
    #[serde(default)]
    pub dream: super::dream::Dreams,
    // Hub finish (H11)
    /// Its place in the sidebar's Swarms section, set by dragging (`hub.reorder`), lowest first.
    /// Swarms without one follow, by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<u32>,
    #[serde(default)]
    pub metrics: Metrics,
}

impl Hub {
    /// Whether `thread` is or was this hub's PM.
    pub fn is_pm(&self, thread: &ThreadId) -> bool {
        self.pm.as_ref() == Some(thread) || self.sessions.contains(thread)
    }
}

/// Every hub the commander has, on or off, as [`crate::StreamItem::Hub`]. Small, so each change
/// sends it whole: there is no cursor, and a resubscribe starts with the current one.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Hubs {
    // Autopilot (AP1)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub autopilot: Vec<crate::autopilot::Status>,
    // Commander (C1)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chief: Option<crate::chief::Presence>,
    pub hubs: Vec<Hub>,
    // Named swarms (H7)
    /// Every captain (named swarm), archived ones too, by project and name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub captains: Vec<crate::captain::Captain>,
    // Batches (H10)
    /// Batches still running, and each swarm's latest settled ones, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub batches: Vec<crate::swarm::Batch>,
}

impl Hubs {
    pub fn get(&self, project: &ProjectId) -> Option<&Hub> {
        self.hubs.iter().find(|hub| &hub.project == project)
    }

    /// Whether `thread` is the PM of some hub, now or before.
    pub fn is_pm(&self, thread: &ThreadId) -> bool {
        self.hubs.iter().any(|hub| hub.is_pm(thread))
    }

    // Named swarms (H7)
    pub fn captain(&self, id: &crate::captain::CaptainId) -> Option<&crate::captain::Captain> {
        self.captains.iter().find(|captain| &captain.id == id)
    }

    /// The captain `thread` is (or was) the orchestrator of.
    pub fn captain_of(&self, thread: &ThreadId) -> Option<&crate::captain::Captain> {
        self.captains.iter().find(|captain| captain.is_captain(thread))
    }
}

/// A thread's part in its project's hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// The project manager: plans and delegates; its session may not edit files or run commands.
    Pm,
    /// A thread the PM launched.
    Worker,
    /// Any other thread in the project.
    Member,
    // Dreaming (H8)
    /// A dream's worker: reads, and writes memory only through `project_memory`.
    Dream,
    // Named swarms (H7)
    /// A captain (a named swarm's orchestrator): plans and delegates, under the planner profile.
    Captain,
    /// A thread in a captain's crew; its block carries the captain's `CREW.md`.
    Crew,
}

/// What a satellite sets on a thread's session before each turn, from the commander
/// ([`crate::machine::Uplink::HubContext`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Context {
    pub role: Role,
    /// The block the session's instruction entry holds, at most [`CONTEXT_CAP`] characters.
    pub text: String,
}

impl Context {
    /// Whether the session runs under the planner profile (`ftll-captain`): no edits, no shell.
    pub fn planner(&self) -> bool {
        // Dreaming (H8): a dream's worker runs under the same denies. Named swarms (H7): a
        // captain plans too.
        matches!(self.role, Role::Pm | Role::Dream | Role::Captain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_keeps_what_it_leaves_out_and_bad_settings_are_refused() {
        let stored = Settings {
            goal: Some("Ship v1".into()),
            rotate_turns: Some(10),
            ..Settings::default()
        };
        let merged = stored.merged(&Settings {
            coalesce_ms: Some(0),
            ..Settings::default()
        });
        assert_eq!(merged.goal.as_deref(), Some("Ship v1"));
        assert_eq!((merged.rotate_turns(), merged.coalesce_ms()), (10, 0));
        assert_eq!(merged.wakes_per_hour(), WAKES_PER_HOUR);
        assert!(
            Settings {
                rotate_turns: Some(0),
                ..Settings::default()
            }
            .check()
            .is_err()
        );
        assert!(
            Settings {
                goal: Some("x".repeat(MAX_GOAL + 1)),
                ..Settings::default()
            }
            .check()
            .is_err()
        );
    }
}
