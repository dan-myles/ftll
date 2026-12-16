//! The project hub: one per project, with its inbox, wake loop and project manager (PM), and later
//! its Board, memory, artifacts, Outbox and dreams. See `docs/COMMANDER.md` §3.3.
//!
//! - [`project`]: a hub as clients see it ([`Hub`], [`Hubs`]), its settings, and the context a
//!   satellite gives its threads' sessions.
//! - [`inbox`]: what wakes the PM: inbox events and the wakes that deliver them.
//! - [`memory`]: the swarm's memory files, revisions, requests and habits (H2).
//! - [`artifact`]: the swarm's versioned artifacts and their comments (H5).
//!
//! It has its own [`Command`] and [`Event`]; the top-level [`crate::Command`] and
//! [`crate::Event`] wrap them, and their wire names are dotted under `hub.`. Clients follow every
//! hub with [`crate::Request::SubscribeHub`], which sends [`Hubs`] whole, as the fleet is sent.
//! The user calls a hub a swarm; no user-facing copy says hub, PM or captain.

// Board
pub mod board;
// Dreaming (H8)
pub mod dream;
// Artifacts (H5)
pub mod artifact;
pub mod inbox;
// Memory (H2)
pub mod memory;
// Outbox and the decision queue
pub mod outbox;
pub mod project;

use serde::{Deserialize, Serialize};

pub use inbox::{InboxEvent, InboxKind, Wake, WakeMessage, WakeState, parse_wake};
pub use project::{
    Alert, AlertKind, Context, Hub, HubState, Hubs, Metrics, Purpose, Role, RoleUsage, Settings, UsageRole,
    Worker, WorkerPreferences,
};

use crate::ids::{MachineId, ProjectId, ThreadId};

/// Hub commands a client sends its commander. Each answers [`crate::Reply::Accepted`]; what
/// changed arrives on [`crate::Request::SubscribeHub`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Turn the project's hub on. Its PM thread is made once a machine with a checkout is online:
    /// `machine` when given, else the home satellite if it has one, else the least busy online
    /// machine that does. On again after `hub.disable`, it picks up its data and PM thread. On
    /// an enabled hub it changes nothing but the settings given.
    #[serde(rename = "hub.enable")]
    Enable {
        project: ProjectId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        goal: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
    },
    /// Hold automatic wakes and new batch workers. Running turns finish normally.
    #[serde(rename = "hub.pause")]
    Pause {
        project: ProjectId,
        paused: bool,
        expected_revision: u64,
    },
    /// Turn the hub off. Its data and threads stay; nothing wakes the PM until it is on again.
    #[serde(rename = "hub.disable")]
    Disable { project: ProjectId },
    /// Change the hub's settings. Fields left out keep their values.
    #[serde(rename = "hub.configure")]
    Configure { project: ProjectId, settings: Settings },
    /// Wake the PM now with whatever waits in its inbox, as a person asking it to look.
    #[serde(rename = "hub.wake")]
    Wake { project: ProjectId },
    /// Clear a tripped circuit breaker: the PM may be woken again at once.
    #[serde(rename = "hub.reset")]
    Reset { project: ProjectId },
    // Hub finish (H11)
    /// Put the sidebar's swarms in this order: each named project's hub takes its place in the
    /// list, and hubs left out keep theirs after them.
    #[serde(rename = "hub.reorder")]
    Reorder { projects: Vec<ProjectId> },
}

/// The most projects one `hub.reorder` names.
pub const MAX_REORDER: usize = 500;

impl Command {
    /// The project the command is about; `None` for `hub.reorder`, which names several.
    pub fn project(&self) -> Option<&ProjectId> {
        match self {
            Command::Enable { project, .. }
            | Command::Pause { project, .. }
            | Command::Disable { project }
            | Command::Configure { project, .. }
            | Command::Wake { project }
            | Command::Reset { project } => Some(project),
            Command::Reorder { .. } => None,
        }
    }
}

/// What happened, in the commander's log: the hub's decisions, for the record. The hub's live
/// state (inbox, wakes, breaker) is the commander's tables, served whole on `subscribe_hub`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {
    #[serde(rename = "hub.enabled")]
    Enabled { project: ProjectId },
    #[serde(rename = "hub.pause_changed")]
    PauseChanged {
        project: ProjectId,
        paused: bool,
        revision: u64,
    },
    #[serde(rename = "hub.disabled")]
    Disabled { project: ProjectId },
    #[serde(rename = "hub.configured")]
    Configured { project: ProjectId, settings: Settings },
    /// A PM thread took over: the first, or a fresh one after rotation or a model fallback.
    #[serde(rename = "hub.pm_started")]
    PmStarted {
        project: ProjectId,
        thread: ThreadId,
        machine: MachineId,
        reason: String,
    },
    /// The circuit breaker stopped the wake loop.
    #[serde(rename = "hub.tripped")]
    Tripped { project: ProjectId, alert: Alert },
    #[serde(rename = "hub.reset")]
    Reset { project: ProjectId },
    // Hub finish (H11)
    #[serde(rename = "hub.reordered")]
    Reordered { projects: Vec<ProjectId> },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hub_commands_ride_the_top_level_command_under_dotted_names() {
        let command = crate::Command::Hub(Command::Enable {
            project: "p1".into(),
            goal: Some("Ship it".into()),
            machine: None,
        });
        let wire = serde_json::to_value(&command).unwrap();
        assert_eq!(wire["command"], "hub.enable");
        assert_eq!(serde_json::from_value::<crate::Command>(wire).unwrap(), command);
        let reset: crate::Command =
            serde_json::from_str(r#"{"command":"hub.reset","project":"p1"}"#).unwrap();
        assert_eq!(
            reset,
            crate::Command::Hub(Command::Reset { project: "p1".into() })
        );
    }
}
