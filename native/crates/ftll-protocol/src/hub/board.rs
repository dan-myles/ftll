//! A project's Board (`docs/COMMANDER.md` §3.3): tasks with a per-project `#seq`, priority,
//! labels and dependencies; leases a worker claims, renews and releases; a review state with a
//! round cap only a person lifts; and channels of posts.
//!
//! Agents reach it through the `project_board` tool; people through [`Command`]s and
//! [`crate::Request::SubscribeBoard`], which sends one [`BoardPage`]: the page of tasks or posts a
//! [`BoardView`] asks for, its facet counts, and the task it has open. Large boards stay cheap:
//! the commander answers a page at a time, never the whole board.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{MachineId, ProjectId, ThreadId};

/// The most characters of a task's title.
pub const MAX_TITLE: usize = 200;
/// The most bytes of a task's body, a result or a post.
pub const MAX_BODY: usize = 8 * 1024;
/// The most labels a task has, and the most characters of each.
pub const MAX_LABELS: usize = 10;
pub const MAX_LABEL: usize = 40;
/// The most tasks one task depends on.
pub const MAX_DEPS: usize = 20;
/// The most artifacts one task links (S5).
pub const MAX_TASK_ARTIFACTS: usize = 16;
/// The most tasks a project's Board holds.
pub const MAX_TASKS: u64 = 100_000;
/// The most tasks or posts one page carries.
pub const MAX_PAGE: u32 = 200;
/// How long a lease lasts when the claim doesn't say, and the bounds on what it may say.
pub const LEASE_MS: i64 = 30 * 60 * 1000;
pub const MIN_LEASE_MS: i64 = 60 * 1000;
pub const MAX_LEASE_MS: i64 = 4 * 60 * 60 * 1000;
/// Review rounds a task gets before a person must grant another.
pub const REVIEW_CAP: u32 = 2;
/// The channel a post goes to when it names none.
pub const GENERAL: &str = "general";
/// How a Board notice to an agent (a mention, an answer, a granted round) opens and closes, so
/// the app can tell it from a person's message.
pub const NOTICE_OPEN: &str = "<ftll-board>";
pub const NOTICE_CLOSE: &str = "</ftll-board>";
/// The most characters of a channel's name.
pub const MAX_CHANNEL: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Todo,
    InProgress,
    InReview,
    Done,
    Cancelled,
}

impl TaskStatus {
    pub const ALL: [TaskStatus; 5] = [
        TaskStatus::Todo,
        TaskStatus::InProgress,
        TaskStatus::InReview,
        TaskStatus::Done,
        TaskStatus::Cancelled,
    ];

    pub fn name(self) -> &'static str {
        match self {
            TaskStatus::Todo => "todo",
            TaskStatus::InProgress => "in_progress",
            TaskStatus::InReview => "in_review",
            TaskStatus::Done => "done",
            TaskStatus::Cancelled => "cancelled",
        }
    }

    pub fn parse(text: &str) -> Option<TaskStatus> {
        TaskStatus::ALL.into_iter().find(|s| s.name() == text)
    }

    /// How a person reads it.
    pub fn words(self) -> &'static str {
        match self {
            TaskStatus::Todo => "To do",
            TaskStatus::InProgress => "In progress",
            TaskStatus::InReview => "In review",
            TaskStatus::Done => "Done",
            TaskStatus::Cancelled => "Cancelled",
        }
    }

    /// Done or cancelled: nothing more happens to it, and it blocks no one.
    pub fn settled(self) -> bool {
        matches!(self, TaskStatus::Done | TaskStatus::Cancelled)
    }
}

/// A worker's hold on a task, until `until` unless renewed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    pub thread: ThreadId,
    pub machine: MachineId,
    /// The holder's title, as its mirror had it when it claimed.
    #[serde(default)]
    pub title: String,
    pub until: Millis,
}

/// A task in review, or that was: what it is reviewed as, and how many rounds it took.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Review {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<String>,
    /// Rounds so far: each move into review is one.
    pub round: u32,
    /// Rounds allowed: [`REVIEW_CAP`] plus what people granted.
    pub cap: u32,
    /// A worker asked for a round past the cap: it waits on a person's grant.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting: bool,
    /// Identifies a particular request for another round, even at an unchanged cap.
    #[serde(default)]
    pub ask: u64,
}

/// The most waiting items a [`Summary`] lists.
pub const SUMMARY_ITEMS: usize = 20;

