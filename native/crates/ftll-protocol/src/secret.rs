//! Settings › Secrets (K2, `docs/SECRETS.md`): which store the commander keeps its own secrets in
//! (the Boat key, for one), whether it answers, and each secret's reference. No reply ever carries
//! a value. The two writes with values (`secret.set` and `secret.create`) require a live link.

use serde::{Deserialize, Serialize};

use crate::credential::Secret;

/// The longest helper command line, in arguments.
pub const MAX_ARGS: usize = 32;
/// The longest argument or path.
pub const MAX_ARG: usize = 1024;

/// Where the commander keeps its secrets. Not secret: a program and its arguments, never a
/// passphrase or token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Store {
    // The FTLL Vault (K3)
    /// The FTLL Vault: FTLL's own, opened unattended with a key file on this machine. The default
    /// (`docs/SECRETS.md` §8).
    Vault,
    /// This machine's OS keychain (or the 0600 file store under `FTLL_KEYCHAIN=file`). Doesn't
    /// survive a move.
    Keychain,
    /// The operator's vault, through a helper program (`ftll-secret-helper/1`).
    Helper { argv: Vec<String> },
    /// Deadbolt (alpha), through its CLI, in the vault `vault`.
    Deadbolt { program: String, vault: String },
}

impl Store {
    pub fn validate(&self) -> Result<(), String> {
        let long = |arg: &String| arg.is_empty() || arg.len() > MAX_ARG || arg.contains('\0');
        match self {
            Store::Keychain | Store::Vault => Ok(()),
            Store::Helper { argv } if argv.is_empty() || argv.len() > MAX_ARGS || argv.iter().any(long) => {
                Err(format!(
                    "a helper is 1 to {MAX_ARGS} arguments of 1 to {MAX_ARG} bytes"
                ))
            }
            Store::Deadbolt { program, vault } if long(program) || long(vault) => {
                Err("Deadbolt needs its program and a vault name".into())
            }
            _ => Ok(()),
        }
    }
}

/// Whether the store answers this commander.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    Ok,
    Locked { hint: String },
    Unavailable { reason: String },
    NotAuthorized { hint: String },
}

/// Whether one secret resolves now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Readable {
    Ok,
    /// The store answers, but doesn't have it.
    Missing,
    /// Its reference points into another kind of store (a keychain secret after the commander
    /// moved, or after the operator switched stores): set it again here.
    Elsewhere,
    /// The store won't answer (locked, unavailable, not authorised): `message` says why.
    Blocked {
        message: String,
    },
}

/// One secret, by reference: never its value, nor anything derived from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    pub scheme: String,
    pub name: String,
    pub version: u64,
    /// Present only for an active agent secret. Changes even when the name is reused.
    pub revision: Option<u64>,
    pub label: String,
    pub owner: String,
    pub created_ms: u64,
    pub updated_ms: u64,
    pub readable: Readable,
}

/// Most recent use of this helper on a different construct host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviousHost {
    pub name: String,
    pub last_used_at: crate::Millis,
}

/// The page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overview {
    pub store: Store,
    /// For people: "the macOS Keychain", "your vault (ftll-op-helper)".
    pub describe: String,
    pub status: Status,
    /// Whether references in this store are still readable after a move.
    pub portable: bool,
    /// Absent before the first recorded use and once this host has used the helper.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous_host: Option<PreviousHost>,
    pub secrets: Vec<Info>,
}

impl Overview {
    /// How many secrets this commander can't read now.
    pub fn unreadable(&self) -> usize {
        self.secrets
            .iter()
            .filter(|info| info.readable != Readable::Ok)
            .count()
    }
}

/// Empty lists allow the whole fleet. A nonempty list must match in each dimension.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Scope {
    pub projects: Vec<String>,
    pub machines: Vec<String>,
    pub kinds: Vec<String>,
}

impl Scope {
    fn validate(&self) -> Result<(), String> {
        for ids in [&self.projects, &self.machines, &self.kinds] {
            if ids.len() > 32
                || ids
                    .iter()
                    .any(|id| id.is_empty() || id.len() > 128 || id.contains(char::is_control))
            {
                return Err("A scope takes up to 32 ids per list, each 1 to 128 bytes.".into());
            }
        }
        if self
            .kinds
            .iter()
            .any(|kind| !matches!(kind.as_str(), "commander" | "pm" | "captain" | "worker"))
        {
            return Err("Choose commander, pm, captain or worker.".into());
        }
        Ok(())
    }
}

