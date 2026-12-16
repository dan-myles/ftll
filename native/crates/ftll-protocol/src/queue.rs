//! The decision queue: everything waiting on the user, from every thread on every machine, in one
//! ordered list (`docs/COMMANDER.md` §3.8). The app shows it as the Inbox.
//!
//! The commander folds four sources into [`Entry`]s:
//! 1. swarm notices at `attention` or `urgent` ([`crate::hub::outbox`]),
//! 2. approval requests from any thread,
//! 3. questions: `ask_user`, and the agent harness's own question tool,
//! 4. system alerts: a swarm's breaker tripped, a machine offline with work queued for it, config
//!    that didn't apply.
//!
//! Clients follow it with [`crate::Request::SubscribeQueue`], which sends [`Queue`] whole. Each
//! entry names its source (thread, machine, project, swarm); answering it with
//! [`Command::Answer`] routes the answer to wherever it was asked. The first answer to an entry
//! wins on every device: the same answer again is accepted and does nothing, another is refused.
//!
//! Wire names are dotted under `queue.`.

mod decision;
pub use decision::{Decision, Diagram, Evidence, OptionChange};

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::hub::outbox::{Held, Level, Mode, Notice};
use crate::ids::{ApprovalId, MachineId, ProjectId, ThreadId};
use crate::model::ApprovalDecision;

/// The most entries a queue snapshot carries; the rest wait their turn.
pub const MAX_ENTRIES: usize = 500;
/// The most bytes in a typed answer.
pub const MAX_ANSWER: usize = 4 * 1024;
/// The most lines in each part of the catch-up brief.
pub const MAX_BRIEF: usize = 20;

/// What kind of thing an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// An agent asks before it acts.
    Approval,
    /// An agent asks the user something.
    Question,
    /// A swarm tells or asks the user something.
    Notice,
    /// FTLL itself: a swarm stopped, a machine offline with work waiting, config that failed.
    Alert,
}

/// One thing waiting on the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Stable for as long as the thing waits: `approval:<thread>:<id>`, `notice:<id>`, ...
    pub key: String,
    pub kind: Kind,
    /// First in the queue, and it notifies in quiet hours.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub urgent: bool,
    /// When it started to wait, by the commander's clock or its source's.
    pub at: Millis,
    /// One line: what it asks, or what happened.
    pub title: String,
    /// More of it: the command, the paths, the notice's body.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineId>,
    /// It comes from the project's swarm, which the app names as the asker.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub swarm: bool,
    /// The answers to pick from. An approval's are fixed: allow once, always, deny.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_card: Option<Box<crate::queue::Decision>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<u32>,
    /// The user may write their own answer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub other: bool,
    /// It can only be answered in its thread (a question with several parts).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_thread: bool,
    // Push hooks (N3)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push_hooks: Option<crate::git::PushHooks>,
    // Private requests (N3). Only the vault name is public.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_name: Option<String>,
    /// Approvals: the request it answers, and whether "always" is offered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<ApprovalId>,
    /// Whether it notifies, as the attention policy says now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notify: bool,
    /// An answer given before didn't reach it: why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    /// An approval's or the harness's question's item, as its thread has it, so the app draws
    /// the same card wherever it is answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<Box<crate::model::TurnItem>>,
}

/// The queue's order: urgent first, then oldest first, then by key. Total and stable.
pub fn order(a: &Entry, b: &Entry) -> std::cmp::Ordering {
    b.urgent
        .cmp(&a.urgent)
        .then(a.at.cmp(&b.at))
        .then_with(|| a.key.cmp(&b.key))
}

/// What the user answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    /// An approval's decision.
    Approval { decision: ApprovalDecision },
    /// An option's words, or the user's own.
    Text { text: String },
    /// The harness's questions, answered by key, as `question.respond` takes them.
    Answers { answers: crate::model::Answers },
    /// Seen, nothing to say: a notice that only tells, an alert, or a question left unanswered.
    Dismiss,
}

impl Answer {
    /// How it reads in the record and in the PM's inbox.
    pub fn words(&self) -> String {
        match self {
            Answer::Approval { decision } => match decision {
                ApprovalDecision::Once => "Allowed once".into(),
                ApprovalDecision::Always => "Always allowed".into(),
                ApprovalDecision::Reject => "Denied".into(),
            },
            Answer::Text { text } => text.clone(),
            Answer::Answers { answers } => answers
                .values()
                .map(|v| v.join(", "))
                .collect::<Vec<_>>()
                .join("; "),
            Answer::Dismiss => "Dismissed".into(),
        }
    }
}

