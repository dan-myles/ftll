//! Captains (`docs/COMMANDER.md` §3.4): long-lived orchestrators inside a project, each with its
//! crew of threads and its Drive. The user calls one a **named swarm**, beside the project's own
//! swarm (its hub); no user-facing copy says captain or crew. Internally the names stay
//! COMMANDER's.
//!
//! - A captain is an OpenCode thread under the planner profile (no edits, no shell), made for it
//!   ([`Command::Create`]) or an existing thread promoted ([`Command::Promote`]), which keeps its
//!   transcript.
//! - Its **crew**: every thread it launches joins; a person adds or releases others. A thread is
//!   in at most one crew. Each crew turn's end, failure, or request for an approval or an answer
//!   lands in the captain's inbox and wakes it, through the hub's wake loop, breaker and rotation.
//! - Its **Drive**: `AGENTS.md`, `CREW.md`, `NOTES.md`, `skills/`, `reports/`, `handoffs/`,
//!   revisioned like a swarm's memory. `CREW.md` rides every crew turn's context block.
//! - **Runs on**: where its crew's threads go when it names no machine.
//!
//! Its own [`Command`], [`Event`] and [`Reply`] ride the top-level ones under `captain.` names.
//! Clients follow captains on `subscribe_hub`, in [`crate::hub::Hubs::captains`].

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::hub::memory::Actor;
use crate::hub::{Alert, HubState, InboxEvent, Settings, Wake, Worker};
use crate::ids::{MachineId, ProjectId, ThreadId, id};

id!(
    /// One captain (a named swarm). Chosen by the client that creates it, so a create sent again
    /// makes nothing twice.
    CaptainId
);

/// The most characters of a captain's name.
pub const MAX_NAME: usize = 80;
/// The most machines a captain's crew may be restricted to.
pub const MAX_MACHINES: usize = 32;
/// The most characters of a captain's id.
pub const MAX_ID: usize = 64;
/// The Drive's files at its root.
pub const AGENTS: &str = "AGENTS.md";
pub const CREW: &str = "CREW.md";
pub const NOTES: &str = "NOTES.md";
pub const ROOT_FILES: [&str; 3] = [AGENTS, CREW, NOTES];
/// The Drive's folders.
pub const FOLDERS: [&str; 4] = ["skills", "reports", "handoffs", "errands"];
/// The most bytes of one Drive file.
pub const MAX_FILE: usize = 64 * 1024;
/// The most characters of a Drive path.
pub const MAX_PATH: usize = 120;
/// The most files one Drive holds.
pub const MAX_FILES: usize = 300;
/// The most revisions one history answer lists.
pub const HISTORY: usize = 100;
/// The most characters of `CREW.md` a crew thread's context block quotes.
pub const CREW_QUOTE: usize = 2_000;

/// Whether `path` names a Drive file: one of the root files, or a Markdown file one level inside
/// a Drive folder, plain characters only.
pub fn check_path(path: &str) -> Result<(), String> {
    if ROOT_FILES.contains(&path) || path == crate::chief::PROFILE {
        return Ok(());
    }
    let bad = || {
        format!(
            "{path:?} is not a Drive file: use AGENTS.md, CREW.md, NOTES.md, or skills/, reports/, errands/ or handoffs/ \
             with a name.md"
        )
    };
    let Some((folder, name)) = path.split_once('/') else {
        return Err(bad());
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    if path.len() > MAX_PATH
        || !FOLDERS.contains(&folder)
        || name.starts_with('.')
        || !name.ends_with(".md")
        || name.len() <= 3
        || !name.chars().all(plain)
    {
        return Err(bad());
    }
    Ok(())
}

/// Whether a crew thread may read `path`: `CREW.md` and the skills.
pub fn crew_reads(path: &str) -> bool {
    path == CREW || path.starts_with("skills/")
}

/// Where a captain's crew threads run when it names no machine for one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum RunsOn {
    /// Placement decides: the home satellite with a checkout, else the least busy online one.
    #[default]
    Any,
    /// One of these machines, the least busy online one holding a checkout.
    Machines { machines: Vec<MachineId> },
}

