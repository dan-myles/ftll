//! `build` (the model sees `ftll_build`): run a command on one of the user's build hosts with
//! this thread's code (unit F2, `docs/FLEET.md` §3).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::registry::ToolSpec;

pub const NAME: &str = "build";

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "Run a command on one of the user's build hosts, such as a Mac with Xcode or a Linux \
box, with this thread's code: its commit plus uncommitted and untracked files. Call `hosts` first: it lists \
each build host with its labels (os=macos, xcode=16.4, android-sdk=35, rust=1.92) and how busy it is. \
`run` takes `command` (a shell line run from the checkout's root, or `dir`), and `labels` the host must have \
(`xcode>=16`, `os=linux`) or a `host` by name; it answers with the build's id at once, or waits up to `wait` \
seconds (at most 600) and gives the exit code and the end of the log. Builds queue when every matching host \
is busy. A host keeps each project's last build tree, so ignored outputs (target/, DerivedData, \
node_modules) carry over and a second build is incremental. `logs` reads the log from a byte offset; \
`status` gives state, exit code and artifacts; `artifacts` copies the files matched by `run`'s `artifacts` \
globs into a folder of this checkout; `cancel` stops it; `list` gives this thread's builds.",
    schema,
};

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {
                "type": "string",
                "enum": ["hosts", "run", "status", "logs", "cancel", "artifacts", "list"],
            },
            "command": {"type": "string", "description": "run: the shell line."},
            "target": {"type": "string", "maxLength": 128, "description": "run: optional display name for the build. To report progress, print [completed/total] at the start of a line, as Ninja does."},
            "labels": {
                "type": "array", "items": {"type": "string"},
                "description": "run: labels the host must have: key, key=value or key>=version."
            },
            "host": {"type": "string", "description": "run: one host by name or id."},
            "dir": {"type": "string", "description": "run: where to run, relative to the checkout."},
            "env": {
                "type": "object", "additionalProperties": {"type": "string"},
                "description": "run: up to 32 environment variables. Use secret:NAME to inject a vault secret at launch. Builds with secrets cannot publish artifacts."
            },
            "artifacts": {
                "type": "array", "items": {"type": "string"},
                "description": "run: globs of files or folders to keep, relative to the checkout (target/release/app, build/*.apk)."
            },
            "timeout": {"type": "integer", "description": "run: seconds, default 1800, at most 14400."},
            "key": {"type": "string", "description": "run: an idempotency key; a run with this thread's same key returns the first build."},
            "wait": {"type": "integer", "description": "run, status: seconds to wait for the build to end, at most 600."},
            "build": {"type": "string", "description": "The build's id."},
            "after": {"type": "integer", "description": "logs: the byte offset to read from; the last call's `next`."},
            "into": {"type": "string", "description": "artifacts: a folder in this checkout to write them into."},
        },
        "required": ["action"],
        "additionalProperties": false,
    })
}

pub const USAGE: &str = "Call it with `action`: `hosts`, `run` with `command`, `status`, `logs`, `cancel` or `artifacts` \
with `build`, or `list`.";

/// The most a call waits.
pub const MAX_WAIT_SECS: u64 = 600;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Hosts {},
    Run {
        command: String,
        #[serde(default)]
        target: Option<String>,
        #[serde(default)]
        labels: Vec<String>,
        #[serde(default)]
        host: Option<String>,
        #[serde(default)]
        dir: Option<String>,
        #[serde(default)]
        env: std::collections::BTreeMap<String, String>,
        #[serde(default)]
        artifacts: Vec<String>,
        #[serde(default)]
        timeout: Option<u64>,
        #[serde(default)]
        key: Option<String>,
        #[serde(default)]
        wait: Option<u64>,
    },
    Status {
        build: String,
        #[serde(default)]
        wait: Option<u64>,
    },
    Logs {
        build: String,
        #[serde(default)]
        after: Option<u64>,
    },
    Cancel {
        build: String,
    },
    Artifacts {
        build: String,
        into: String,
    },
    List {},
}

pub fn action(arguments: &Value) -> Result<Action, crate::ToolResult> {
    super::parse(arguments, USAGE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_parse_and_strays_are_refused() {
        let run = action(
            &json!({"action": "run", "command": "cargo test", "labels": ["os=macos"], "env": {"A": "1"}}),
        )
        .unwrap();
        assert!(matches!(run, Action::Run { ref command, .. } if command == "cargo test"));
        assert_eq!(action(&json!({"action": "hosts"})).unwrap(), Action::Hosts {});
        assert!(
            action(&json!({"action": "run"})).is_err(),
            "a run needs a command"
        );
        assert!(
            action(&json!({"action": "list", "thread": "t1"})).is_err(),
            "no caller from arguments"
        );
    }
}