/// Something on a Board only a person can settle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "waiting", rename_all = "snake_case")]
pub enum Waiting {
    /// Task `seq` wants a review round past its cap: [`Command::ReviewGrant`] settles it.
    Grant { seq: u64, title: String },
    /// A question or review post no agent was asked: a [`Command::Post`] answering it settles it.
    Post {
        post: u64,
        kind: PostKind,
        author: String,
        body: String,
    },
}

/// A Board in brief, on its [`crate::hub::Hub`]: what on it waits on the user, so every client's
/// count of what waits on you includes it, whether its Board is open or not.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Summary {
    /// How many things wait on the user.
    #[serde(default)]
    pub waiting: u32,
    /// The oldest of them, at most [`SUMMARY_ITEMS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Waiting>,
}

/// One task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub seq: u64,
    pub title: String,
    pub status: TaskStatus,
    /// 0 (urgent) to 3 (low).
    pub priority: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// The `#seq`s it depends on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<u64>,
    /// Some dependency isn't done: it can't be claimed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blocked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<Lease>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
    pub created_at: Millis,
    pub updated_at: Millis,
    // S5: tasks link artifacts
    /// The swarm's artifacts it links, by slug, sorted. A slug may name one not published yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<String>,
}

/// An artifact a task links, as its detail shows it (S5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedArtifact {
    pub slug: String,
    /// Its title, once it is published.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// A task named by another's detail: its `#seq`, title and status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskRef {
    pub seq: u64,
    pub title: String,
    pub status: TaskStatus,
}

/// One task with everything its detail shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskDetail {
    pub task: Task,
    #[serde(default)]
    pub body: String,
    /// What its worker said it came to, when it finished or failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    /// Who made it: a person, or an agent's thread title.
    pub creator: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends_on: Vec<TaskRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependents: Vec<TaskRef>,
    // S5
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<LinkedArtifact>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostKind {
    Note,
    Status,
    Decision,
    Handoff,
    Question,
    Review,
}

impl PostKind {
    pub const ALL: [PostKind; 6] = [
        PostKind::Note,
        PostKind::Status,
        PostKind::Decision,
        PostKind::Handoff,
        PostKind::Question,
        PostKind::Review,
    ];

    pub fn name(self) -> &'static str {
        match self {
            PostKind::Note => "note",
            PostKind::Status => "status",
            PostKind::Decision => "decision",
            PostKind::Handoff => "handoff",
            PostKind::Question => "question",
            PostKind::Review => "review",
        }
    }

    pub fn parse(text: &str) -> Option<PostKind> {
        PostKind::ALL.into_iter().find(|k| k.name() == text)
    }
}

/// One post in a channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Post {
    pub id: u64,
    pub channel: String,
    pub kind: PostKind,
    /// The agent's thread, or `None` for a person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// Who wrote it, as a person reads it.
    pub author: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<u64>,
    /// Threads it mentioned, each told of it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<ThreadId>,
    /// A question or review request no agent was named for: it waits on a person.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting: bool,
    pub at: Millis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tab {
    #[default]
    Tasks,
    Posts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    /// Most urgent first, then oldest.
    #[default]
    Priority,
    Newest,
    /// Most recently changed first.
    Updated,
}

impl BoardView {
    /// `project`'s tasks by priority, the first page of `limit`.
    pub fn tasks(project: ProjectId, limit: u32) -> Self {
        Self {
            project,
            tab: Tab::Tasks,
            labels: Vec::new(),
            status: None,
            sort: Sort::Priority,
            channel: None,
            offset: 0,
            limit,
            open: None,
        }
    }
}

impl Sort {
    pub const ALL: [Sort; 3] = [Sort::Priority, Sort::Newest, Sort::Updated];
}

/// What a client looks at: one project's tasks or posts, filtered, sorted and paged, with one
/// task open.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BoardView {
    pub project: ProjectId,
    #[serde(default)]
    pub tab: Tab,
    /// Tasks carrying every one of these labels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<TaskStatus>,
    #[serde(default)]
    pub sort: Sort,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(default)]
    pub offset: u32,
    /// At most [`MAX_PAGE`].
    pub limit: u32,
    /// The task whose detail rides along.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<u64>,
}

/// How many tasks carry a label, under the view's other filters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelCount {
    pub label: String,
    pub count: u32,
}

/// What [`crate::Request::SubscribeBoard`] sends: the view it answers, and its page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardPage {
    pub view: BoardView,
    /// Tasks (or posts) matching the view, beyond this page too.
    pub total: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<Task>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub posts: Vec<Post>,
    /// Every label on the project's tasks with its count under the view's status filter, most used
    /// first (at most 50).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<LabelCount>,
    /// Tasks by status, the whole board.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub counts: Vec<(TaskStatus, u32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<TaskDetail>,
    /// Questions and review rounds waiting on a person.
    #[serde(default)]
    pub waiting: u32,
}