impl RunsOn {
    pub fn check(&self) -> Result<(), String> {
        match self {
            RunsOn::Any => Ok(()),
            RunsOn::Machines { machines } if machines.is_empty() => Err("name at least one machine".into()),
            RunsOn::Machines { machines } if machines.len() > MAX_MACHINES => {
                Err(format!("at most {MAX_MACHINES} machines"))
            }
            RunsOn::Machines { .. } => Ok(()),
        }
    }
}

/// A captain's name, trimmed, or why it can't be one.
pub fn check_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("give it a name".into());
    }
    if name.chars().count() > MAX_NAME {
        return Err(format!("a name is at most {MAX_NAME} characters"));
    }
    Ok(name.to_owned())
}

/// Whether `id` can name a captain: plain characters, not too long.
pub fn check_id(id: &CaptainId) -> Result<(), String> {
    let text = id.as_str();
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    if text.is_empty() || text.len() > MAX_ID || !text.chars().all(plain) {
        return Err(format!(
            "{text:?} can't name a swarm: letters, digits, - and _ only"
        ));
    }
    Ok(())
}

/// A Drive in brief: a client reads it again when `revision` moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DriveSummary {
    pub files: u32,
    /// Moves with every write.
    pub revision: u64,
}

/// One Drive file now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveFile {
    pub path: String,
    pub revision: u64,
    pub bytes: u64,
    pub actor: Actor,
    pub at: Millis,
}

/// One revision of a Drive file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveRevision {
    pub revision: u64,
    pub actor: Actor,
    /// The thread that wrote it, when an agent did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    pub at: Millis,
    pub bytes: u64,
}

/// One captain as clients see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Captain {
    /// Additional repositories a person attached for batch tasks. The home project is implicit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repositories: Vec<ProjectId>,
    #[serde(default)]
    pub repository_revision: u64,
    pub id: CaptainId,
    pub project: ProjectId,
    pub name: String,
    /// Archived: its loop stopped and its row hidden; restoring picks everything up.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    pub state: HubState,
    /// Its goal, host machine, model and the wake loop's settings.
    pub settings: Settings,
    pub runs_on: RunsOn,
    /// Its orchestrator thread now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub turns: u32,
    pub session_started_at: Millis,
    /// Every orchestrator thread it has had, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<ThreadId>,
    /// Inbox events waiting to wake it, oldest first (the first 50).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<InboxEvent>,
    /// Its latest wakes, newest first (the last 20).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wakes: Vec<Wake>,
    /// Its crew, newest first (the last 50).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crew: Vec<Worker>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert: Option<Alert>,
    #[serde(default)]
    pub drive: DriveSummary,
    /// Its open issues: Board tasks labelled [`Captain::label`] not done or cancelled.
    #[serde(default)]
    pub issues: u32,
    pub created_at: Millis,
}

impl Captain {
    /// Whether `thread` is or was this captain's orchestrator.
    pub fn is_captain(&self, thread: &ThreadId) -> bool {
        self.thread.as_ref() == Some(thread) || self.sessions.contains(thread)
    }

    /// The Board label its issues carry.
    pub fn label(&self) -> String {
        label(&self.id)
    }
}

/// The Board label a captain's issues carry.
pub fn label(id: &CaptainId) -> String {
    format!("swarm:{id}")
}

