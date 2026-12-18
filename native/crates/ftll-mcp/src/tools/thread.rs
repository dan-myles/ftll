//! `thread` (the model sees `ftll_thread`): start threads on any machine, follow them, talk to
//! them, and everything else the app does to a thread.

use ftll_protocol::{MachineId, ProjectId, RunId, RuntimeMode, ThreadId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::commands;
use crate::registry::ToolSpec;

pub const NAME: &str = "thread";

/// Turn items `read` returns when the agent doesn't say, and the most it may ask for.
pub const READ_DEFAULT: u32 = 20;
pub const READ_MAX: u32 = 200;
/// Seconds `wait` waits when the agent doesn't say, and the most it may ask for. Below the
/// execution timeout FTLL gives OpenCode for its tools.
pub const WAIT_DEFAULT: u64 = 300;
pub const WAIT_MAX: u64 = 900;
/// Threads `list` and `search` return at most.
pub const LIST_MAX: u32 = 100;
/// The largest `output_schema`, as JSON.
pub const MAX_SCHEMA: usize = 8 * 1024;

/// Where a message to an agent outside FTLL goes: `agent:<name>`, its mailbox.
pub const AGENT_PREFIX: &str = "agent:";

/// The actions typed here; the rest are one command each ([`commands::ROWS`]).
pub const TYPED: &[&str] = &[
    "launch",
    "delegate",
    "list",
    "search",
    "read",
    "wait",
    "send",
    "steer",
    "interrupt",
    "organize",
    "settle",
    "move",
];

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "FTLL's threads: other agents on any of the user's machines. Start them, follow them, \
talk to them, and do to a thread anything the user can in FTLL's app.\n\n\
`launch` starts a thread with `brief` as its first message (in your project unless you may name another; \
`machine`, `model`, `runtime_mode`, `worktree` with `base`) and returns its id. `delegate` launches one and waits \
for its result: its last message, or with `output_schema` a JSON value matching that schema; if it isn't \
done in `timeout_secs` you get its id to `wait` on. `wait` waits until a thread finishes its turn and returns \
its last message (or, with `output_schema`, the JSON in it, checked). `send` sends a thread a message: `mode` \
`auto` (after its current turn, or now; the default), `queue`, `steer` (into the running turn) or `restart` \
(stop the turn, then send); `fresh_context` clears its memory of the conversation first. The receiving agent \
sees who sent it and can answer with `send` back to you. To answer an agent outside FTLL, send to the \
`agent:<name>` its message named. `read` shows a thread's transcript, newest last (`last`, `before` to page \
back, `activity` for tool calls and commands too). `list` lists threads (`scope`: `children`, the default, \
`project` or `all`); `search` finds them by words. `interrupt` stops its turn; `organize` puts it on a \
`shelf` (`pinned`, `settled`, `snoozed` with `until`, `archived`, `active`); `settle` is `organize` to \
settled. `move` moves it to `machine` (one with a checkout of its project): its transcript, its session, its branch with unpushed commits and uncommitted edits; refused while it runs unless `interrupt`, which stops its turn first. It waits for the move and says how it went. `move_project` moves an idle `thread` into `project` on the same `machine` with a new id, fresh session and no old grants. Only an outside device with operate access can do this. One-command actions: rename, retitle, fork (from `item`), side_chat (a fork linked under its idle parent), clear, compact, rewind (to `item`), delete, \
resume, resume_at (`resume`: `after`, its finished-run count, and `at`, ms since the epoch, or null to take it back), \
`logins` (current revision and choices), `login_set` (outside devices with operate access only, on the user's request), \
configure (`model`, `variant`), runtime_mode, revoke_grant, slash (`name`, `arguments`), \
queued_send_now, queued_update, queued_remove, queued_move, retry_delivery, discard_delivery. `link_issue` \
(`number`, or none to unlink) links an issue of the thread's project to it.",
    schema,
};

