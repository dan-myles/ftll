//! The project hub: one per project, with its inbox, Board, memory, artifacts, Outbox and dreams. Its parts get modules of their own here (`project`, `inbox`, `board`, …) as their units land.
//!
//! Empty until unit H1 fills it. It has its own [`Command`] and [`Event`] so that unit edits
//! only this file: the top-level [`crate::Command`] and [`crate::Event`] wrap them, and their wire
//! names are dotted under `hub.`.

use serde::{Deserialize, Serialize};

/// Hub commands a client sends its commander.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {}

/// What happened, in the commander's log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {}
