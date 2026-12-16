//! Backups of the commander (unit P3, `docs/COMMANDER.md` §7.2): copies of its databases taken
//! with SQLite's online backup while it runs, kept in its data folder and rotated. One is taken
//! every night, and one whenever someone asks (`backup.now`). Restoring one needs the commander
//! stopped. The CLI accepts a local name or an archive from this Construct.
//!
//! Export and import of the whole commander (`ftll export`, `ftll import`) are the CLI's too: they
//! take a file path and a passphrase, neither of which travels over a link.

use serde::{Deserialize, Serialize};

use crate::Millis;

/// Backups kept unless the `backups.keep` setting says otherwise.
pub const KEEP: u32 = 7;
/// The most backups `backups.keep` may keep.
pub const MAX_KEEP: u32 = 60;

/// Why a backup was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The nightly backup.
    Nightly,
    /// Someone asked: "Back up now", `ftll backup now` or an agent's tool call.
    Manual,
    /// The commander's state just before a restore replaced it, so the restore can be undone.
    BeforeRestore,
}

impl Reason {
    pub fn name(self) -> &'static str {
        match self {
            Reason::Nightly => "nightly",
            Reason::Manual => "manual",
            Reason::BeforeRestore => "before-restore",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Reason::Nightly, Reason::Manual, Reason::BeforeRestore]
            .into_iter()
            .find(|reason| reason.name() == text)
    }
}

/// One backup in the commander's backup folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backup {
    /// Its folder's name, which `ftll backup restore` takes.
    pub name: String,
    pub at: Millis,
    pub reason: Reason,
    /// Its databases' size on disk. Blobs are shared with the live folder and not counted.
    pub bytes: u64,
}

/// One completed step per database. The first copy tells us which mirrors to include.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub completed: u64,
    pub total: u64,
}

/// An admin's copy of a saved backup. The path is for display on the client, never a destination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Archive {
    pub name: String,
    pub path: String,
    pub blob: crate::lane::BlobId,
    pub bytes: u64,
}

/// The commander's backups and how they are taken.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Status {
    /// Where they live, on the commander's machine.
    pub folder: String,
    /// Newest first.
    pub backups: Vec<Backup>,
    /// How many are kept; older ones are removed after each new one.
    pub keep: u32,
    /// Whether one is taken every night.
    pub nightly: bool,
    /// A backup is being taken now.
    #[serde(default)]
    pub running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    /// Why the last backup failed, until one succeeds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Status {
    /// The newest backup, if any.
    pub fn last(&self) -> Option<&Backup> {
        self.backups.first()
    }
}

/// Backup commands a client sends its commander.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// The backups and where they live. Replies [`Reply::Status`].
    #[serde(rename = "backup.list")]
    List,
    /// Take a backup now. While one is being taken, this waits for it instead of taking another.
    /// Replies [`Reply::Status`] once it is kept.
    #[serde(rename = "backup.now")]
    Now,
    /// Copy an existing backup into the Construct's private exports folder.
    #[serde(rename = "backup.export")]
    Export { name: String },
}

impl Command {
    pub fn changes(&self) -> bool {
        !matches!(self, Command::List)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "backup.status")]
    Status { status: Status },
    #[serde(rename = "backup.exported")]
    Exported { archive: Archive },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_commands_and_replies_ride_the_top_level_ones() {
        let now = crate::Command::Backup(Command::Now);
        let wire = serde_json::to_value(&now).unwrap();
        assert_eq!(wire["command"], "backup.now");
        assert_eq!(serde_json::from_value::<crate::Command>(wire).unwrap(), now);
        let reply = crate::Reply::Backup(Reply::Status {
            status: Status {
                folder: "/data/commander/backups".into(),
                backups: vec![Backup {
                    name: "20261211-030000-nightly".into(),
                    at: 1,
                    reason: Reason::Nightly,
                    bytes: 4096,
                }],
                keep: KEEP,
                nightly: true,
                running: false,
                progress: None,
                error: None,
            },
        });
        let wire = serde_json::to_value(&reply).unwrap();
        assert_eq!(wire["reply"], "backup.status");
        assert_eq!(serde_json::from_value::<crate::Reply>(wire).unwrap(), reply);
    }
}