/// One line of the catch-up brief.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Line {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
}

/// What happened while the user was away or had do-not-disturb on, shown at the top of the
/// Inbox until dismissed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Brief {
    pub from: Millis,
    pub to: Millis,
    /// Do-not-disturb was on for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dnd: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub completed: Vec<Line>,
    /// Threads still waiting on the user.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked: Vec<Line>,
    /// Turns that failed meanwhile.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<Line>,
    /// Swarm notices nobody answered yet, at every level.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<Line>,
    /// Answers given meanwhile, on any device.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<Line>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub merged: Vec<Line>,
}

impl Brief {
    pub fn is_empty(&self) -> bool {
        self.completed.is_empty()
            && self.blocked.is_empty()
            && self.failed.is_empty()
            && self.unread.is_empty()
            && self.decisions.is_empty()
            && self.merged.is_empty()
    }
}

/// Swarm updates gathered into one notification: the last digest interval that closed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Digest {
    /// Stable per interval, so each posts once.
    pub id: String,
    pub count: u32,
    /// Its first few titles.
    pub titles: Vec<String>,
}

/// The queue as a client sees it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Queue {
    /// The commander found the 1Password CLI while a private request was waiting.
    #[serde(default)]
    pub one_password_available: bool,
    /// In [`order`], at most [`MAX_ENTRIES`].
    pub entries: Vec<Entry>,
    /// How many wait in all.
    pub total: u32,
    /// Why notifications are held back now, if they are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<Held>,
    pub mode: Mode,
    /// Do-not-disturb, until when.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dnd_until: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<Brief>,
}

impl Queue {
    /// Whether something at `level` would notify now.
    pub fn notifies(&self, level: Level) -> bool {
        let policy = crate::hub::outbox::Policy {
            mode: self.mode,
            ..Default::default()
        };
        policy.notifies(level, self.held)
    }
}

/// Queue commands a client sends its commander.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Answer entry `entry`. The first answer wins: the same again is accepted and does nothing,
    /// another is refused with `Conflict`. Answers [`crate::Reply::Accepted`].
    #[serde(rename = "queue.answer")]
    Answer { entry: String, answer: Answer },
    /// Do not disturb until `until`, or off with `None`.
    #[serde(rename = "queue.pause")]
    Pause { until: Option<Millis> },
    /// The user is here: after an absence, the catch-up brief is made.
    #[serde(rename = "queue.seen")]
    Seen,
    /// Put the catch-up brief away.
    #[serde(rename = "queue.brief_dismiss")]
    BriefDismiss,
}

impl Command {
    /// Whether it changes what other devices see (all but `seen` do).
    pub fn changes(&self) -> bool {
        !matches!(self, Command::Seen)
    }
}

/// What happened, in the commander's log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {
    /// A swarm's PM sent a notice.
    #[serde(rename = "queue.notice")]
    Notice { notice: Box<Notice> },
    /// The user answered an entry; for an approval or a thread's question, the answer is on its
    /// way to the machine.
    #[serde(rename = "queue.answered")]
    Answered { entry: String, answer: Answer },
    #[serde(rename = "queue.paused")]
    Paused { until: Option<Millis> },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urgent_first_then_oldest_then_by_key() {
        let entry = |key: &str, urgent: bool, at: Millis| Entry {
            key: key.into(),
            kind: Kind::Notice,
            urgent,
            at,
            title: String::new(),
            detail: String::new(),
            project: None,
            thread: None,
            machine: None,
            swarm: false,
            options: vec![],
            recommended: None,
            other: false,
            in_thread: false,
            decision_card: None,
            push_hooks: None,
            secret_name: None,
            approval: None,
            notify: false,
            failed: None,
            item: None,
        };
        let mut entries = [
            entry("b", false, 5),
            entry("a", false, 5),
            entry("u", true, 9),
            entry("c", false, 1),
        ];
        entries.sort_by(order);
        let keys: Vec<&str> = entries.iter().map(|e| e.key.as_str()).collect();
        assert_eq!(keys, ["u", "c", "a", "b"]);
        let answer: crate::Command = serde_json::from_str(
            r#"{"command":"queue.answer","entry":"notice:n1","answer":{"answer":"text","text":"Ship"}}"#,
        )
        .unwrap();
        assert_eq!(
            answer,
            crate::Command::Queue(Command::Answer {
                entry: "notice:n1".into(),
                answer: Answer::Text { text: "Ship".into() }
            })
        );
    }
}
