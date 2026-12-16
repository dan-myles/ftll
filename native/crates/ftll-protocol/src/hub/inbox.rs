//! What wakes a PM: inbox events, gathered for a while and delivered in one wake.
//!
//! Events come from commander-side folds over the satellites' mirrored logs (a thread the PM
//! launched finishing on any machine) and from people (`hub.wake`). They gather for the hub's
//! `coalesce_ms`, then one message wakes the PM with all of them, once it is idle. Later units add
//! their kinds here (tasks, Board posts, timers, Outbox answers).

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{MachineId, ThreadId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxKind {
    /// A thread the PM launched finished a turn.
    ThreadCompleted,
    /// A thread the PM launched stopped on an error or was interrupted.
    ThreadFailed,
    /// A person asked the PM to look now (`hub.wake`).
    ManualWake,
    // Commander errands (C1)
    ErrandFinished,
    ErrandFailed,
    BriefDue,
    // Automations
    /// An automation that wakes the swarm fired: a schedule, a webhook, an agent's follow-up.
    AutomationFired,
    // Outbox and the decision queue
    /// The user answered one of the PM's notices.
    OutboxAnswered,
    // Board
    /// A task's last open dependency settled: it can be claimed now.
    TaskReady,
    /// A task moved into review, waiting to land.
    TaskInReview,
    /// A task is done.
    TaskCompleted,
    /// A worker gave a task up as failed; it is back to do.
    TaskFailed,
    /// A lease ran out before its holder renewed it: the task is free again.
    LeaseExpired,
    /// A post on the Board mentioned the orchestrator, or asked it something.
    BoardMention,
    /// A person granted a task another review round, or answered on the Board.
    BoardAnswer,
    // Artifacts (H5)
    /// A thread other than the PM published an artifact version.
    ArtifactPublished,
    /// The user commented on an artifact, or answered an agent's comment.
    ArtifactComment,
    // Dreaming (H8)
    /// A dream ended, finished or partial: what it changed in memory and what it proposed.
    DreamCompleted,
    // Named swarms (H7)
    /// A crew thread is waiting on the user: an approval, or an answer to a question.
    ThreadWaiting,
    // Hub finish (H11)
    /// Another project's orchestrator sent this one a message (`message_project`).
    ProjectMessage,
    // Batches (H10)
    /// A batch settled: every item done, failed or canceled. Once per batch, with its rollup.
    BatchSettled,
    // Issues agents file (I1)
    /// An agent of the project filed an issue about friction outside its task.
    IssueFiled,
}

impl InboxKind {
    /// Whether a person caused it: those wake at once and never count as churn.
    pub fn human(self) -> bool {
        // Outbox and the decision queue: an answer is a person's too. Board: so is a grant.
        // Artifacts (H5): and so is a comment.
        matches!(
            self,
            InboxKind::ManualWake
                | InboxKind::BriefDue
                | InboxKind::OutboxAnswered
                | InboxKind::BoardAnswer
                | InboxKind::ArtifactComment
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            InboxKind::ThreadCompleted => "thread_completed",
            InboxKind::ThreadFailed => "thread_failed",
            InboxKind::ManualWake => "manual_wake",
            InboxKind::BriefDue => "brief_due",
            InboxKind::ErrandFinished => "errand_finished",
            InboxKind::ErrandFailed => "errand_failed",
            // Automations
            InboxKind::AutomationFired => "automation_fired",
            // Outbox and the decision queue
            InboxKind::OutboxAnswered => "outbox_answered",
            // Board
            InboxKind::TaskReady => "task_ready",
            InboxKind::TaskInReview => "task_in_review",
            InboxKind::TaskCompleted => "task_completed",
            InboxKind::TaskFailed => "task_failed",
            InboxKind::LeaseExpired => "lease_expired",
            InboxKind::BoardMention => "board_mention",
            InboxKind::BoardAnswer => "board_answer",
            // Artifacts (H5)
            InboxKind::ArtifactPublished => "artifact_published",
            InboxKind::ArtifactComment => "artifact_comment",
            // Dreaming (H8)
            InboxKind::DreamCompleted => "dream_completed",
            // Named swarms (H7)
            InboxKind::ThreadWaiting => "thread_waiting",
            // Hub finish (H11)
            InboxKind::ProjectMessage => "project_message",
            // Batches (H10)
            InboxKind::BatchSettled => "batch_settled",
            // Issues agents file (I1)
            InboxKind::IssueFiled => "issue_filed",
        }
    }

    /// The kind [`InboxKind::name`] names.
    pub fn parse(text: &str) -> Option<InboxKind> {
        [
            InboxKind::ThreadCompleted,
            InboxKind::ThreadFailed,
            InboxKind::ManualWake,
            InboxKind::BriefDue,
            InboxKind::ErrandFinished,
            InboxKind::ErrandFailed,
            InboxKind::AutomationFired,
            InboxKind::OutboxAnswered,
            InboxKind::TaskReady,
            InboxKind::TaskInReview,
            InboxKind::TaskCompleted,
            InboxKind::TaskFailed,
            InboxKind::LeaseExpired,
            InboxKind::BoardMention,
            InboxKind::BoardAnswer,
            // Artifacts (H5)
            InboxKind::ArtifactPublished,
            InboxKind::ArtifactComment,
            // Dreaming (H8)
            InboxKind::DreamCompleted,
            // Named swarms (H7)
            InboxKind::ThreadWaiting,
            // Hub finish (H11)
            InboxKind::ProjectMessage,
            // Issues agents file (I1)
            InboxKind::IssueFiled,
            // Batches (H10)
            InboxKind::BatchSettled,
        ]
        .into_iter()
        .find(|kind| kind.name() == text)
    }
}

/// One thing that happened, waiting for the PM or delivered to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxEvent {
    pub id: u64,
    pub kind: InboxKind,
    /// The thread it is about, when it is about one: its source, for the circuit breaker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineId>,
    /// What happened, in a line a person reads: "Split the protocol finished on studio".
    pub summary: String,
    pub at: Millis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WakeState {
    /// Claimed and on its way to the PM (sent again after a restart, under the same id).
    Sending,
    /// The PM took it and is working on it.
    Sent,
    /// The PM's turn finished.
    Done,
    /// The PM's turn failed.
    Failed,
}

/// One wake: a batch of inbox events delivered to the PM in one message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wake {
    pub id: u64,
    pub at: Millis,
    /// The PM thread it went to.
    pub thread: ThreadId,
    pub events: u32,
    /// The threads its events were about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<ThreadId>,
    pub state: WakeState,
    /// It started a fresh PM session, whose first message carried the rotation brief.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rotation: bool,
    /// What its first few events were, as a person reads them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub summaries: Vec<String>,
}

