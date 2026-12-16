//! A swarm's memory (unit H2, `docs/COMMANDER.md` §3.3): Markdown files the commander keeps per
//! project, every write a revision with its actor, any revision revertible.
//!
//! - `INSTRUCTIONS.md` (the UI's **Rules**): laws, written only by a user-signed revision.
//! - `MEMORY.md` (**Notes**): a lean index, with the open user requests `R-<n>`; only the commander
//!   opens, closes or reopens a request, and an agent's edit that drops an open request's line is
//!   refused.
//! - `facts/*.md`, `topics/*.md`, `episodic/*.md` (**Facts**, **Topics**, **Journal**).
//! - **Habits**: an agent proposes a behavioural rule; it sits on probation, is kept or dismissed,
//!   goes stale and is pruned, and only a person promotes it into `INSTRUCTIONS.md`.
//!
//! Agents reach memory through the `project_memory` tool; clients through [`Command`], answered
//! with a [`Reply`]. Wire names are dotted under `memory.`.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{ProjectId, ThreadId};

/// The rules file: laws, human-signed.
pub const RULES: &str = "INSTRUCTIONS.md";
/// The notes file: the index and the open requests.
pub const NOTES: &str = "MEMORY.md";
/// The folders under the memory root, each holding `*.md` files one level deep.
pub const FOLDERS: [&str; 3] = ["facts", "topics", "episodic"];
/// The most bytes one memory file may hold.
pub const MAX_FILE: usize = 64 * 1024;
/// The most bytes of a memory path.
pub const MAX_PATH: usize = 120;
/// The most files one project's memory holds.
pub const MAX_FILES: usize = 500;
/// The most bytes of a search query, and the most hits a search returns.
pub const MAX_QUERY: usize = 200;
pub const MAX_HITS: usize = 50;
/// Lines a paged read returns when the caller doesn't say, and the most it may ask for.
pub const READ_LINES: u32 = 200;
pub const READ_MAX: u32 = 1_000;
/// The most bytes of a habit's or a request's text.
pub const MAX_ITEM: usize = 500;
/// Habits on probation one project holds at most.
pub const MAX_PROBATION: usize = 50;
/// A habit on probation untouched this long is pruned.
pub const STALE: Millis = 14 * 24 * 60 * 60 * 1000;
/// Revisions a history returns at most.
pub const HISTORY: usize = 100;
/// The heading of `MEMORY.md`'s section of open requests.
pub const REQUESTS_HEADING: &str = "## Open requests";
/// The heading promoted habits go under in `INSTRUCTIONS.md`.
pub const HABITS_HEADING: &str = "## Habits";

/// Who made a revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Actor {
    /// A person, from a client: the only actor that may write the rules.
    User,
    /// The swarm's orchestrator.
    Pm,
    Captain,
    /// Any other thread of the project.
    Worker,
    /// Commander collected the result of a scratch job.
    Errand,
    Dream,
    /// The commander itself: the open requests section of `MEMORY.md`.
    System,
}

impl Actor {
    pub fn as_str(self) -> &'static str {
        match self {
            Actor::User => "user",
            Actor::Pm => "pm",
            Actor::Captain => "captain",
            Actor::Worker => "worker",
            Actor::Errand => "errand",
            Actor::Dream => "dream",
            Actor::System => "system",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "user" => Actor::User,
            "pm" => Actor::Pm,
            "captain" => Actor::Captain,
            "worker" => Actor::Worker,
            "errand" => Actor::Errand,
            "dream" => Actor::Dream,
            "system" => Actor::System,
            _ => return None,
        })
    }
}

/// Where a file sits, as the Memory tab groups them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Rules,
    Notes,
    Facts,
    Topics,
    Journal,
}

