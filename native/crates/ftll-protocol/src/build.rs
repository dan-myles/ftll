//! Builds on build hosts (unit F2, [docs/FLEET.md] §3): what a build asks for, how its label
//! requirements match a host's labels, and its bounds.
//!
//! A build names the labels it needs (`os=macos`, `xcode>=16`, `gpu`); a host takes it when it
//! has them all, GitHub's `runs-on` rule: `key` matches any value, `key=value` exactly, and
//! `key>=version` compares versions part by part.
//!
//! [docs/FLEET.md]: https://github.com/dan-myles/ftll/blob/main/docs/FLEET.md

use serde::{Deserialize, Serialize};

use crate::fleet::{Artifact, Build};
use crate::ids::{MachineId, ProjectId, ThreadId};
use crate::lane::{BlobId, LaneTicket};

/// The longest command line.
pub const MAX_COMMAND: usize = 8 * 1024;
/// The most environment pairs, artifact globs and label requirements one build carries.
pub const MAX_ENV: usize = 32;
pub const MAX_ARTIFACT_GLOBS: usize = 16;
pub const MAX_WANTS: usize = crate::fleet::MAX_LABELS;
/// The longest environment value and idempotency key.
pub const MAX_ENV_VALUE: usize = 4 * 1024;
pub const MAX_KEY: usize = 128;
/// A build's timeout when it names none, and the longest it may name.
pub const DEFAULT_TIMEOUT_SECS: u64 = 30 * 60;
pub const MAX_TIMEOUT_SECS: u64 = 4 * 60 * 60;
/// Builds one thread may have queued or running at once, and builds the fleet holds queued.
pub const MAX_PER_THREAD: usize = 4;
pub const MAX_QUEUED: usize = 64;
/// The most of a log one read returns.
pub const LOG_PAGE: u64 = 32 * 1024;
/// The most a dirty diff, or the untracked files packed, may be.
pub const MAX_DIRTY: u64 = 64 * 1024 * 1024;
/// The most one artifact, and all of one build's together, may be.
pub const MAX_ARTIFACT: u64 = 1 << 30;
pub const MAX_ARTIFACTS_TOTAL: u64 = 4 << 30;
/// The most files a build's artifacts may name.
pub const MAX_ARTIFACT_FILES: usize = 256;

/// A blob and its size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobRef {
    pub blob: BlobId,
    pub size: u64,
}

/// Build commands. `build.list`, `build.cancel` and `build.logs` come from clients; the rest are
/// the commander's own, to the machine a build's code is on (`snapshot`, `bundle`, `place`) or
/// to its host (`have`, `start`, `watch`, `status`, `stop`), and a commander refuses them from a
/// client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    // FTLL Vault (K3). Sent once on the live link. Never part of a saved build.
    #[serde(rename = "build.secret_run")]
    SecretRun {
        thread: ThreadId,
        line: String,
        env: crate::secret::Environment,
        timeout_secs: u64,
    },
    /// A client stops a build (or takes a queued one off the queue). Replies [`Reply::One`].
    #[serde(rename = "build.cancel")]
    Cancel { build: String },
    /// A client reads up to [`LOG_PAGE`] bytes of a build's log from byte `after`. Replies
    /// [`Reply::Log`].
    #[serde(rename = "build.logs")]
    Logs {
        build: String,
        #[serde(default)]
        after: u64,
    },
    /// The tree `thread` works in: its commit, and its uncommitted and untracked files as blobs.
    #[serde(rename = "build.snapshot")]
    Snapshot { thread: ThreadId, build: String },
    /// A git bundle of `commit` without what the host has (`not`, commits it holds).
    #[serde(rename = "build.bundle")]
    Bundle {
        thread: ThreadId,
        build: String,
        commit: String,
        #[serde(default)]
        not: Vec<String>,
    },
    /// Writes a build's `files` (held here as blobs) under `into` in `thread`'s checkout.
    #[serde(rename = "build.place")]
    Place {
        thread: ThreadId,
        into: String,
        files: Vec<Artifact>,
    },
    /// Host: whether its mirror of `project` holds `commit`, and the newest commits it holds.
    #[serde(rename = "build.have")]
    Have { project: ProjectId, commit: String },
    /// Host: syncs a slot to the tree and runs the build. Starting a build it has is a no-op.
    #[serde(rename = "build.start")]
    Start(Box<Start>),
    /// Host: a lane carrying the build's log from byte `after`, closed once it has ended.
    #[serde(rename = "build.watch")]
    Watch { build: String, after: u64 },
    /// Host: where a build it holds is.
    #[serde(rename = "build.status")]
    Status { build: String },
    /// Host: stops a running build.
    #[serde(rename = "build.stop")]
    Stop { build: String },
}