/// Captain commands a client sends its commander. Changes answer [`crate::Reply::Accepted`];
/// what changed arrives on `subscribe_hub`. Drive reads answer [`Reply`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Make a captain with a fresh orchestrator thread, on `settings.machine` or where placement
    /// puts it. Sent again with the same id and fields it changes nothing.
    #[serde(rename = "captain.create")]
    Create {
        captain: CaptainId,
        project: ProjectId,
        /// Additional batch targets, authorized in the same transaction as creation.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        repositories: Vec<ProjectId>,
        name: String,
        #[serde(default)]
        settings: Box<Settings>,
        #[serde(default)]
        runs_on: RunsOn,
    },
    /// Make `thread` a captain: it keeps its transcript, and from its next turn runs under the
    /// planner profile. Its project is the thread's.
    #[serde(rename = "captain.promote")]
    Promote {
        captain: CaptainId,
        thread: ThreadId,
        name: String,
        #[serde(default)]
        settings: Box<Settings>,
        #[serde(default)]
        runs_on: RunsOn,
    },
    /// Change its name, settings (fields left out keep their values) or where its crew runs.
    #[serde(rename = "captain.configure")]
    Configure {
        captain: CaptainId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default)]
        settings: Box<Settings>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        runs_on: Option<RunsOn>,
    },
    /// A person changes the additional repositories this swarm can work in.
    #[serde(rename = "captain.repositories")]
    Repositories {
        captain: CaptainId,
        projects: Vec<ProjectId>,
        expected_revision: u64,
    },
    /// Stop its loop and hide it. Everything stays; `captain.restore` picks it up.
    #[serde(rename = "captain.archive")]
    Archive { captain: CaptainId },
    #[serde(rename = "captain.restore")]
    Restore { captain: CaptainId },
    /// End it and keep its thread as an ordinary thread, with its transcript. Its crew is
    /// released and its Drive is removed.
    #[serde(rename = "captain.demote")]
    Demote { captain: CaptainId },
    /// End it and remove its Drive and its orchestrator threads. Its crew threads stay, released.
    #[serde(rename = "captain.delete")]
    Delete { captain: CaptainId },
    /// Add `thread` (of its project) to its crew, moving it from another captain's.
    #[serde(rename = "captain.crew_add")]
    CrewAdd { captain: CaptainId, thread: ThreadId },
    /// Take `thread` out of its crew. The thread stays.
    #[serde(rename = "captain.crew_release")]
    CrewRelease { captain: CaptainId, thread: ThreadId },
    /// Wake it now with whatever waits in its inbox, as a person asking it to look.
    #[serde(rename = "captain.wake")]
    Wake { captain: CaptainId },
    /// Clear a tripped circuit breaker.
    #[serde(rename = "captain.reset")]
    Reset { captain: CaptainId },
    /// Its Drive's files. Replies [`Reply::Drive`].
    #[serde(rename = "captain.drive_list")]
    DriveList { captain: CaptainId },
    /// A Drive file's text now, or at `revision`. Replies [`Reply::File`].
    #[serde(rename = "captain.drive_read")]
    DriveRead {
        captain: CaptainId,
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<u64>,
    },
    /// A Drive file's revisions, newest first. Replies [`Reply::History`].
    #[serde(rename = "captain.drive_history")]
    DriveHistory { captain: CaptainId, path: String },
    /// Replace a Drive file's text, as the user. Refused with `Conflict` unless the file is still
    /// at `expected_revision` (0 for a new file). Replies [`Reply::Written`].
    #[serde(rename = "captain.drive_write")]
    DriveWrite {
        captain: CaptainId,
        path: String,
        text: String,
        expected_revision: u64,
    },
}

impl Command {
    /// Only a person with admin access may grant a swarm access to other repositories.
    pub fn changes_repositories(&self) -> bool {
        matches!(self, Self::Repositories { .. })
            || matches!(self, Self::Create { repositories, .. } if !repositories.is_empty())
    }

    pub fn captain(&self) -> &CaptainId {
        match self {
            Command::Create { captain, .. }
            | Command::Promote { captain, .. }
            | Command::Configure { captain, .. }
            | Command::Repositories { captain, .. }
            | Command::Archive { captain }
            | Command::Restore { captain }
            | Command::Demote { captain }
            | Command::Delete { captain }
            | Command::CrewAdd { captain, .. }
            | Command::CrewRelease { captain, .. }
            | Command::Wake { captain }
            | Command::Reset { captain }
            | Command::DriveList { captain }
            | Command::DriveRead { captain, .. }
            | Command::DriveHistory { captain, .. }
            | Command::DriveWrite { captain, .. } => captain,
        }
    }