fn schema() -> Value {
    let properties = json!({
        "revision": {
            "type": "integer", "minimum": 0,
            "description": "login_set: current.revision from logins."
        },
        "selection": {
            "description": "login_set: the string default to follow the machine, or an object with pin copied from one choice."
        },
        "brief": {
            "type": "string",
            "description": "launch, delegate: the new thread's first message, its whole job."
        },
        "project": {
            "type": "string",
            "description": "launch, delegate: the project. Leave it out to use yours."
        },
        "machine": {
            "type": "string",
            "description": "launch, delegate: the machine to run on (see the machine tool). Leave it out to let FTLL place it. move: where to."
        },
        "interrupt": {
            "type": "boolean",
            "description": "move: stop its turn first instead of refusing while it runs."
        },
        "model": {
            "type": "string",
            "description": "launch, delegate: `provider/model` for the new thread. Leave it out to use the swarm's preferred worker model for its `purpose`, else your own model."
        },
        "purpose": {
            "type": "string",
            "enum": ["implementation", "review"],
            "description": "launch, delegate: what the thread is for, which picks the swarm's preferred worker model when `model` is left out. `implementation` when left out."
        },
        "title": {
            "type": "string",
            "description": "launch, delegate: the new thread's title. rename: the new title."
        },
        "runtime_mode": {
            "type": "string",
            "enum": ["approval_required", "auto_accept_edits", "auto", "full_access"],
            "description": "launch, delegate: what the new thread may do without asking."
        },
        "worktree": {
            "type": "boolean",
            "description": "launch, delegate: work in a new git worktree on a new branch."
        },
        "base": {
            "type": "string",
            "description": "launch, delegate with `worktree`: the branch or ref it starts from."
        },
        "thread": {
            "type": "string",
            "description": "The thread's id, as launch or list gave it; for send, also `agent:<name>`."
        },
        "text": {
            "type": "string",
            "description": "send, steer: the message."
        },
        "mode": {
            "type": "string",
            "enum": ["auto", "queue", "steer", "restart"],
            "description": "send: how it is delivered (`auto` by default)."
        },
        "fresh_context": {
            "type": "boolean",
            "description": "send: clear the thread's memory of the conversation first."
        },
        "output_schema": {
            "type": "object",
            "description": "launch, delegate, send, wait: a JSON Schema the result must match. The thread is asked to end its answer with one such JSON value, and wait returns it, checked."
        },
        "last": {
            "type": "integer", "minimum": 1, "maximum": READ_MAX,
            "description": "read: how many transcript entries (20 by default)."
        },
        "before": {
            "type": "integer", "minimum": 0,
            "description": "read: entries before this position, to page back; `read` returns the next `before`."
        },
        "activity": {
            "type": "boolean",
            "description": "read: tool calls, commands and file changes too, not only the messages."
        },
        "timeout_secs": {
            "type": "integer", "minimum": 1, "maximum": WAIT_MAX,
            "description": "wait, delegate: the most seconds to wait (300 by default). Call wait again to keep waiting."
        },
        "scope": {
            "type": "string",
            "enum": ["children", "project", "all"],
            "description": "list: threads you started (default), your project's, or every thread you may see."
        },
        "query": {
            "type": "string",
            "description": "search: words in titles and messages."
        },
        "limit": {
            "type": "integer", "minimum": 1, "maximum": LIST_MAX,
            "description": "list, search: how many at most."
        },
        "shelf": {
            "type": "string",
            "enum": ["active", "pinned", "settled", "snoozed", "archived"],
            "description": "organize: where the thread goes."
        },
        "until": {
            "type": "integer",
            "description": "organize to snoozed: until when (Unix ms); left out, until something happens."
        }
    });
    commands::schema(
        NAME,
        TYPED,
        properties,
        &[
            "item",
            "after",
            "variant",
            "grant",
            "name",
            "arguments",
            "id",
            "to",
        ],
    )
}

/// How the tool is called, for an agent that got it wrong.
pub const USAGE: &str = "Call it with `action` set to `launch` or `delegate` (with `brief`), `list`, \
`search` (with `query`), `read`, `wait`, `interrupt`, `settle` (each with `thread`), `send` (with `thread` and \
`text`), `organize` (with `thread` and `shelf`), or one of the one-command actions the description lists.";