impl Command {
    /// Whether a client may send this, rather than only a commander to its satellites.
    pub fn from_clients(&self) -> bool {
        matches!(self, Command::Cancel { .. } | Command::Logs { .. })
    }

    /// Whether it changes something, rather than reads.
    pub fn changes(&self) -> bool {
        !matches!(self, Command::Logs { .. })
    }
}

/// What a host needs to run a build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    pub build: String,
    pub project: ProjectId,
    pub slot: u32,
    pub commit: String,
    /// Commits the host's mirror lacks, as a git bundle it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle: Option<BlobId>,
    /// `git diff --binary HEAD`, and the untracked files packed ([`crate::build`] `pack`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<BlobId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub untracked: Option<BlobId>,
    pub spec: Spec,
}

/// Where a build is on its host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostStatus {
    pub build: String,
    /// Still syncing or running.
    pub running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// Why it failed when the command's own log can't say: a sync that failed, a timeout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub cancelled: bool,
    pub log_len: u64,
    #[serde(default)]
    pub artifacts: Vec<Artifact>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    // FTLL Vault (K3)
    #[serde(rename = "build.secret_output")]
    SecretOutput {
        code: Option<i32>,
        output: String,
        truncated: bool,
    },
    #[serde(rename = "build.snapshot")]
    Snapshot {
        commit: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        diff: Option<BlobRef>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        untracked: Option<BlobRef>,
    },
    #[serde(rename = "build.bundle")]
    Bundle { bundle: BlobRef },
    #[serde(rename = "build.placed")]
    Placed { files: Vec<(String, u64)> },
    #[serde(rename = "build.have")]
    Have { has: bool, heads: Vec<String> },
    #[serde(rename = "build.status")]
    Status(HostStatus),
    #[serde(rename = "build.watching")]
    Watching { ticket: LaneTicket },
    /// One build, after a change (`build.cancel`).
    #[serde(rename = "build.one")]
    One { build: Box<Build> },
    /// A page of a log: `text` from byte `from`, up to `next`, of `len` so far.
    #[serde(rename = "build.log")]
    Log {
        build: String,
        text: String,
        from: u64,
        next: u64,
        len: u64,
    },
}

/// What a build asks for.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Spec {
    /// A shell line, run by `sh -c` (`cmd /C` on Windows) in the build's work tree.
    pub command: String,
    /// A display name. Only the command decides what runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The labels a host must have, as typed: `os=macos`, `xcode>=16`, `gpu`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// One host by name or id, instead of or beside labels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<MachineId>,
    /// Where in the checkout to run, relative to its root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<(String, String)>,
    /// Globs of files to bring back, relative to the work tree.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<String>,
    pub timeout_secs: u64,
}

impl Spec {
    pub fn has_secrets(&self) -> bool {
        self.env.iter().any(|(_, value)| value.starts_with("secret:"))
    }

    /// Why this spec can't run, in words an agent can act on.
    pub fn check(&self) -> Result<(), String> {
        if self.command.trim().is_empty() {
            return Err("A build needs a command.".into());
        }
        if self.command.len() > MAX_COMMAND {
            return Err(format!("The command is longer than {MAX_COMMAND} bytes."));
        }
        if let Some(name) = &self.target
            && (name.trim().is_empty() || name.len() > 128 || name.contains(char::is_control))
        {
            return Err("A build target needs a single line of up to 128 bytes.".into());
        }
        if self.timeout_secs == 0 || self.timeout_secs > MAX_TIMEOUT_SECS {
            return Err(format!(
                "The timeout is 1 to {MAX_TIMEOUT_SECS} seconds (four hours)."
            ));
        }
        if self.env.len() > MAX_ENV {
            return Err(format!("A build takes at most {MAX_ENV} environment variables."));
        }
        for (name, value) in &self.env {
            if let Some(secret) = value.strip_prefix("secret:")
                && !crate::config::is_secret_name(secret)
            {
                return Err("Use secret:NAME for a secret environment variable.".into());
            }
            let name_ok = !name.is_empty()
                && name.len() <= 128
                && !name.starts_with(|c: char| c.is_ascii_digit())
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
            if !name_ok {
                return Err(format!("{name} isn't an environment variable name."));
            }
            if value.len() > MAX_ENV_VALUE || value.contains('\0') {
                return Err(format!("The value of {name} is too long or holds a NUL."));
            }
        }
        if self.has_secrets() && !self.artifacts.is_empty() {
            return Err(
                "A build using secrets cannot publish artifacts. Package them in a separate build.".into(),
            );
        }
        if self.artifacts.len() > MAX_ARTIFACT_GLOBS {
            return Err(format!(
                "A build takes at most {MAX_ARTIFACT_GLOBS} artifact globs."
            ));
        }
        for glob in &self.artifacts {
            relative(glob).map_err(|why| format!("Artifact glob {glob}: {why}"))?;
        }
        if let Some(dir) = &self.dir {
            relative(dir).map_err(|why| format!("dir {dir}: {why}"))?;
        }
        if self.labels.len() > MAX_WANTS {
            return Err(format!("A build asks for at most {MAX_WANTS} labels."));
        }
        for label in &self.labels {
            Want::parse(label)?;
        }
        Ok(())
    }

