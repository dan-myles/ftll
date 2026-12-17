//! Machines rented from a provider (Boat, `docs/BOAT.md`): connecting the provider's key, the
//! guardrails, and each rented machine's two states, the provider's and FTLL's. Every command needs
//! `admin`: they spend the person's money or handle their key.

use serde::{Deserialize, Serialize};

use crate::MachineId;
use crate::credential::Secret;

/// The providers FTLL can rent from.
pub const PROVIDERS: &[&str] = &["boat"];
/// The most rented machines a status lists.
pub const MAX_LISTED: usize = 200;
/// The longest name a person may give a rented machine, in bytes.
pub const MAX_NAME: usize = 40;

/// Names shown in the fleet and sent to Boat. The satellite joins with a separate, generated id.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The person's limits for one provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guard {
    pub ttl_default_secs: u64,
    pub ttl_max_secs: u64,
    pub auto_extend: bool,
    /// `small`, `default`, `large`, `xlarge`.
    pub sizes: Vec<String>,
    pub max_running: u32,
    pub monthly_cap_micro_dollars: u64,
}

/// One provider's connection, never its key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Provider {
    pub name: String,
    pub connected: bool,
    /// The key's vault reference, `keychain:provider/boat/api-key@2`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// The vault's state when it isn't usable: "the vault is locked: …".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault: Option<String>,
    pub guard: Guard,
    /// This month's spend, by FTLL's count, in millionths of a dollar.
    pub spent_micro_dollars: u64,
    /// At or past 80% of the cap.
    pub warn: bool,
}

/// A rented machine. `provider_state` and `health` are separate on purpose: they can disagree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rented {
    /// The intent's id: what every command names.
    pub id: String,
    pub provider: String,
    pub name: String,
    pub size: String,
    pub duties: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    /// requested, starting, running, stopping, stopped, errored, deleted.
    pub provider_state: String,
    /// The provider's own word.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub provider_status: String,
    /// pending, pairing, registered, healthy, degraded, offline.
    pub health: String,
    /// What FTLL is doing to it: create, bootstrap, cancel, stop, resume, drain, delete.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub op: Option<String>,
    /// Its satellite, once it registered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// When the provider stops it by itself, Unix ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stops_at: Option<i64>,
    /// All billed sessions, including the current one.
    pub cost_micro_dollars: u64,
    /// Current billed session, or the last one while stopped. Older ledgers only have monthly totals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_micro_dollars: Option<u64>,
    pub created_at: i64,
    /// Running at the provider and healthy in FTLL.
    pub ready: bool,
}

/// Boat in the fleet snapshot (`machine::Fleet::rent`), for an admin: its connection and every
/// rented machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rent {
    pub provider: Provider,
    pub machines: Vec<Rented>,
}

/// What a drain ends with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum After {
    Stop,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Every provider's connection and every rented machine. Replies [`Reply::Status`].
    #[serde(rename = "provision.status")]
    Status,
    /// Connect `provider` with `key`, or replace its key. The key is checked with the provider
    /// first and kept only in the commander's vault. Replies [`Reply::Status`].
    #[serde(rename = "provision.connect")]
    Connect { provider: String, key: Secret },
    /// Remove `provider`'s key and stop its automation. Never stops or deletes a machine. Replies
    /// [`Reply::Disconnected`].
    #[serde(rename = "provision.disconnect")]
    Disconnect { provider: String },
    /// Set `provider`'s guardrails. Replies [`Reply::Status`].
    #[serde(rename = "provision.guard")]
    SetGuard { provider: String, guard: Guard },
    /// Rent one machine, within the guardrails. Replies [`Reply::Machine`] once it is recorded;
    /// it becomes ready in the background (`provision.status` follows it).
    #[serde(rename = "provision.add")]
    Add {
        provider: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        size: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ttl_secs: Option<u64>,
        /// `threads`, `builds`, `devices`.
        #[serde(default)]
        duties: Vec<String>,
    },
    /// Cancel an unfinished rental and remove its VM and disk. Refused once setup finishes.
    #[serde(rename = "provision.cancel")]
    Cancel { id: String },
    /// Stop a machine, keeping its disk. Work running on it ends. Replies [`Reply::Machine`].
    #[serde(rename = "provision.stop")]
    Stop { id: String },
    /// Resume a stopped machine, within the guardrails. Replies [`Reply::Machine`].
    #[serde(rename = "provision.resume")]
    Resume { id: String },
    /// Stop new work there, wait for running work, then `then`. Replies [`Reply::Machine`] once
    /// it has started.
    #[serde(rename = "provision.drain")]
    Drain { id: String, then: After },
    /// Delete a machine and its disk at the provider. Replies [`Reply::Machine`].
    #[serde(rename = "provision.delete")]
    Delete { id: String },
    /// Carry a machine whose setup failed on to ready. Replies [`Reply::Machine`].
    #[serde(rename = "provision.retry")]
    Retry { id: String },
}

impl Command {
    pub fn provider(&self) -> Option<&str> {
        match self {
            Command::Connect { provider, .. }
            | Command::Disconnect { provider }
            | Command::SetGuard { provider, .. }
            | Command::Add { provider, .. } => Some(provider),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "provision.status")]
    Status {
        providers: Vec<Provider>,
        machines: Vec<Rented>,
        /// This commander's VMs at a provider that no record knows: left alone.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        orphans: Vec<String>,
    },
    #[serde(rename = "provision.machine")]
    Machine { machine: Box<Rented> },
    #[serde(rename = "provision.disconnected")]
    Disconnected {
        /// FTLL machines still at the provider.
        remaining: u32,
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_never_prints() {
        let connect = Command::Connect {
            provider: "boat".into(),
            key: Secret::new("boat_CANARY"),
        };
        assert!(!format!("{connect:?}").contains("CANARY"));
        let json = serde_json::to_string(&crate::Command::Provision(connect.clone())).unwrap();
        assert!(json.starts_with(r#"{"command":"provision.connect""#), "{json}");
        assert_eq!(
            serde_json::from_str::<crate::Command>(&json).unwrap(),
            crate::Command::Provision(connect)
        );
    }
}