/// `path` as a memory file's path, or why it isn't one: `INSTRUCTIONS.md`, `MEMORY.md`, or
/// `<folder>/<name>.md` with a folder of [`FOLDERS`] and a name of letters, digits, `.`, `_` and
/// `-` that doesn't start with a dot. Nothing else: no `..`, no absolute path, no deeper folder.
pub fn check_path(path: &str) -> Result<Section, String> {
    if path.len() > MAX_PATH {
        return Err(format!("A memory path is at most {MAX_PATH} bytes."));
    }
    if path == RULES {
        return Ok(Section::Rules);
    }
    if path == NOTES {
        return Ok(Section::Notes);
    }
    let shape = || {
        format!(
            "`{path}` isn't a memory file. Use {RULES}, {NOTES}, or facts/, topics/ or episodic/ with a \
             name like `name.md` (letters, digits, `.`, `_`, `-`)."
        )
    };
    let Some((folder, name)) = path.split_once('/') else {
        return Err(shape());
    };
    let section = match folder {
        "facts" => Section::Facts,
        "topics" => Section::Topics,
        "episodic" => Section::Journal,
        _ => return Err(shape()),
    };
    let stem = name.strip_suffix(".md").ok_or_else(shape)?;
    let fine = !stem.is_empty()
        && !stem.starts_with('.')
        && !stem.contains("..")
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if fine { Ok(section) } else { Err(shape()) }
}

/// Whether `text` names request `id` (`R-<id>`, not the start of a longer number or word).
pub fn names_request(text: &str, id: u32) -> bool {
    let tag = format!("R-{id}");
    text.match_indices(&tag).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + tag.len()..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '-') && !after.is_some_and(|c| c.is_ascii_digit())
    })
}

/// One memory file, as it is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub path: String,
    pub section: Section,
    /// Its current revision: 1 for the first write, one more for each since.
    pub revision: u64,
    pub size: u64,
    pub actor: Actor,
    pub at: Millis,
}

/// One revision of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revision {
    pub revision: u64,
    pub actor: Actor,
    /// The thread whose agent wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    pub at: Millis,
    /// What the write was: "append", "edit", "write", "revert to 3", "promote habit 2".
    pub note: String,
    pub size: u64,
}

/// An open (or closed) user request, `R-<id>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserRequest {
    pub id: u32,
    pub text: String,
    pub open: bool,
    pub at: Millis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HabitState {
    Probation,
    Kept,
    Dismissed,
    /// In `INSTRUCTIONS.md`, by a person.
    Promoted,
    /// On probation too long untouched.
    Pruned,
}

/// A behavioural rule an agent proposed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Habit {
    pub id: u32,
    pub text: String,
    pub state: HabitState,
    pub actor: Actor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    pub at: Millis,
    pub updated: Millis,
}

/// What a person may do with a habit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HabitAction {
    Keep,
    Dismiss,
    /// Into `INSTRUCTIONS.md` under [`HABITS_HEADING`], as a user-signed revision.
    Promote,
}

/// A project's memory in brief, carried on its [`crate::hub::Hub`] so a client knows when to
/// read it again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Summary {
    /// Grows with every change to the project's memory: files, requests and habits.
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub files: u32,
    #[serde(default)]
    pub open_requests: u32,
    #[serde(default)]
    pub probation: u32,
}

