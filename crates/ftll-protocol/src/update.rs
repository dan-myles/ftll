//! Self-update (U6): the commander is the fleet's update source. Its own binary is the version:
//! a machine announcing another build ([`crate::machine::Machine::software`]) can be updated to
//! it. The commander hands the machine its binary as a blob; the machine checks it, renames it into
//! place keeping the old one, and restarts. If the new build isn't back with the commander within
//! [`ROLLBACK_SECS`], the old one comes back.
//!
//! Wire names are dotted under `update.`.

use serde::{Deserialize, Serialize};

use crate::ids::MachineId;
use crate::lane::BlobId;

/// The build a machine's `software` names (`ftll 0.1.0 (build 1a2b3c4d5e6f)`), if it names one.
pub fn build_of(software: &str) -> Option<&str> {
    software.split_once("(build ")?.1.strip_suffix(')')
}

/// How long a machine's new build has to register with the commander before the old one is put
/// back.
pub const ROLLBACK_SECS: u64 = 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// App → commander: update `machine` to the commander's own build. Replies
    /// [`crate::Reply::Accepted`] once the machine has the new binary in place and is restarting
    /// on it; the fleet then shows it back on the new build, or on its old one after a rollback.
    #[serde(rename = "update.machine")]
    Machine { machine: MachineId },
    /// Commander → satellite: take blob `blob` (`size` bytes, SHA-256 the blob's name) as this
    /// machine's binary and restart on it, keeping the old one to roll back to.
    #[serde(rename = "update.apply")]
    Apply { blob: BlobId, size: u64 },
    /// App → commander → `machine`: install `version` of its agent harness (OpenCode, through npm),
    /// then start it again. Only a version the machine lists as supported
    /// ([`crate::machine::BackendHealth::supported`]); any other is refused, with the reason.
    #[serde(rename = "update.opencode")]
    Opencode { machine: MachineId, version: String },
    /// App → commander: the commander's own app bundle, for an app on another build to take
    /// (macOS). Replies [`crate::Reply::AppBundle`]; refused when the commander doesn't run from
    /// an app bundle.
    #[serde(rename = "update.app")]
    App,
}
