//! Placement: which machines hold a checkout of a project, where a thread runs, and moving a thread.
//!
//! Empty until unit C4b fills it. It has its own [`Command`] and [`Event`] so that unit edits
//! only this file: the top-level [`crate::Command`] and [`crate::Event`] wrap them, and their wire
//! names are dotted under `placement.`.

use serde::{Deserialize, Serialize};

/// Placement commands a client sends its commander.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {}

/// What happened, in the commander's log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {}
