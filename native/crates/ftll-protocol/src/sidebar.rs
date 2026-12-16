//! Where threads and projects sit in the sidebar, and thread search.
//!
//! These rules run in two places, the daemon's projections and every client's fold, so they live
//! here as methods instead of being written twice.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{ProjectId, ThreadId, TurnItemId};
use crate::model::{RunOutcome, ThreadStatus};

/// Which section of the sidebar a thread is in. A thread is in exactly one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "shelf", rename_all = "snake_case")]
pub enum Shelf {
    #[default]
    Active,
    Pinned,
    /// Done for now. New activity brings it back.
    Settled,
    /// Hidden until `until`, or until woken when `None`. New activity wakes it early.
    Snoozed {
        until: Option<Millis>,
    },
    /// Out of the sidebar and search until unarchived.
    Archived,
}

impl Shelf {
    /// Whether the thread shows among a project's working threads.
    pub fn is_open(self) -> bool {
        matches!(self, Shelf::Active | Shelf::Pinned)
    }
}

/// Where a thread sits: its shelf and its dragged position on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Placement {
    #[serde(default)]
    pub shelf: Shelf,
    /// Position set by dragging, lowest first. Threads without one sit above ranked ones, newest
    /// activity first, so a new or reawakened thread shows at the top.
    #[serde(default)]
    pub rank: Option<u32>,
}

/// Who owns a thread's title. The backend's titles apply only while it is `Auto`; once FTLL writes
/// one (a rename, a regenerated title it applied, a fork's name), the title is the user's and the
/// backend is made to match it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleSource {
    #[default]
    Auto,
    User,
}

/// What the backend driving a thread can do for it beyond the basics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Abilities {
    #[serde(default)]
    pub generate_title: bool,
    #[serde(default)]
    pub fork: bool,
    /// The thread's messages were sent before FTLL recorded the backend's ids for them, so it can't
    /// be forked at an exact point.
    #[serde(default)]
    pub predates_forks: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ThreadSidebar {
    #[serde(default)]
    pub shelf: Shelf,
    #[serde(default)]
    pub rank: Option<u32>,
    /// The agent produced output the user hasn't looked at.
    #[serde(default)]
    pub unread: bool,
    /// Runs finished so far. A read names the count it saw, so it never clears a newer reply.
    #[serde(default)]
    pub finished: u64,
    /// When the thread was last placed (pinned, settled, woken, restored). Auto-settle counts
    /// idleness from here as well as from activity, so an unsettled thread stays put.
    #[serde(default)]
    pub placed_at: Option<Millis>,
    /// Counts renames, so a generated title can't replace one chosen after it was asked for.
    #[serde(default)]
    pub title_revision: u64,
    #[serde(default)]
    pub title_source: TitleSource,
    /// Counts placements (shelf or rank changes, by anyone), so an undo applies only to the change
    /// it reverses.
    #[serde(default)]
    pub placement_revision: u64,
    #[serde(default)]
    pub can: Abilities,
}

// Thread groups (N1)
/// The longest group name, in characters.
pub const MAX_GROUP: usize = 60;

/// A group name as stored: trimmed, inner runs of space made one; `None` for a name with
/// nothing in it. Too long is an error, in words.
pub fn group_name(name: &str) -> Result<Option<String>, String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Ok(None);
    }
    if name.chars().count() > MAX_GROUP {
        return Err(format!("A group's name is at most {MAX_GROUP} characters"));
    }
    if name.chars().any(char::is_control) {
        return Err("A group's name is plain text".into());
    }
    Ok(Some(name))
}

impl ThreadSidebar {
    pub fn placement(&self) -> Placement {
        Placement {
            shelf: self.shelf,
            rank: self.rank,
        }
    }

    pub fn place(&mut self, place: Placement, at: Millis) {
        self.shelf = place.shelf;
        self.rank = place.rank;
        self.placed_at = Some(at);
        self.placement_revision += 1;
    }

    pub fn set_rank(&mut self, rank: u32) {
        self.rank = Some(rank);
        self.placement_revision += 1;
    }

    /// New activity (a message, a failure, a question) brings a settled or snoozed thread back to
    /// the top of the list.
    pub fn wake(&mut self) {
        if matches!(self.shelf, Shelf::Settled | Shelf::Snoozed { .. }) {
            self.shelf = Shelf::Active;
            self.rank = None;
            self.placement_revision += 1;
        }
    }

    /// What a finished run does to the thread's place: the reply is unread, and a failure wakes it.
    pub fn run_finished(&mut self, outcome: &RunOutcome) {
        self.finished += 1;
        self.unread = true;
        if matches!(outcome, RunOutcome::Failed { .. }) {
            self.wake();
        }
    }

    /// Clears unread if the reader saw every finished run. True when it changed.
    pub fn mark_read(&mut self, through: u64) -> bool {
        let clears = self.unread && through >= self.finished;
        if clears {
            self.unread = false;
        }
        clears
    }

    /// The last time the user or the agent did anything with the thread.
    pub fn last_touched(&self, updated_at: Millis) -> Millis {
        self.placed_at.map_or(updated_at, |placed| placed.max(updated_at))
    }
}

impl ThreadStatus {
    /// A thread's status once a run ends this way.
    pub fn after(outcome: &RunOutcome) -> Self {
        match outcome {
            RunOutcome::Completed => ThreadStatus::Idle,
            RunOutcome::Interrupted { .. } => ThreadStatus::Interrupted,
            RunOutcome::Failed { .. } => ThreadStatus::Failed,
        }
    }

