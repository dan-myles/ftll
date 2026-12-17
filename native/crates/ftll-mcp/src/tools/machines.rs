//! `machine` (the model sees `ftll_machine`): the user's machines, with status and load.
//! Satellites from before it was renamed list it as `machines`; the commander answers both.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::commands;
use crate::registry::ToolSpec;

pub const NAME: &str = "machine";
/// Its name before M1, which older satellites still send.
pub const OLD_NAME: &str = "machines";

pub const TYPED: &[&str] = &["list", "status"];

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "The user's machines that run FTLL threads. `list` (the default) gives each one's id, \
name, whether it is online, how many runs it has going, whether it runs threads, whether it is a build or device host, and its labels \
(os, arch, toolchains such as xcode=16.4 or android-sdk=35); pass an id to the thread tool's `launch` to run \
there (only a machine that runs threads takes one). A build and simulator machine runs no threads: send it \
builds with `ftll_build` and simulators with `ftll_device`. `unavailable` says what a machine can't do and why \
(`ios: iOS simulators need macOS with Xcode`): don't ask a machine for it. `status` (with `machine`) adds its threads, load, link route and config state. `network` shows how \
the construct takes links. `doctor` checks a machine's agent setup; `fix` runs a fix it offered. \
`diagnose` runs `ftll doctor` on a machine and gives every finding. `diagnose`, `rename` and `remirror` need \
an admin device.",
    schema,
};

fn schema() -> Value {
    let mut schema = commands::schema(NAME, TYPED, json!({}), &["machine", "name", "fix"]);
    // `list` is the default: no argument is required.
    schema.as_object_mut().map(|schema| schema.remove("required"));
    schema
}

pub const USAGE: &str = "Call it with no arguments, or `action` set to `list`, or `status` with `machine`.";

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    #[default]
    List,
    Status {
        machine: ftll_protocol::MachineId,
    },
}

/// The arguments, `list` when there is no action.
pub fn action(arguments: &Value) -> Result<Action, crate::ToolResult> {
    if arguments.get("action").is_none_or(Value::is_null) {
        return Ok(Action::List);
    }
    super::parse(arguments, USAGE)
}

/// One machine as `list` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub online: bool,
    pub running_runs: u32,
    #[serde(default)]
    pub running_threads: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_slots: Option<u32>,
    pub os: String,
    /// The machine the asking thread runs on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yours: bool,
    // Build hosts and device mirrors (F1)
    /// New threads can run here; a build and simulator machine runs none.
    #[serde(default = "on")]
    pub runs_threads: bool,
    /// Draining: takes no new thread, build or lease.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub draining: bool,
    /// It runs builds for agents on any machine (`ftll_build`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub build_host: bool,
    /// It hosts simulators and emulators (`ftll_device`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub device_host: bool,
    /// What it has and offers: `os=macos`, `xcode=16.4`, `gpu`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// What it can't do, and why: `ios: iOS simulators need macOS with Xcode`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unavailable: Vec<String>,
}

fn on() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_is_the_default() {
        assert_eq!(action(&json!({})).unwrap(), Action::List);
        assert_eq!(action(&json!({ "action": "list" })).unwrap(), Action::List);
        assert_eq!(
            action(&json!({ "action": "status", "machine": "m" })).unwrap(),
            Action::Status { machine: "m".into() }
        );
        assert!(action(&json!({ "action": "reboot" })).is_err());
    }
}