    /// Its label requirements, parsed. [`Spec::check`] has refused any that don't parse.
    pub fn wants(&self) -> Vec<Want> {
        self.labels.iter().filter_map(|l| Want::parse(l).ok()).collect()
    }
}

/// A path inside a work tree: relative, no `..`, no NUL, at most 1,024 bytes.
pub fn relative(path: &str) -> Result<(), &'static str> {
    if path.is_empty() || path.len() > 1024 || path.contains('\0') {
        return Err("it is empty, too long or holds a NUL");
    }
    if path.starts_with('/') || path.starts_with('\\') || path.get(1..2) == Some(":") {
        return Err("it must be relative to the checkout");
    }
    if path.split(['/', '\\']).any(|part| part == "..") {
        return Err("it may not climb out of the checkout with ..");
    }
    Ok(())
}

// The matcher lives with labels, where device leases use it too.
pub use crate::fleet::{Want, compare_versions, matches};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fleet::Label;

    #[test]
    fn requirements_match_as_runs_on_does() {
        let host = [
            Label::detected("os", Some("macos")),
            Label::detected("xcode", Some("16.4")),
            Label::new("gpu", None),
        ];
        let wants = |list: &[&str]| list.iter().map(|w| Want::parse(w).unwrap()).collect::<Vec<_>>();
        assert!(matches(&wants(&["os=macos", "xcode", "gpu"]), &host));
        assert!(matches(&wants(&["xcode>=16", "xcode>=16.4"]), &host));
        assert!(!matches(&wants(&["xcode>=16.10"]), &host), "10 is more than 4");
        assert!(!matches(&wants(&["os=linux"]), &host));
        assert!(!matches(&wants(&["android-sdk"]), &host));
        assert!(matches(&[], &host), "no requirement takes any host");
        for bad in ["", "OS=mac", "a>=", "=b", "a b"] {
            assert!(Want::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn older_builds_have_no_target_or_counts() {
        let spec: Spec = serde_json::from_str(r#"{"command":"make","timeout_secs":60}"#).unwrap();
        let build: Build = serde_json::from_str(
            r#"{"id":"b","command":"make","thread":"t","project":"p","state":"running","queued_at":1}"#,
        )
        .unwrap();
        assert_eq!((spec.target, build.target, build.progress), (None, None, None));
    }

    #[test]
    fn specs_are_bounded_and_paths_stay_inside() {
        let ok = Spec {
            command: "cargo test".into(),
            dir: Some("crates/a".into()),
            artifacts: vec!["target/debug/a".into()],
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            ..Spec::default()
        };
        assert_eq!(ok.check(), Ok(()));
        for bad in [
            Spec {
                target: Some("one\ntwo".into()),
                ..ok.clone()
            },
            Spec {
                command: " ".into(),
                ..ok.clone()
            },
            Spec {
                timeout_secs: MAX_TIMEOUT_SECS + 1,
                ..ok.clone()
            },
            Spec {
                dir: Some("../up".into()),
                ..ok.clone()
            },
            Spec {
                artifacts: vec!["/etc/passwd".into()],
                ..ok.clone()
            },
            Spec {
                env: vec![("1A".into(), "x".into())],
                ..ok.clone()
            },
            Spec {
                labels: vec!["Bad".into()],
                ..ok.clone()
            },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }
}
