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
    // Auto-updates (U7)
    /// App → commander: the fleet's updates from GitHub Releases. Replies [`Reply::Status`].
    #[serde(rename = "update.status")]
    Status,
    /// App → commander: look for a newer release on the channel now, and download it if there
    /// is one. Replies [`Reply::Status`] once the look is done.
    #[serde(rename = "update.check")]
    Check,
    /// App → commander: apply the downloaded release as soon as no turn runs, whatever the
    /// window and auto-update say, then bring every machine to it. Replies [`Reply::Status`].
    #[serde(rename = "update.now")]
    Now,
    /// Start the release shown in the confirmation. Never silently substitute a newer one.
    #[serde(rename = "update.fleet")]
    Fleet { version: String },
    /// Retry just the failure the person saw. Replaying this cannot retry a later failure.
    #[serde(rename = "update.retry")]
    Retry {
        version: String,
        target: Target,
        attempt: u32,
    },
    /// Bounded transition log for one participant in the named rollout.
    #[serde(rename = "update.logs")]
    Logs { version: String, target: Target },
    /// Commander → satellite: install release `tag` of FTLL, this machine's own asset, from the
    /// releases at `source` (a GitHub API base), checked against the key compiled into this
    /// build, and restart on it. Replies [`crate::Reply::Accepted`] once it is in place.
    #[serde(rename = "update.release")]
    Release { tag: String, source: String },
}

// Auto-updates (U7)

/// How often the commander looks for a newer release.
pub const CHECK_EVERY_SECS: u64 = 6 * 60 * 60;

/// Where the fleet's update is.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum Phase {
    /// Up to date, or nothing to do until the next look.
    #[default]
    Idle,
    Checking,
    Downloading {
        version: String,
    },
    /// Downloaded and verified; applied when the window and auto-update allow.
    Ready {
        version: String,
    },
    /// Downloaded, verified and due, waiting for turns and builds to finish.
    Waiting {
        version: String,
        running: u32,
        #[serde(default)]
        builds: u32,
    },
    /// Being put in place; the commander restarts.
    Applying {
        version: String,
    },
    /// The last attempt failed; the next look tries again.
    Failed {
        error: String,
    },
}

/// A release newer than the commander's own build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Available {
    pub version: String,
    pub tag: String,
    /// Its release notes, Markdown.
    pub notes: String,
    /// When it was published, RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published: Option<String>,
}

/// The last look for a release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checked {
    pub at: crate::Millis,
    /// Why it failed, if it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// One machine's FTLL and whether it follows the commander's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineVersion {
    pub machine: MachineId,
    pub name: String,
    /// The version it last announced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub online: bool,
    /// Taking the commander's version now.
    #[serde(default)]
    pub updating: bool,
    /// Why its last update failed, until one succeeds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A local satellite shares the Construct's installation and has no second entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Target {
    Construct,
    Satellite { machine: MachineId },
    Client { device: crate::machine::DeviceId },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Progress {
    Queued,
    Offline,
    Waiting { threads: u32, builds: u32 },
    Downloading { percent: Option<u8> },
    AwaitingConsent,
    Restarting,
    Current,
    Failed { reason: String },
}

/// Construct → paired app. A request to stage a signed release, never to restart the app.
/// The app replies with its Progress. Its release source and key are local.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageApp {
    pub version: String,
    pub attempt: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Participant {
    pub target: Target,
    pub name: String,
    pub current: Option<String>,
    pub attempt: u32,
    pub progress: Progress,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fleet {
    pub version: String,
    pub participants: Vec<Participant>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transition {
    pub at: crate::Millis,
    pub attempt: u32,
    pub progress: Progress,
}

/// The fleet's updates, as the commander sees them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Status {
    /// `stable` or `nightly`.
    pub channel: String,
    pub auto: bool,
    /// When an update is applied: `idle` (once no turn runs) or `night` (at 3:00, once no turn
    /// runs).
    pub window: String,
    /// The commander's version.
    pub current: String,
    /// The newest release on the channel, when it is newer than `current`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available: Option<Available>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<Checked>,
    #[serde(default)]
    pub phase: Phase,
    /// Every machine but the commander's own process.
    #[serde(default)]
    pub machines: Vec<MachineVersion>,
    /// Connected paired apps, including before a rollout starts. Older replies omit this.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clients: Vec<Participant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fleet: Option<Fleet>,
    /// Why this commander can't put a release in place itself (a build from a checkout, a
    /// platform FTLL isn't released for), if it can't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsupported: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "update.status")]
    Status { status: Box<Status> },
    #[serde(rename = "update.logs")]
    Logs { entries: Vec<Transition> },
}