    /// Whether it changes anything (reads need only the `read` scope).
    pub fn changes(&self) -> bool {
        !matches!(
            self,
            Command::DriveList { .. } | Command::DriveRead { .. } | Command::DriveHistory { .. }
        )
    }
}

/// What a Drive read answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "captain.drive")]
    Drive {
        captain: CaptainId,
        summary: DriveSummary,
        files: Vec<DriveFile>,
    },
    #[serde(rename = "captain.drive_file")]
    File {
        captain: CaptainId,
        path: String,
        revision: u64,
        text: String,
    },
    #[serde(rename = "captain.drive_history")]
    History {
        captain: CaptainId,
        path: String,
        revisions: Vec<DriveRevision>,
    },
    #[serde(rename = "captain.drive_written")]
    Written {
        captain: CaptainId,
        path: String,
        revision: u64,
    },
}

/// What happened, in the commander's log: each captain's decisions, for the record. Its live
/// state is the commander's tables, served whole on `subscribe_hub`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {
    #[serde(rename = "captain.created")]
    Created {
        captain: CaptainId,
        project: ProjectId,
        name: String,
        /// The thread it was promoted from, when it was.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<ThreadId>,
    },
    #[serde(rename = "captain.configured")]
    Configured {
        captain: CaptainId,
        name: String,
        settings: Settings,
        runs_on: RunsOn,
    },
    #[serde(rename = "captain.repositories_changed")]
    RepositoriesChanged {
        captain: CaptainId,
        projects: Vec<ProjectId>,
        revision: u64,
    },
    #[serde(rename = "captain.archived")]
    Archived { captain: CaptainId },
    #[serde(rename = "captain.restored")]
    Restored { captain: CaptainId },
    #[serde(rename = "captain.demoted")]
    Demoted {
        captain: CaptainId,
        thread: Option<ThreadId>,
    },
    #[serde(rename = "captain.deleted")]
    Deleted { captain: CaptainId },
    /// An orchestrator thread took over: the first, or a fresh one after rotation.
    #[serde(rename = "captain.started")]
    Started {
        captain: CaptainId,
        thread: ThreadId,
        machine: MachineId,
        reason: String,
    },
    #[serde(rename = "captain.tripped")]
    Tripped { captain: CaptainId, alert: Alert },
    #[serde(rename = "captain.reset")]
    Reset { captain: CaptainId },
    #[serde(rename = "captain.crew_joined")]
    CrewJoined { captain: CaptainId, thread: ThreadId },
    #[serde(rename = "captain.crew_released")]
    CrewReleased { captain: CaptainId, thread: ThreadId },
    #[serde(rename = "captain.drive_written")]
    DriveWritten {
        captain: CaptainId,
        path: String,
        revision: u64,
        actor: Actor,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captain_commands_ride_the_top_level_command_and_paths_stay_in_the_drive() {
        let command = crate::Command::Captain(Command::Create {
            repositories: Vec::new(),
            captain: "c1".into(),
            project: "p1".into(),
            name: "Parity".into(),
            settings: Default::default(),
            runs_on: RunsOn::Machines {
                machines: vec!["sat-2".into()],
            },
        });
        let wire = serde_json::to_value(&command).unwrap();
        assert_eq!(wire["command"], "captain.create");
        assert_eq!(wire["runs_on"]["on"], "machines");
        assert_eq!(serde_json::from_value::<crate::Command>(wire).unwrap(), command);
        for good in [
            "AGENTS.md",
            "CREW.md",
            "skills/review.md",
            "reports/2026-12-11.md",
        ] {
            assert!(check_path(good).is_ok(), "{good}");
        }
        for bad in [
            "../x.md",
            "skills/../AGENTS.md",
            "skills/.md",
            "skills/a/b.md",
            "other/x.md",
            "README.md",
            "skills/x.txt",
            "/AGENTS.md",
        ] {
            assert!(check_path(bad).is_err(), "{bad}");
        }
        assert!(crew_reads("CREW.md") && crew_reads("skills/x.md") && !crew_reads("NOTES.md"));
    }
}