/// How a wake's message opens and closes; a rotation brief, ahead of it, opens with
/// [`ROTATION_OPEN`]. The app draws a message that starts with either as one quiet event line.
pub const WAKE_OPEN: &str = "<ftll-wake";
pub const WAKE_CLOSE: &str = "</ftll-wake>";
pub const ROTATION_OPEN: &str = "<ftll-rotation>";

/// One event's line in a wake's message: its kind, the person-readable `summary`, then `detail`
/// for the model only (which thread, what it said), in brackets.
pub fn wake_line(kind: InboxKind, summary: &str, detail: &str) -> String {
    if detail.is_empty() {
        format!("- {}: {summary}\n", kind.name())
    } else {
        format!("- {}: {summary} [{detail}]\n", kind.name())
    }
}

/// A wake's message as the app reads it back from a PM's transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WakeMessage {
    /// It opened a fresh session with the rotation brief.
    pub rotation: bool,
    /// Each event, as a person reads it.
    pub events: Vec<String>,
    // Hub finish (H11)
    /// A person caused one of its events ([`InboxKind::human`]): the turn it starts is for them.
    pub human: bool,
}

/// `text` as a wake's message, when it is one.
pub fn parse_wake(text: &str) -> Option<WakeMessage> {
    let rotation = text.starts_with(ROTATION_OPEN);
    if !rotation && !text.starts_with(WAKE_OPEN) {
        return None;
    }
    let (_, batch) = text.split_once(WAKE_OPEN)?;
    let batch = batch.split(WAKE_CLOSE).next().unwrap_or_default();
    let lines: Vec<(&str, &str)> = batch
        .lines()
        .filter_map(|line| line.strip_prefix("- "))
        .filter_map(|line| line.split_once(": "))
        .collect();
    let human = lines
        .iter()
        .any(|(kind, _)| InboxKind::parse(kind).is_some_and(InboxKind::human));
    let events = lines
        .into_iter()
        .map(|(kind, rest)| match kind {
            "manual_wake" => "You asked it to look".to_owned(),
            _ => rest.split(" [").next().unwrap_or(rest).trim().to_owned(),
        })
        .collect();
    Some(WakeMessage {
        rotation,
        events,
        human,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wake_message_reads_back_as_its_events() {
        let text = format!(
            "{ROTATION_OPEN}\nWorkers:\n- t1 \"x\": idle\n</ftll-rotation>\n{WAKE_OPEN} events=\"2\">\n{}{}{WAKE_CLOSE}\nRead what you need.",
            wake_line(
                InboxKind::ThreadCompleted,
                "Split the protocol finished on studio",
                "thread t1, said \"ok [1]\""
            ),
            wake_line(InboxKind::ManualWake, "The user asked you to look now.", ""),
        );
        let read = parse_wake(&text).unwrap();
        assert!(read.rotation);
        assert_eq!(
            read.events,
            ["Split the protocol finished on studio", "You asked it to look"]
        );
        assert_eq!(parse_wake("Reply with exactly: ack"), None);
    }
}
