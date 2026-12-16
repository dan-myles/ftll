//! Issues agents file (I1): friction a worker hit while it worked, written once, deduplicated and
//! triaged by a person or a captain. Not Board tasks (project work an orchestrator assigns), and
//! not GitHub issues (`crate::issues`, N3): these stay on the commander.
//!
//! Agents file them with the `ftll_issue` tool. People read and triage them with `feedback.*`.
//! The context of a report (the machine and its health, the checkout, the thread, the backend and
//! model) is filled in by FTLL, never by the agent, and the conversation is never attached.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{MachineId, Millis, ProjectId, ThreadId};

/// The problem in one line.
pub const MAX_TITLE: usize = 200;
/// What the agent was trying to do.
pub const MAX_INTENT: usize = 1000;
/// What it tried and what happened, errors quoted verbatim.
pub const MAX_DETAILS: usize = 8000;
/// What got it past the problem.
pub const MAX_WORKAROUND: usize = 4000;
/// One comment.
pub const MAX_COMMENT: usize = 4000;
/// Tags on one issue, and the longest tag.
pub const MAX_TAGS: usize = 8;
pub const MAX_TAG: usize = 32;
/// The most issues one list returns.
pub const MAX_LIST: u32 = 100;
/// The most reports and comments a detail shows (the newest).
pub const MAX_SHOWN: usize = 50;

/// Where an issue stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Filed, not looked at yet.
    Triage,
    Todo,
    InProgress,
    Blocked,
    Closed,
}

impl Status {
    pub const ALL: [Status; 5] = [
        Status::Triage,
        Status::Todo,
        Status::InProgress,
        Status::Blocked,
        Status::Closed,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Status::Triage => "triage",
            Status::Todo => "todo",
            Status::InProgress => "in_progress",
            Status::Blocked => "blocked",
            Status::Closed => "closed",
        }
    }

    pub fn parse(text: &str) -> Option<Status> {
        Status::ALL.into_iter().find(|status| status.name() == text)
    }

    pub fn is_open(self) -> bool {
        self != Status::Closed
    }
}

/// 0 urgent, 1 high, 2 medium, 3 low.
pub type Priority = u8;
/// The lowest priority.
pub const LOWEST: Priority = 3;

/// The checkout a calling thread works in, as its satellite reads it when it forwards an
/// `ftll_issue` call. Set by the satellite, never from the agent's arguments.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Checkout {
    pub workspace: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// HEAD's commit, abbreviated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

/// One report of an issue: who hit it, where, and when. An issue reported twice has two.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub thread: ThreadId,
    pub project: ProjectId,
    pub machine: MachineId,
    /// The agent harness: `opencode`.
    pub backend: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The named swarm whose thread it was, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captain: Option<String>,
    /// The machine's health at that moment, in a line: "online, opencode 2.4.6 healthy".
    pub health: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkout: Option<Checkout>,
    /// It came with a workaround.
    pub workaround: bool,
    pub at: Millis,
}

impl Report {
    /// "big-pickle on studio": the model, or the backend, on the machine.
    pub fn who(&self) -> String {
        let model = self
            .model
            .as_deref()
            .map(|model| model.rsplit('/').next().unwrap_or(model))
            .unwrap_or(&self.backend);
        format!("{model} on {}", self.machine)
    }
}

/// A comment, by a person or an agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    /// "you", or the agent's [`Report::who`].
    pub author: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    pub body: String,
    /// It says how to get past the problem.
    pub workaround: bool,
    pub at: Millis,
}

/// The Board task an issue was made into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskLink {
    pub project: ProjectId,
    pub seq: u64,
    /// The task is done: the issue's page offers to close the issue.
    #[serde(default)]
    pub done: bool,
}

/// The Chief's assignment. A thread appears only after its satellite has created it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Cleanup {
    Activation { entry: String },
    Queued,
    Fixing { thread: ThreadId },
    Fixed { thread: ThreadId, pr: String },
    NeedsYou { entry: String },
}

/// Counts across the whole commander, independent of the five titles in Today.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CleanupCounts {
    pub activation: u32,
    pub queued: u32,
    pub fixing: u32,
    pub fixed: u32,
    pub needs_you: u32,
}

/// An issue as a list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub seq: u64,
    pub title: String,
    pub status: Status,
    pub priority: Priority,
    pub tags: Vec<String>,
    /// Who reported it first: [`Report::who`].
    pub reporter: String,
    pub reports: u32,
    pub comments: u32,
    /// A report or comment says how to get past it.
    pub has_workaround: bool,
    pub created: Millis,
    pub updated: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskLink>,
    /// Merged into this issue, which carries its reports now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_into: Option<u64>,
    pub project: ProjectId,
    pub automatic_cleanup: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup: Option<Cleanup>,
}

/// An issue in full.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    #[serde(flatten)]
    pub summary: Summary,
    pub intent: String,
    pub details: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workaround: Option<String>,
    /// Its reports: the newest [`MAX_SHOWN`], newest first. (The summary counts them all.)
    pub filed: Vec<Report>,
    /// Its comments: the newest [`MAX_SHOWN`], oldest first.
    pub discussion: Vec<Comment>,
}

/// Which issues a list holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    #[default]
    Open,
    Closed,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    Newest,
    /// Most urgent first, then newest.
    Priority,
}