/// The typed actions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Launch(Launch),
    Delegate(Delegate),
    List(List),
    Search(Search),
    Read(Read),
    Wait(Wait),
    Send(Send),
    Steer(Steer),
    Interrupt(Target),
    Organize(Organize),
    Settle(Target),
    Move(Move),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Launch {
    pub brief: String,
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub machine: Option<MachineId>,
    #[serde(default)]
    pub model: Option<String>,
    // Hub finish (H11)
    #[serde(default)]
    pub purpose: Option<ftll_protocol::hub::Purpose>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub runtime_mode: Option<RuntimeMode>,
    #[serde(default)]
    pub worktree: bool,
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default)]
    pub output_schema: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Delegate {
    #[serde(flatten)]
    pub launch: Launch,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListScope {
    #[default]
    Children,
    Project,
    All,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct List {
    #[serde(default)]
    pub scope: ListScope,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Search {
    pub query: String,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Read {
    pub thread: ThreadId,
    #[serde(default)]
    pub last: Option<u32>,
    #[serde(default)]
    pub before: Option<u64>,
    #[serde(default)]
    pub activity: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wait {
    pub thread: ThreadId,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
    #[serde(default)]
    pub output_schema: Option<Value>,
}

/// How a message is delivered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendMode {
    /// After the thread's current turn, or now when it has none.
    #[default]
    Auto,
    Queue,
    /// Into the running turn, before the agent's next model call.
    Steer,
    /// Stop the running turn, then send.
    Restart,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Send {
    pub thread: ThreadId,
    pub text: String,
    #[serde(default)]
    pub mode: SendMode,
    #[serde(default)]
    pub fresh_context: bool,
    #[serde(default)]
    pub output_schema: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Steer {
    pub thread: ThreadId,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub thread: ThreadId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShelfName {
    Active,
    Pinned,
    Settled,
    Snoozed,
    Archived,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Organize {
    pub thread: ThreadId,
    pub shelf: ShelfName,
    #[serde(default)]
    pub until: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Move {
    pub thread: ThreadId,
    #[serde(default)]
    pub machine: Option<MachineId>,
    // Thread transfer (H9)
    /// Stop its turn first instead of refusing while it runs.
    #[serde(default)]
    pub interrupt: bool,
}

/// What `launch` returns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Launched {
    pub thread: ThreadId,
    pub machine: MachineId,
    /// The run the brief started, once the machine took it; `None` while it waits for the
    /// machine to come back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<RunId>,
    pub status: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::parse;

    #[test]
    fn actions_parse_from_what_a_model_writes() {
        let launch: Action = parse(
            &json!({ "action": "launch", "brief": "Reply with exactly: pong", "machine": "studio", "worktree": true }),
            USAGE,
        )
        .unwrap();
        let Action::Launch(launch) = launch else {
            panic!("a launch")
        };
        assert_eq!(launch.machine, Some("studio".into()));
        assert!(launch.worktree);
        let list: Action = parse(&json!({ "action": "list", "extra": 1 }), USAGE).unwrap();
        assert_eq!(list, Action::List(List::default()));
        let send: Action = parse(
            &json!({ "action": "send", "thread": "t1", "text": "hi", "mode": "steer" }),
            USAGE,
        )
        .unwrap();
        assert!(matches!(
            send,
            Action::Send(Send {
                mode: SendMode::Steer,
                ..
            })
        ));
        let delegate: Action = parse(
            &json!({ "action": "delegate", "brief": "b", "timeout_secs": 5, "output_schema": { "type": "object" } }),
            USAGE,
        )
        .unwrap();
        let Action::Delegate(delegate) = delegate else {
            panic!("a delegate")
        };
        assert_eq!(delegate.timeout_secs, Some(5));
        assert_eq!(delegate.launch.output_schema, Some(json!({ "type": "object" })));
    }

    #[test]
    fn a_wrong_call_says_how_the_tool_is_called() {
        let error = parse::<Action>(&json!({ "action": "launch" }), USAGE).unwrap_err();
        assert!(error.error);
        assert!(error.text.contains("brief"), "{}", error.text);
        assert!(error.text.contains(USAGE));
    }
}
