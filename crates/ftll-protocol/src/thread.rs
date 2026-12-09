//! The thread stream: one thread's runs and transcript.
//!
//! A subscription starts with a [`ThreadSnapshot`] (or, when resuming, the events after the
//! client's cursor), then carries every event whose [`crate::Event::thread`] is this thread.

use serde::{Deserialize, Serialize};

use crate::ids::Seq;
use crate::model::{Run, Thread, TurnItem};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThreadSnapshot {
    /// The last event already reflected here. Events after it follow.
    pub seq: Seq,
    pub thread: Thread,
    /// Oldest first.
    pub runs: Vec<Run>,
    /// In transcript order.
    pub items: Vec<TurnItem>,
}