/// Board commands a person sends the commander; each answers [`crate::Reply::Accepted`]. What
/// changed arrives on [`crate::Request::SubscribeBoard`]. Agents use `project_board` instead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    #[serde(rename = "board.task_create")]
    TaskCreate {
        project: ProjectId,
        title: String,
        #[serde(default)]
        body: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        priority: Option<u8>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        labels: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        depends_on: Vec<u64>,
        /// The swarm's artifacts it links, by slug (S5).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        artifacts: Vec<String>,
    },
    /// Move a task: a person may cancel it, reopen it (to do) or mark it done.
    #[serde(rename = "board.task_set_status")]
    TaskSetStatus {
        project: ProjectId,
        seq: u64,
        status: TaskStatus,
    },
    /// Let a task go one more review round past its cap. Only a person can.
    #[serde(rename = "board.review_grant")]
    ReviewGrant { project: ProjectId, seq: u64, ask: u64 },
    /// Return this revision for changes, with a review note. Does not grant another round.
    #[serde(rename = "board.review_changes")]
    ReviewChanges {
        project: ProjectId,
        seq: u64,
        expected_round: u32,
        expected_ask: u64,
        expected_updated: Millis,
        body: String,
    },
    #[serde(rename = "board.post")]
    Post {
        project: ProjectId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<String>,
        /// `post_kind` on the wire: `Request`'s own tag is `kind`, and a command's fields sit
        /// beside it in one object (S5).
        #[serde(rename = "post_kind")]
        kind: PostKind,
        body: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        task: Option<u64>,
        /// The waiting post this answers: it no longer waits.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answers: Option<u64>,
    },
}

impl Command {
    pub fn project(&self) -> &ProjectId {
        match self {
            Command::TaskCreate { project, .. }
            | Command::TaskSetStatus { project, .. }
            | Command::ReviewGrant { project, .. }
            | Command::ReviewChanges { project, .. }
            | Command::Post { project, .. } => project,
        }
    }
}

/// Who did something on the Board, in the commander's log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Actor {
    User,
    Agent {
        thread: ThreadId,
        machine: MachineId,
    },
    /// The commander itself: a lease running out.
    System,
}

/// What happened on a Board, in the commander's log. The Board's live state is the commander's
/// tables, served a page at a time on `subscribe_board`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {
    #[serde(rename = "board.task_created")]
    TaskCreated { project: ProjectId, seq: u64, by: Actor },
    /// A task's status moved.
    #[serde(rename = "board.task_moved")]
    TaskMoved {
        project: ProjectId,
        seq: u64,
        from: TaskStatus,
        to: TaskStatus,
        by: Actor,
    },
    /// Its last open dependency settled: it can be claimed.
    #[serde(rename = "board.task_unblocked")]
    TaskUnblocked { project: ProjectId, seq: u64 },
    /// A lease ran out before its holder renewed or released it: the task is free again.
    #[serde(rename = "board.lease_expired")]
    LeaseExpired {
        project: ProjectId,
        seq: u64,
        thread: ThreadId,
    },
    #[serde(rename = "board.review_granted")]
    ReviewGranted { project: ProjectId, seq: u64, cap: u32 },
    #[serde(rename = "board.posted")]
    Posted {
        project: ProjectId,
        post: u64,
        kind: PostKind,
        by: Actor,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_commands_and_events_ride_the_top_level_ones_under_dotted_names() {
        let command = crate::Command::Board(Command::ReviewGrant {
            project: "p1".into(),
            seq: 3,
            ask: 1,
        });
        let wire = serde_json::to_value(&command).unwrap();
        assert_eq!(wire["command"], "board.review_grant");
        assert_eq!(serde_json::from_value::<crate::Command>(wire).unwrap(), command);
        let event = crate::Event::Board(Event::TaskMoved {
            project: "p1".into(),
            seq: 3,
            from: TaskStatus::InProgress,
            to: TaskStatus::InReview,
            by: Actor::Agent {
                thread: "t1".into(),
                machine: "m1".into(),
            },
        });
        let wire = serde_json::to_value(&event).unwrap();
        assert_eq!(wire["event"], "board.task_moved");
        assert_eq!(wire["by"]["kind"], "agent");
        assert_eq!(serde_json::from_value::<crate::Event>(wire).unwrap(), event);
    }
}
