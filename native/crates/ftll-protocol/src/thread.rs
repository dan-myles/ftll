//! The thread stream: one thread's runs and transcript.
//!
//! A subscription starts with a [`ThreadSnapshot`] (or, when resuming, the events after the
//! client's cursor), then carries every event whose [`crate::Event::thread`] is this thread.

use serde::{Deserialize, Serialize};

use crate::composer::{QueuedMessage, Undelivered, Usage};
use crate::ids::{LogId, Seq};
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
    // Commander
    /// The log `seq` and the events that follow belong to: the thread's satellite's. Served by a
    /// commander from its mirror, so a cursor from another log (the thread moved machines) is
    /// void and the client starts over from a snapshot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<LogId>,
    // Composer
    /// Messages waiting for the run to complete, in sending order.
    #[serde(default)]
    pub queue: Vec<QueuedMessage>,
    #[serde(default)]
    pub usage: Option<Usage>,
    /// The ordinal where the current backend session began, after a `/clear`.
    #[serde(default)]
    pub session_from: Option<u64>,
    /// Messages the backend may not have, oldest first.
    #[serde(default)]
    pub undelivered: Vec<Undelivered>,
}