/// A list's filters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Query {
    #[serde(default)]
    pub scope: Scope,
    /// Only these statuses; none means every status in `scope`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub statuses: Vec<Status>,
    /// Words in the title, intent, details or tags.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Only issues with a workaround.
    #[serde(default)]
    pub workarounds: bool,
    #[serde(default)]
    pub sort: Sort,
    pub limit: u32,
    #[serde(default)]
    pub offset: u32,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            scope: Scope::Open,
            statuses: Vec::new(),
            text: String::new(),
            workarounds: false,
            sort: Sort::Newest,
            limit: 50,
            offset: 0,
        }
    }
}

/// The counts beside a list: by scope, by status (open and closed both), and the side panel.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Stats {
    pub open: u32,
    pub closed: u32,
    /// Issues per status.
    pub statuses: BTreeMap<String, u32>,
    /// Reports of open issues, by model (or backend) and by machine, most first.
    pub by_model: Vec<(String, u32)>,
    pub by_machine: Vec<(String, u32)>,
    pub reports: u32,
    /// Open issues with a workaround.
    pub with_workaround: u32,
    /// Open issues per priority, urgent first.
    pub priorities: [u32; 4],
    /// Tags of open issues, most used first.
    pub tags: Vec<(String, u32)>,
}

/// A page of issues.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub query: Query,
    pub issues: Vec<Summary>,
    /// How many match the query in all.
    pub total: u32,
    pub stats: Stats,
}

/// A person's (or a captain's) change to an issue.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Triage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// Replaces the tags.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
}

/// App to commander. Reading needs `read`; triage and comments `operate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Replies [`Reply::Page`].
    #[serde(rename = "feedback.list")]
    List { query: Query },
    /// Replies [`Reply::Issue`].
    #[serde(rename = "feedback.get")]
    Get { seq: u64 },
    /// Replies [`Reply::Issue`].
    #[serde(rename = "feedback.triage")]
    Triage { seq: u64, triage: Triage },
    /// Replies [`Reply::Issue`].
    #[serde(rename = "feedback.comment")]
    Comment {
        seq: u64,
        body: String,
        #[serde(default)]
        workaround: bool,
    },
    /// Moves `seq`'s reports and comments onto `into` and closes `seq`. Replies [`Reply::Issue`]
    /// with `into`.
    #[serde(rename = "feedback.merge")]
    Merge { seq: u64, into: u64 },
    /// A person's control over automatic work in the reporting repository. Replies Accepted.
    #[serde(rename = "feedback.cleanup")]
    Cleanup { project: ProjectId, enabled: bool },
    /// Makes `seq` a task on `project`'s Board, linked both ways; once per issue. Replies
    /// [`Reply::Issue`].
    #[serde(rename = "feedback.task")]
    Task { seq: u64, project: ProjectId },
}

impl Command {
    pub fn changes(&self) -> bool {
        !matches!(self, Command::List { .. } | Command::Get { .. })
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Command::List { query } if query.text.len() > MAX_TITLE => Err("search text is too long".into()),
            Command::Triage { triage, .. } => check_triage(triage),
            Command::Comment { body, .. } => check_text("comment", body, MAX_COMMENT),
            Command::Merge { seq, into } if seq == into => Err("an issue can't be merged into itself".into()),
            _ => Ok(()),
        }
    }
}

/// Checks a field's length (in characters) and that it isn't blank.
pub fn check_text(what: &str, text: &str, max: usize) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err(format!("`{what}` is empty"));
    }
    let chars = text.chars().count();
    if chars > max {
        return Err(format!("`{what}` is {chars} characters; the most is {max}"));
    }
    Ok(())
}

/// Tags as kept: lowercase, trimmed, deduplicated, at most [`MAX_TAGS`] of [`MAX_TAG`] characters.
pub fn tags(tags: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for tag in tags {
        let tag = tag.trim().to_lowercase();
        if tag.is_empty() {
            continue;
        }
        if tag.chars().count() > MAX_TAG || tag.chars().any(char::is_whitespace) {
            return Err(format!(
                "a tag is one word of at most {MAX_TAG} characters: {tag:?}"
            ));
        }
        if !out.contains(&tag) {
            out.push(tag);
        }
    }
    if out.len() > MAX_TAGS {
        return Err(format!("at most {MAX_TAGS} tags"));
    }
    Ok(out)
}

fn check_triage(triage: &Triage) -> Result<(), String> {
    if triage.priority.is_some_and(|priority| priority > LOWEST) {
        return Err("priority is 0 (urgent) to 3 (low)".into());
    }
    if let Some(list) = &triage.tags {
        tags(list)?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "feedback.page")]
    Page(Box<Page>),
    #[serde(rename = "feedback.issue")]
    Issue(Box<Issue>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_round_trip_through_the_untagged_reply() {
        let page = Page {
            query: Query::default(),
            issues: Vec::new(),
            total: 0,
            stats: Stats::default(),
        };
        let issue = Issue {
            summary: Summary {
                seq: 1,
                title: "t".into(),
                status: Status::Triage,
                priority: 2,
                tags: vec!["ci".into()],
                reporter: "m on s".into(),
                reports: 1,
                comments: 0,
                has_workaround: false,
                created: 1,
                updated: 2,
                task: None,
                merged_into: None,
                project: "p".into(),
                automatic_cleanup: true,
                cleanup: None,
            },
            intent: "i".into(),
            details: "d".into(),
            workaround: None,
            filed: Vec::new(),
            discussion: Vec::new(),
        };
        for reply in [Reply::Page(Box::new(page)), Reply::Issue(Box::new(issue))] {
            let reply = crate::Reply::Feedback(reply);
            let text = serde_json::to_string(&reply).unwrap();
            let back: crate::Reply = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
            assert_eq!(back, reply);
        }
    }
}