/// Memory commands a client sends its commander. Each changes something only as the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Every file, request and habit. Replies [`Reply::Listing`].
    #[serde(rename = "memory.list")]
    List { project: ProjectId },
    /// A file's text now, or at `revision`. Replies [`Reply::File`].
    #[serde(rename = "memory.read")]
    Read {
        project: ProjectId,
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<u64>,
    },
    /// A file's revisions, newest first. Replies [`Reply::History`].
    #[serde(rename = "memory.history")]
    History { project: ProjectId, path: String },
    /// What `revision` changed, as a unified diff. Replies [`Reply::Diff`].
    #[serde(rename = "memory.diff")]
    Diff {
        project: ProjectId,
        path: String,
        revision: u64,
    },
    /// Replace a file's text, as the user. Refused with `Conflict` unless the file is still at
    /// `expected_revision` (0 for a new file). Replies [`Reply::Written`].
    #[serde(rename = "memory.write")]
    Write {
        project: ProjectId,
        path: String,
        text: String,
        expected_revision: u64,
    },
    /// Make a file's text what it was at `revision`, as a new user-signed revision. Replies
    /// [`Reply::Written`].
    #[serde(rename = "memory.revert")]
    Revert {
        project: ProjectId,
        path: String,
        revision: u64,
        expected_revision: u64,
    },
    /// Add a habit to probation. Replies [`Reply::Listing`].
    #[serde(rename = "memory.habit_add")]
    HabitAdd { project: ProjectId, text: String },
    /// Change a kept habit only if it still has the text the editor opened.
    #[serde(rename = "memory.habit_edit")]
    HabitEdit {
        project: ProjectId,
        habit: u32,
        expected_text: String,
        text: String,
    },
    /// Keep, dismiss or promote a habit. Replies [`Reply::Listing`].
    #[serde(rename = "memory.habit")]
    Habit {
        project: ProjectId,
        habit: u32,
        action: HabitAction,
    },
    /// Open a user request. Replies [`Reply::Listing`].
    #[serde(rename = "memory.request_open")]
    RequestOpen { project: ProjectId, text: String },
    /// Close request `R-<request>`, or reopen it with `open`. Replies [`Reply::Listing`].
    #[serde(rename = "memory.request_set")]
    RequestSet {
        project: ProjectId,
        request: u32,
        open: bool,
    },
}

impl Command {
    pub fn project(&self) -> &ProjectId {
        match self {
            Command::List { project }
            | Command::Read { project, .. }
            | Command::History { project, .. }
            | Command::Diff { project, .. }
            | Command::Write { project, .. }
            | Command::Revert { project, .. }
            | Command::HabitAdd { project, .. }
            | Command::HabitEdit { project, .. }
            | Command::Habit { project, .. }
            | Command::RequestOpen { project, .. }
            | Command::RequestSet { project, .. } => project,
        }
    }

    pub fn changes(&self) -> bool {
        !matches!(
            self,
            Command::List { .. } | Command::Read { .. } | Command::History { .. } | Command::Diff { .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "memory.listing")]
    Listing {
        project: ProjectId,
        summary: Summary,
        files: Vec<File>,
        requests: Vec<UserRequest>,
        habits: Vec<Habit>,
    },
    #[serde(rename = "memory.file")]
    File {
        project: ProjectId,
        path: String,
        /// 0 for a file never written.
        revision: u64,
        text: String,
    },
    #[serde(rename = "memory.history")]
    History {
        project: ProjectId,
        path: String,
        revisions: Vec<Revision>,
    },
    #[serde(rename = "memory.diff")]
    Diff {
        project: ProjectId,
        path: String,
        revision: u64,
        patch: String,
    },
    #[serde(rename = "memory.written")]
    Written {
        project: ProjectId,
        path: String,
        revision: u64,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_memory_files_are_paths() {
        assert_eq!(check_path("INSTRUCTIONS.md"), Ok(Section::Rules));
        assert_eq!(check_path("facts/test.md"), Ok(Section::Facts));
        assert_eq!(check_path("episodic/2026-12-10.md"), Ok(Section::Journal));
        for bad in [
            "../INSTRUCTIONS.md",
            "facts/../MEMORY.md",
            "facts/..md",
            "/etc/passwd",
            "facts/a/b.md",
            "facts/.hidden.md",
            "facts/a.txt",
            "notes/a.md",
            "facts/a b.md",
            "facts\\a.md",
            "",
        ] {
            assert!(check_path(bad).is_err(), "{bad}");
        }
        assert!(names_request("- R-3: ship", 3));
        assert!(!names_request("- R-31: ship", 3));
        assert!(!names_request("XR-3", 3));
        let wire =
            serde_json::to_value(crate::Command::Memory(Command::List { project: "p".into() })).unwrap();
        assert_eq!(wire["command"], "memory.list");
    }
}
