//! The rules of a thread's queue: messages sent while a run is going wait here, in order, until the
//! run completes.

use ftll_protocol::{QueuedId, RunOutcome};

pub fn new_id() -> QueuedId {
    QueuedId(format!("que_{}", uuid::Uuid::new_v4().simple()))
}

/// Whether a run that ended this way sends the next queued message. After Stop or a failure the
/// queue waits for the user, who may not want it sent into a broken state.
pub fn drains_after(outcome: &RunOutcome) -> bool {
    matches!(outcome, RunOutcome::Completed)
}

/// How a run opened for a message the backend was too busy to take ends, unsent, once the
/// backend's own work shows or ends (see the orchestrator's `Inner::unsent`). Nothing stopped it,
/// and it isn't work of its own: the queue goes on (or holds) by how the backend's work ended.
pub const STOOD_IN: &str = "OpenCode was busy with work of its own; the message waits in the queue";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_completed_run_sends_the_next_message() {
        assert!(drains_after(&RunOutcome::Completed));
        assert!(!drains_after(&RunOutcome::Interrupted {
            reason: "user".into()
        }));
        assert!(!drains_after(&RunOutcome::Failed {
            message: "boom".into()
        }));
    }
}
