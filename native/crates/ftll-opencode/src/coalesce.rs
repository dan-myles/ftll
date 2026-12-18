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