    /// Whether a run is going, including one waiting on the user. Failed and interrupted threads
    /// are stopped, so this lists what counts rather than excluding idle.
    pub fn is_running(self) -> bool {
        matches!(
            self,
            ThreadStatus::Running | ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProjectSidebar {
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub archived: bool,
    /// Older events only recorded the flag. Keep the date unknown for those.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<crate::Millis>,
    /// A folder the daemon made for a thread started without a project. Its threads list under
    /// Scratch until it's turned into a project.
    #[serde(default)]
    pub scratch: bool,
    // Project identity (N1)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<ProjectIcon>,
    /// Unset on projects from before colours and when the user clears the choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<ProjectColor>,
}

/// Project colours are names so each appearance can supply its own swatches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectColor {
    Mint,
    Blue,
    Coral,
    Gold,
    Mauve,
    Gray,
}

/// A project mark from FTLL's icon set, independent of the folder's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectIcon {
    Branch,
    Web,
    Terminal,
    Server,
    Docs,
    Bot,
    Tools,
}

/// Keep project names on one line in the sidebar, menus and hub.
pub fn project_name(name: &str) -> Result<&str, &'static str> {
    let name = name.trim();
    if name.is_empty() || name.chars().any(char::is_control) || name.chars().count() > 100 {
        return Err("Use a single line of 1 to 100 characters.");
    }
    Ok(name)
}

/// One thread that matched a search.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub thread: ThreadId,
    pub project: ProjectId,
    pub title: String,
    /// The best matching passage from the thread's messages, or `None` when only the title matched.
    pub snippet: Option<String>,
    /// The message the snippet came from.
    pub item: Option<TurnItemId>,
    // Thread extras (U4)
    /// What matched best.
    #[serde(default)]
    pub field: SearchField,
    /// The matched words in `title`, as byte ranges.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub title_marks: Vec<[u32; 2]>,
    /// The matched words in `snippet`, as byte ranges; for a branch or pull request match, the
    /// snippet is that text.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<[u32; 2]>,
    /// The machine the thread runs on, filled by a commander.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<crate::ids::MachineId>,
}

// Thread extras (U4)
/// Which part of a thread a search hit matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchField {
    #[default]
    Title,
    Branch,
    PullRequest,
    Message,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_wakes_settled_and_snoozed_threads_to_the_top_but_leaves_pins() {
        for shelf in [Shelf::Settled, Shelf::Snoozed { until: Some(5) }] {
            let mut place = ThreadSidebar {
                shelf,
                rank: Some(3),
                ..ThreadSidebar::default()
            };
            place.wake();
            assert_eq!(
                place.placement(),
                Placement::default(),
                "a woken thread goes to the top"
            );
        }
        let mut pinned = ThreadSidebar {
            shelf: Shelf::Pinned,
            rank: Some(1),
            ..ThreadSidebar::default()
        };
        pinned.wake();
        assert_eq!(
            pinned.placement(),
            Placement {
                shelf: Shelf::Pinned,
                rank: Some(1)
            }
        );
    }

    #[test]
    fn a_finished_run_is_unread_and_only_a_failure_wakes_a_snoozed_thread() {
        let snoozed = ThreadSidebar {
            shelf: Shelf::Snoozed { until: None },
            ..ThreadSidebar::default()
        };
        let mut done = snoozed;
        done.run_finished(&RunOutcome::Completed);
        assert!(done.unread);
        assert_eq!(done.shelf, snoozed.shelf);

        let mut failed = snoozed;
        failed.run_finished(&RunOutcome::Failed {
            message: "boom".into(),
        });
        assert_eq!(failed.shelf, Shelf::Active);
        assert_eq!(
            ThreadStatus::after(&RunOutcome::Failed {
                message: "boom".into()
            }),
            ThreadStatus::Failed
        );
    }

    #[test]
    fn a_read_clears_only_the_replies_its_reader_saw() {
        let mut place = ThreadSidebar::default();
        place.run_finished(&RunOutcome::Completed);
        place.run_finished(&RunOutcome::Completed);
        assert!(
            !place.mark_read(1),
            "a reader who saw one reply doesn't clear the second"
        );
        assert!(place.unread);
        assert!(place.mark_read(2));
        assert!(!place.unread);
    }

    #[test]
    fn stopped_threads_are_not_running() {
        let running: Vec<ThreadStatus> = [
            ThreadStatus::Idle,
            ThreadStatus::Running,
            ThreadStatus::NeedsApproval,
            ThreadStatus::NeedsInput,
            ThreadStatus::Failed,
            ThreadStatus::Interrupted,
        ]
        .into_iter()
        .filter(|s| s.is_running())
        .collect();
        assert_eq!(
            running,
            [
                ThreadStatus::Running,
                ThreadStatus::NeedsApproval,
                ThreadStatus::NeedsInput
            ]
        );
    }

    #[test]
    fn placing_counts_as_a_touch_for_auto_settle() {
        let mut place = ThreadSidebar::default();
        assert_eq!(place.last_touched(10), 10);
        place.place(Placement::default(), 50);
        assert_eq!(place.last_touched(10), 50);
    }

    #[test]
    fn threads_stored_before_the_sidebar_existed_still_read() {
        let place: ThreadSidebar = serde_json::from_str("{}").unwrap();
        assert_eq!(place, ThreadSidebar::default());
        let snoozed = serde_json::to_string(&Shelf::Snoozed { until: Some(9) }).unwrap();
        assert_eq!(snoozed, r#"{"shelf":"snoozed","until":9}"#);
    }
}
