//! Joins runs of text deltas, so the daemon writes and clients redraw once per flush instead of
//! once per token.
//!
//! Each session holds at most one pending delta. Order is kept within a session, the only order
//! that matters: a delta for another item, or any other event for that session, releases it first.
//! Sessions never release each other's.

use ftll_backend::{BackendEvent, BackendEventKind};

/// How long a delta may wait for more. Two frames at 60 Hz: invisible, but it batches the many
/// tiny deltas fast models send.
pub const FLUSH_EVERY: std::time::Duration = std::time::Duration::from_millis(33);

#[derive(Debug, Default)]
pub struct Coalescer {
    pending: Vec<BackendEvent>,
}

impl Coalescer {
    /// Takes the next mapped event and returns what is ready to send, in order.
    pub fn push(&mut self, event: BackendEvent) -> Vec<BackendEvent> {
        let held = self.pending.iter().position(|p| p.session == event.session);
        match (&event.kind, held) {
            (BackendEventKind::TextDelta { key, text }, Some(at)) => {
                let held = &mut self.pending[at];
                if let BackendEventKind::TextDelta {
                    key: held_key,
                    text: held_text,
                } = &mut held.kind
                    && held_key == key
                    && held.run == event.run
                {
                    held_text.push_str(text);
                    return Vec::new();
                }
                vec![std::mem::replace(&mut self.pending[at], event)]
            }
            (BackendEventKind::TextDelta { .. }, None) => {
                self.pending.push(event);
                Vec::new()
            }
            (_, Some(at)) => vec![self.pending.remove(at), event],
            (_, None) => vec![event],
        }
    }

    /// Every held delta; call every [`FLUSH_EVERY`] and before giving up on a stream.
    pub fn flush(&mut self) -> Vec<BackendEvent> {
        std::mem::take(&mut self.pending)
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftll_backend::SessionId;
    use ftll_protocol::RunOutcome;

    fn delta(session: &str, key: &str, text: &str) -> BackendEvent {
        BackendEvent {
            session: SessionId(session.into()),
            run: None,
            kind: BackendEventKind::TextDelta {
                key: key.into(),
                text: text.into(),
            },
        }
    }

    fn finished(session: &str) -> BackendEvent {
        BackendEvent {
            session: SessionId(session.into()),
            run: None,
            kind: BackendEventKind::RunFinished {
                outcome: RunOutcome::Completed,
            },
        }
    }

    #[test]
    fn deltas_for_one_item_join_until_something_else_arrives() {
        let mut c = Coalescer::default();
        assert!(c.push(delta("s", "a", "po")).is_empty());
        assert!(c.push(delta("s", "a", "ng")).is_empty());
        assert_eq!(c.push(finished("s")), [delta("s", "a", "pong"), finished("s")]);
        assert!(c.is_empty());
    }

    #[test]
    fn a_delta_for_another_item_in_the_session_releases_the_first() {
        let mut c = Coalescer::default();
        c.push(delta("s", "a", "x"));
        assert_eq!(c.push(delta("s", "b", "y")), [delta("s", "a", "x")]);
        assert_eq!(c.flush(), [delta("s", "b", "y")]);
    }

    #[test]
    fn interleaved_sessions_keep_coalescing() {
        let mut c = Coalescer::default();
        for (session, text) in [("s1", "a"), ("s2", "b"), ("s1", "c"), ("s2", "d")] {
            assert!(c.push(delta(session, "k", text)).is_empty(), "nothing released");
        }
        assert_eq!(
            c.push(finished("s2")),
            [delta("s2", "k", "bd"), finished("s2")],
            "s2's end releases only s2's delta"
        );
        assert_eq!(c.flush(), [delta("s1", "k", "ac")]);
    }
}