/// A dispatch, recorded before any value leaves the commander. No shell text or output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Use {
    pub at: crate::Millis,
    pub machine: String,
    pub thread: Option<crate::ThreadId>,
    pub project: Option<crate::ProjectId>,
    pub kind: String,
    pub action: String,
}

/// Live environment for one child. Keys are variable names.
pub type Environment = std::collections::BTreeMap<String, Secret>;

/// App to commander. Reading needs `read`, every change `admin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    // FTLL Vault (K3)
    /// Create a Vault entry with its initial scope. A concurrent add must never rotate it.
    #[serde(rename = "secret.create")]
    Create {
        name: String,
        value: Secret,
        scope: Scope,
    },
    #[serde(rename = "secret.policy")]
    Policy { name: String },
    #[serde(rename = "secret.set_scope")]
    SetScope { name: String, scope: Scope, expect: u64 },
    /// Replies [`Reply::Overview`].
    #[serde(rename = "secret.overview")]
    Overview,
    /// Keep secrets in `store` from now on. Secrets already kept elsewhere stay there and show as
    /// [`Readable::Elsewhere`] until set again. Replies [`Reply::Overview`].
    #[serde(rename = "secret.use_store")]
    UseStore { store: Store },
    /// Replace an agent secret at its observed revision, or set a private provider key
    /// (`expect: None`) in the active store. Replies [`Reply::Overview`].
    #[serde(rename = "secret.set")]
    Set {
        name: String,
        value: Secret,
        expect: Option<u64>,
    },
    /// Forget `name` in its store and drop its reference. Replies [`Reply::Overview`].
    #[serde(rename = "secret.remove")]
    Remove { name: String, expect: Option<u64> },
}

impl Command {
    pub fn changes(&self) -> bool {
        !matches!(self, Command::Overview | Command::Policy { .. })
    }

    pub fn validate(&self) -> Result<(), String> {
        match self {
            Command::Create { name, .. } if !crate::config::is_secret_name(name) => {
                Err("Use an environment variable name for a vault secret.".into())
            }
            Command::Set { value, .. } | Command::Create { value, .. }
                if value.is_empty() || value.len() > crate::config::MAX_SECRET =>
            {
                Err("a secret is 1 byte to 64 KiB".into())
            }
            Command::SetScope { scope, .. } | Command::Create { scope, .. } => scope.validate(),
            Command::UseStore { store } => store.validate(),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    // FTLL Vault (K3)
    #[serde(rename = "secret.policy")]
    Policy {
        name: String,
        /// A remove and re-add of the same name advances the loadout revision.
        revision: Option<u64>,
        scope: Option<Scope>,
        recent: Vec<Use>,
    },
    #[serde(rename = "secret.overview")]
    Overview(Overview),
}

/// Mask literal values and their common printed forms. Mark all matches in the original text
/// before replacing any, so two overlapping secrets cannot leave one another's tails behind.
pub fn scrub<'a>(text: &str, values: impl IntoIterator<Item = &'a str>) -> String {
    use base64::{
        Engine,
        engine::general_purpose::{STANDARD, URL_SAFE},
    };
    use std::fmt::Write;
    use zeroize::Zeroizing;
    let mut masked = vec![false; text.len()];
    let mut mark = |value: &str| {
        if !value.is_empty() {
            for (start, _) in text.match_indices(value) {
                masked[start..start + value.len()].fill(true);
            }
        }
    };
    for value in values {
        mark(value);
        mark(value.trim());
        for engine in [STANDARD, URL_SAFE] {
            let encoded = Zeroizing::new(engine.encode(value));
            mark(&encoded);
            mark(encoded.trim_end_matches('='));
        }
        let mut hex = Zeroizing::new(String::new());
        let mut escaped = Zeroizing::new(String::new());
        for byte in value.bytes() {
            let _ = write!(hex, "{byte:02x}");
            if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                escaped.push(char::from(byte));
            } else {
                let _ = write!(escaped, "%{byte:02X}");
            }
        }
        mark(&hex);
        hex.make_ascii_uppercase();
        mark(&hex);
        mark(&escaped);
        if let Ok(json) = serde_json::to_string(value) {
            let json = Zeroizing::new(json);
            mark(&json[1..json.len() - 1]);
        }
    }
    let mut clean = String::new();
    let mut removing = false;
    for (index, ch) in text.char_indices() {
        if !masked[index] {
            clean.push(ch);
        } else if !removing {
            clean.push_str("[redacted]");
        }
        removing = masked[index];
    }
    clean
}
