//! Identifiers. Each is a distinct type so a thread id can't be passed where a run id belongs.

use serde::{Deserialize, Serialize};

/// Whether every character of `text` is an ASCII letter or digit, `.`, `_` or `-`: the alphabet of
/// names that become file names, labels and path parts. Length, the first character and `..` are
/// each caller's own rule; an empty `text` passes.
pub fn is_plain(text: &str) -> bool {
    text.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Position in a daemon's event log. Strictly increasing per log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Seq(pub u64);

macro_rules! id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_owned())
            }
        }
    };
}
pub(crate) use id;

id!(
    /// One machine running a satellite.
    MachineId
);
id!(
    /// One event log. Changes when a daemon's data is wiped, so clients drop cursors from the old one.
    LogId
);
id!(
    /// A project: a folder on one machine.
    ProjectId
);
id!(
    /// A conversation, owned by FTLL, that outlives any backend process.
    ThreadId
);
id!(
    /// One user message and everything the agent did in answer.
    RunId
);
id!(
    /// One entry in a thread's transcript.
    TurnItemId
);
id!(
    /// A pending question from an agent that needs the user's answer.
    ApprovalId
);
// Composer
id!(
    /// A message the daemon holds until its thread's run completes.
    QueuedId
);
id!(
    /// Chosen by the client, unique across reconnects. Sending a command again with the same id
    /// returns the first reply instead of doing it twice.
    RequestId
);
