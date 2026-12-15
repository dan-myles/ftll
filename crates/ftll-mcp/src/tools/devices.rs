//! `device` (the model sees `ftll_device`, unit F1): simulators, emulators and enrolled phones on
//! the user's device hosts, leased to the calling thread through each host's Simlock
//! (docs/FLEET.md §4). Its actions follow Simlock's own MCP tools, so an agent that knows Simlock
//! knows these. The caller is the thread the call comes from, never an argument.

use ftll_protocol::fleet::Platform;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::registry::ToolSpec;

pub const NAME: &str = "device";

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "Simulators, emulators and phones on the user's device hosts (Macs with Xcode, machines with \
the Android SDK), one leased to this thread at a time, from any machine. `hosts` lists the device hosts with \
what each can lease; call it first. `lease` (`platform` ios or android, optional exact `model` such as \
\"iPhone 16 Pro\", `os` such as \"18.4\" or \">=18\", `host`, `labels` the host must have such as \"xcode>=16\" or \"gpu\", `physical` for an enrolled \
phone) waits while the \
host boots one and answers the lease. The lease lasts while this thread works and is released when the thread \
settles; `release` gives it back sooner. `status` says what this thread holds. `run` runs one `simctl`, `adb` or \
`devicectl` command (`tool`, `args`) on the leased device, on its host: leave the device out, it is filled in. \
Build with `ftll_build` on the same host so file paths line up. The user watches the device live in FTLL.",
    schema,
};

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": { "type": "string", "enum": ["hosts", "lease", "status", "release", "run"] },
            "platform": { "type": "string", "enum": ["ios", "android"] },
            "model": { "type": "string" },
            "os": { "type": "string" },
            "host": { "type": "string" },
            "physical": { "type": "boolean" },
            "labels": { "type": "array", "items": { "type": "string" }, "maxItems": ftll_protocol::fleet::MAX_LABELS },
            "tool": { "type": "string", "enum": ["simctl", "adb", "devicectl"] },
            "args": { "type": "array", "items": { "type": "string" }, "maxItems": ftll_protocol::fleet::MAX_RUN_ARGS },
        },
        "required": ["action"],
    })
}

pub const USAGE: &str = "Call it with `action`: `hosts`, `lease` with `platform`, `status`, `release`, or `run` with `tool` and `args`.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Hosts,
    Lease {
        platform: Platform,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        os: Option<String>,
        #[serde(default)]
        host: Option<String>,
        #[serde(default)]
        physical: bool,
        /// Label requirements the host must meet: `key`, `key=value` or `key>=version`.
        #[serde(default)]
        labels: Vec<String>,
    },
    Status,
    Release,
    Run {
        tool: String,
        #[serde(default)]
        args: Vec<String>,
    },
}

pub fn action(arguments: &Value) -> Result<Action, crate::ToolResult> {
    super::parse(arguments, USAGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_read_as_simlock_names_them() {
        assert_eq!(
            action(&json!({ "action": "lease", "platform": "ios", "model": "iPhone 16" })).unwrap(),
            Action::Lease {
                platform: Platform::Ios,
                model: Some("iPhone 16".into()),
                os: None,
                host: None,
                physical: false,
                labels: Vec::new(),
            }
        );
        assert!(
            action(&json!({ "action": "lease" })).is_err(),
            "a lease names its platform"
        );
        assert_eq!(
            action(&json!({ "action": "run", "tool": "simctl", "args": ["listapps"] })).unwrap(),
            Action::Run {
                tool: "simctl".into(),
                args: vec!["listapps".into()]
            }
        );
    }
}
