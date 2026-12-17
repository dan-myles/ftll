//! The rest of FTLL as tools (unit M1): projects, swarms, the Inbox, automations, git, files,
//! terminals, settings, accounts, loadouts, a swarm's memory for outside agents, and an outside
//! agent's own mailbox. Most actions are one command each ([`super::commands`]); the typed ones
//! are named in each tool's `TYPED` and parsed here.

use ftll_protocol::ThreadId;
use ftll_protocol::files::Scope;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::commands;
use crate::registry::ToolSpec;

/// A tool whose actions are all one command each, or typed ones named here.
const fn spec(name: &'static str, description: &'static str, schema: fn() -> Value) -> ToolSpec {
    ToolSpec {
        name,
        description,
        schema,
    }
}

pub const AUTOPILOT: &str = "autopilot";
pub const AUTOPILOT_SPEC: ToolSpec = spec(
    AUTOPILOT,
    "Autopilot for a thread's linked pull request. Give `thread` and `action`. Read `status`, ask the user to turn it `on` or resume it, `pause` it or turn it `off`. Only a person can approve a start or change the merge policy.",
    || commands::schema(AUTOPILOT, &[], json!({}), &["thread"]),
);

// project

pub const PROJECT: &str = "project";
pub const PROJECT_TYPED: &[&str] = &[];
pub const PROJECT_SPEC: ToolSpec = spec(
    PROJECT,
    "The user's projects, each a git repository. `list` lists them with their checkouts; `add` adds the \
repository at `url` (https://host/owner/repo or git@host:owner/repo), cloned onto `machine` through the \
Construct. Pass `destination` with an optional `parent` path and `folder` name for a background job. `import` creates a thread with `messages` (user and assistant text, up to 512 messages and 256 KB in total) above a fresh session. The model does not see that history automatically. \
 `pin`, \
`archive`, `trust` change one; `identity` sets its display `name` and `icon` (omit to clear), and optionally `color`; `models` and `slash_commands` list what its agent harness offers, `usage_limits` the \
account's allowance; `worktrees` \
lists its git worktrees on an optional `machine` or the machine of a `thread`; `resolve_pr` looks up a pull request. Its GitHub pull requests go through the Construct: \
`prs` (`filter`: open, review_requested, mine, closed; `query` in GitHub's search syntax, optional `captain` id for a named swarm's linked PRs among the first 100 matches), `pr` \
(`number`) reads one with its checks, reviews, inline comments, stack and files, `pr_diff` (`number`, optional reviewed `head`) its diff, `pr_guide` (`number`, `head`, `thread` in this project) uses the text model for a review guide, and `pr_act` \
(`number`, `act`: comment with `body`; line_comment with reviewed `head`, `path`, `side` LEFT or RIGHT, `line`, optional first line `start`, and `body`; line_reply with the thread root `parent` id and `body`; review with reviewed `head`, `verdict` approve, request_changes or comment and `body`; \
merge with `method` squash, merge or rebase, `head` the commit reviewed and `delete_branch`; labels or reviewers \
with `add` and `remove`; close; reopen; ready) acts on one. Its issues the same way: `issues` (`filter`: open, \
assigned, created, closed; `query`), `issue` (`number`), and `issue_act` (`number`, `act`: comment with `body`; \
close with `reason` completed or not_planned; reopen; labels or assignees with `add` and `remove`). `clone` (`url`, optional `parent`, `machine`) \
clones a repository on a machine as a new project, in the background: `clones` shows its progress, \
`clone_cancel` (`job`) stops it, `repos` lists the Construct's GitHub repositories. `init` makes the project's \
folder a git repository with an optional `remote`. `github_budget` reads the construct's last GitHub API limits. `scripts` (`thread`) lists the repository's own scripts (ftll.json or t3.json) and \
the ports a running one listens on; `run_script` and `stop_script` (`thread`, `script`) run and stop one, once \
the user trusted the project.",
    project_schema,
);

fn project_schema() -> Value {
    commands::schema(
        PROJECT,
        PROJECT_TYPED,
        json!({
            "name": {"type":"string", "description":"Project name."},
            "color": {"type":"string", "enum":["mint", "blue", "coral", "gold", "mauve", "slate"]},
            "icon": {"type":"string", "enum":["branch", "web", "terminal", "server", "docs", "bot", "tools"]},
            "messages": {"type":"array", "minItems":1, "maxItems":512, "items":{
                "type":"object", "required":["role","text"], "properties":{
                    "role":{"type":"string","enum":["user","assistant"]}, "text":{"type":"string"}
                }
            }}
        }),
        &[
            "project",
            "path",
            "machine",
            "model",
            "pinned",
            "archived",
            "trust",
            "pr",
            "captain",
            // Pull requests and issues
            "number",
            "filter",
            "limit",
            "act",
            "head",
            "side",
            "line",
            "start",
            "body",
            "verdict",
            "method",
            "delete_branch",
            "add",
            "remove",
            "reason",
            // Projects and scripts (U5)
            "thread",
            "url",
            "destination",
            "remote",
            "parent",
            "job",
            "query",
            "script",
        ],
    )
}

// swarm

pub const SWARM: &str = "swarm";
pub const SWARM_TYPED: &[&str] = &[
    "list", "peers", // Batches (H10)
    "launch", "status", "cancel", "report",
];
pub const SWARM_SPEC: ToolSpec = spec(
    SWARM,
    "Swarms: a project's standing orchestrator, its inbox and wake loop. `list` shows every project's \
swarm, its state and what waits for it. A named swarm's orchestrator uses `peers` to find other named \
swarms in its project. Use their current `thread` with ftll_thread read or send. `enable` (with `project`, optional `goal` and `machine`), `disable`, \
`configure` (`settings`), `wake` (look at its inbox now) and `reset` (clear a tripped breaker) need a device \
that may operate. Named swarms are a project's other standing orchestrators, each with its own threads and \
Drive, by `captain` id: `create_named` (`captain`, `project`, `name`, optional `settings`, `runs_on`), \
`promote` (`captain`, `thread`, `name`), `configure_named`, `archive`, `restore`, `demote` (back to a plain \
thread), `delete`, `add_thread` and `release_thread` (`thread`), `wake_named`, `reset_named`, and its Drive: \
`drive_list`, `drive_read`, `drive_history` (`path`), `drive_write` (`path`, `text`, `expected_revision`). \
Batches fan one ask out to many agents: `launch` (`title`, `brief` with `{key}` and `{input}`, `items`: keys or \
{key, input, brief, project}. An item may name a project attached to this named swarm. The home repo is the default. Optional `stages` (ordered follow-up prompts per result), `models`, `max_parallel` (4), `retry` ({attempts: 2, failed: true}), `collect` \
(report, review each successful result with another agent, or none), `placement`, `worktree`). From a thread it belongs to your swarm; outside FTLL give `project` and \
optional `captain`. It settles once, with one batch_settled event for the swarm. `status` (optional `batch`) shows \
each item's state, machine and answer; `cancel` (`batch`) stops it; `report` (`batch`) reads every item's final \
answer once it settles.",
    swarm_schema,
);

fn swarm_schema() -> Value {
    commands::schema(
        SWARM,
        SWARM_TYPED,
        json!({}),
        &[
            "project",
            "goal",
            "machine",
            "settings",
            // Named swarms (H7)
            "captain",
            "name",
            "thread",
            "runs_on",
            "path",
            "text",
            "revision",
            "expected_revision",
            // Batches (H10)
            "batch",
            "title",
            "brief",
            "items",
            "models",
            "max_parallel",
            "retry",
            "collect",
            "stages",
            "placement",
            "worktree",
        ],
    )
}

// queue

pub const QUEUE: &str = "queue";
pub const QUEUE_TYPED: &[&str] = &["list"];
pub const QUEUE_SPEC: ToolSpec = spec(
    QUEUE,
    "The user's Inbox: every decision waiting on them across the fleet (approvals, agents' questions, \
swarms' notices, alerts). `list` shows them, first first, each with its `entry` key. `answer` answers one \
(`entry`, `answer`); `pause` holds notifications (`until`). `questions` and `answer_question` are the \
questions agents asked with ask_user. Answering is the user's: agents in threads can't.",
    queue_schema,
);

fn queue_schema() -> Value {
    commands::schema(
        QUEUE,
        QUEUE_TYPED,
        json!({}),
        &["entry", "answer", "until", "question"],
    )
}

// automation

pub const AUTOMATION: &str = "automation";
pub const AUTOMATION_TYPED: &[&str] = &["list"];
pub const AUTOMATION_SPEC: ToolSpec = spec(
    AUTOMATION,
    "Automations: schedules, triggers and webhooks that start or wake threads. `list` shows them with \
their next and last fires. `create` (`project`, `draft`), `update`, `pause`, `resume`, `delete` and `run` \
(fire it now) change one; `preview` puts a `schedule` in words. A draft's `action` wakes a swarm (`captain` for a \
named one), starts a thread from a `template` (its `captain` makes it one of that swarm's agents), continues a \
thread, or launches a batch (`kind: launch_swarm`, with `brief`, `items` or, for a webhook, `items_from`: a JSON \
pointer into the call's body). Webhook secrets never travel through tools.",
    automation_schema,
);

fn automation_schema() -> Value {
    commands::schema(
        AUTOMATION,
        AUTOMATION_TYPED,
        json!({}),
        &["project", "automation", "draft", "schedule"],
    )
}

// git

pub const GIT: &str = "git";
pub const GIT_TYPED: &[&str] = &["status", "pr"];
pub const GIT_SPEC: ToolSpec = spec(
    GIT,
    "Git in a thread's workspace, on its machine. `status` (branch, ahead and behind, changed files), \
`diff` (`diff`: uncommitted by default, or branch, turn, commit), `commits`, `push_preview` (outgoing commits and changed files), `refs`, `branch` (`name`, \
`from`, `stay` to keep the current checkout), `switch` (`branch`), `remove_worktree`, `draft_message` (`git_action`: the thread's model writes the \
commit or PR text), `act` (`git_action`: commit, push, create_pr, commit_push, commit_push_pr, with `commit` and \
`pr` texts), `forge`, `pr` (its linked pull request's state), `link_pr`, `unlink_pr`, `watch_pr`, \
`refresh_pr`, `refresh`, `pull` (fast-forward only). `restore_plan` (`run`) lists what putting the files \
back to before that turn changes; `restore` (`run`, `expect`: the plan's `now`) does it, saving the versions it \
replaces; `restore_undo` (`kept`) puts those back. Every action takes `thread`.",
    git_schema,
);

fn git_schema() -> Value {
    commands::schema(
        GIT,
        GIT_TYPED,
        json!({
            "thread": { "type": "string", "description": "The thread whose workspace it is." },
            "paths": { "type":"array","items":{"type":"string"},"description":"act or restore: select exact changed files, omit for all" },
            "reviewed": { "type":"string", "description":"act: digest returned by push_preview" },
            "stay": { "type": "boolean", "description": "branch: create the branch without switching to it." }
        }),
        &[
            "query",
            "limit",
            "name",
            "from",
            "branch",
            "force",
            "diff",
            "git_action",
            "commit",
            "pr",
            "watch",
            // Projects and scripts (U5)
            "run",
            "expect",
            "kept",
        ],
    )
}

// files

pub const FILES: &str = "files";
pub const FILES_TYPED: &[&str] = &["grep"];
/// Matched lines `grep` returns at most.
pub const GREP_MAX: u32 = 500;
pub const FILES_SPEC: ToolSpec = spec(
    FILES,
    "Files in a thread's checkout or a project's folder, on the machine that has them. `scope` is \
{\"thread\":<id>} or {\"project\":<id>}. `list` (`dir`), `read` (`path`; gives the hash `write` needs), \
`write` (`path`, `text`, `base`: only over the version you read, only inside the scope), `find` (paths, \
fuzzy), `search` (the composer's path search, with `project`), `grep` (`pattern`, `regex`, \
`case_sensitive`: lines in files), `editors` and `open` (in an editor on that machine).",
    files_schema,
);

fn files_schema() -> Value {
    commands::schema(
        FILES,
        FILES_TYPED,
        json!({
            "pattern": { "type": "string", "description": "grep: the text or regular expression." },
            "regex": { "type": "boolean", "description": "grep: `pattern` is a regular expression." },
            "case_sensitive": { "type": "boolean", "description": "grep: match case exactly." }
        }),
        &[
            "scope", "dir", "path", "text", "base", "query", "limit", "project", "editor", "line",
        ],
    )
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum FilesAction {
    Grep {
        scope: Scope,
        pattern: String,
        #[serde(default)]
        regex: bool,
        #[serde(default)]
        case_sensitive: bool,
        #[serde(default)]
        limit: Option<u32>,
    },
}

pub const FILES_USAGE: &str = "Call grep with `scope` ({\"thread\":…} or {\"project\":…}) and `pattern`.";

// terminal

pub const TERMINAL: &str = "terminal";
pub const TERMINAL_TYPED: &[&str] = &["list", "open", "run", "read", "close"];
/// The longest a terminal call waits for output, and its default.
pub const TERMINAL_WAIT_MAX_MS: u64 = 30_000;
pub const TERMINAL_WAIT_MS: u64 = 2_000;
/// The most output a terminal call returns.
pub const TERMINAL_OUTPUT_MAX: usize = 32 * 1024;
pub const TERMINAL_SPEC: ToolSpec = spec(
    TERMINAL,
    "Terminals in a thread's workspace, the same ones the user sees in the app. `list` lists a \
thread's terminals; `open` starts one (`terminal` names it, `command` runs first); `run` types `input` and \
Enter into it and returns the output that follows within `wait_ms`; `read` returns output after `after` (the \
`offset` an earlier call gave); `close` stops it. Output has its colours stripped and is cut to the newest 32 \
KB.",
    terminal_schema,
);

fn terminal_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": { "type": "string", "enum": TERMINAL_TYPED, "description": "What to do." },
            "thread": { "type": "string", "description": "The thread whose terminals they are." },
            "terminal": { "type": "string", "description": "open, run, read, close: the terminal's name (letters, digits, `.`, `_`, `-`). `agent` by default." },
            "command": { "type": "string", "description": "open: a command typed into the new shell." },
            "input": { "type": "string", "description": "run: what to type; Enter follows." },
            "after": { "type": "integer", "minimum": 0, "description": "read: output after this offset." },
            "wait_ms": { "type": "integer", "minimum": 0, "maximum": TERMINAL_WAIT_MAX_MS, "description": "open, run, read: how long to collect output (2000 by default)." }
        },
        "required": ["action", "thread"]
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TerminalAction {
    List {
        thread: ThreadId,
    },
    Open {
        thread: ThreadId,
        #[serde(default)]
        terminal: Option<String>,
        #[serde(default)]
        command: Option<String>,
        #[serde(default)]
        wait_ms: Option<u64>,
    },
    Run {
        thread: ThreadId,
        #[serde(default)]
        terminal: Option<String>,
        input: String,
        #[serde(default)]
        wait_ms: Option<u64>,
    },
    Read {
        thread: ThreadId,
        #[serde(default)]
        terminal: Option<String>,
        #[serde(default)]
        after: Option<u64>,
        #[serde(default)]
        wait_ms: Option<u64>,
    },
    Close {
        thread: ThreadId,
        #[serde(default)]
        terminal: Option<String>,
    },
}

pub const TERMINAL_USAGE: &str =
    "Call it with `action` (list, open, run, read, close) and `thread`; run takes `input`.";

// settings

pub const SETTINGS: &str = "settings";
pub const SETTINGS_SPEC: ToolSpec = spec(
    SETTINGS,
    "FTLL's settings, as Settings shows them. `get` reads every value with where it is set; `set` \
changes one (`key`, `value`, `level`) and needs an admin device; `default_runtime_mode` is the mode new \
threads start in; `mcp_assignments` and `mcp_assign` place MCP servers; `backups` lists the construct's \
backups and where they live, and `backup_now` takes one. `updates` shows the fleet's FTLL versions, channel and any newer release; `update_check` looks for one now. `slack_list` lets an admin browse the bot's workspace, channels or members by name. Pass `next` back as `cursor` for another page. `usage` reports tokens and costs by model over `days`. Set `threads.slots` at machine level to a positive integer to cap concurrent threads, or 0 for unlimited. Set `worktrees.repositories` at project level to two to eight {project, folder} entries, owner first. Use registered project IDs and non-overlapping relative folders. Set `usage.prices` to a list of {model, input, output, cache_read, cache_write} in USD per million tokens.",
    settings_schema,
);

fn settings_schema() -> Value {
    commands::schema(
        SETTINGS,
        &[],
        json!({
            "list":{"type":"string","enum":["workspace","channels","members"]},
            "cursor":{"type":"string","description":"The next page from slack_list."}
        }),
        &["key", "value", "level", "expect", "mode", "server", "on", "days"],
    )
}

// account

pub const ACCOUNT: &str = "account";
pub const ACCOUNT_TYPED: &[&str] = &["list"];
pub const ACCOUNT_SPEC: ToolSpec = spec(
    ACCOUNT,
    "The providers and accounts agents use, by name and state only, never a key. `list` gives a machine's \
providers and their accounts, whether each is ready and in use; `vault` lists the construct's accounts and \
their state; `local` what a machine's OpenCode holds that FTLL doesn't manage. Adding, signing in to, \
switching and removing accounts happen in the app, never through tools.",
    account_schema,
);

fn account_schema() -> Value {
    commands::schema(ACCOUNT, ACCOUNT_TYPED, json!({}), &["machine"])
}

// loadout

pub const LOADOUT: &str = "loadout";
pub const LOADOUT_SPEC: ToolSpec = spec(
    LOADOUT,
    "Agent setups FTLL pushes to every machine (loadouts: MCP servers, skills, agents, rules), the MCP \
catalog and Executor. Reading needs nothing more; changing needs an admin device. Secret values never \
travel through tools: `secret_names` lists names only.",
    loadout_schema,
);

fn loadout_schema() -> Value {
    commands::schema(
        LOADOUT,
        &[],
        json!({}),
        &[
            "name",
            "loadout",
            "expect",
            "assignment",
            "machine",
            "project",
            "server",
            "mode",
        ],
    )
}

// memory

pub const MEMORY: &str = "memory";
pub const MEMORY_SPEC: ToolSpec = spec(
    MEMORY,
    "A swarm's memory files, for agents outside FTLL (threads use project_memory). `list`, `read` \
(`path`, `revision`), `history`, `diff`, and as the user: `write` (`text`, `expected_revision`), `revert`, \
`habit`, `request_open`, `request_set`. Dreams: `dream_list`, and as the user `dream` (start one now), \
`dream_configure` (`config`), `dream_revert` (`run`). Every action takes `project`.",
    memory_schema,
);

fn memory_schema() -> Value {
    commands::schema(
        MEMORY,
        &[],
        json!({}),
        &[
            "project",
            "path",
            "revision",
            "text",
            "expected_revision",
            "habit",
            "habit_action",
            "request",
            "open",
            // Dreaming (H8)
            "run",
            "config",
        ],
    )
}

// Artifacts (H5): a swarm's artifacts, for outside agents

pub const ARTIFACT: &str = "artifact";
pub const ARTIFACT_SPEC: ToolSpec = spec(
    ARTIFACT,
    "A swarm's artifacts, for agents outside FTLL (threads publish with project_artifact). `list` \
(`archived`), `read` (`slug`, `version`), `history`, and as the user: `pin` (`pinned`), `archive` (`archived`; \
false restores), `tag` (`tags`), `comment` (`version`, `anchor`, `text`, `parent`), `resolve` (`comment`, \
`resolved`), `kv` (its interactive HTML's key-value store: read it, or with `set` `{key, value}` write one \
key, a null value removing it). Every action takes `project` and, but `list`, `slug`.",
    artifact_schema,
);

fn artifact_schema() -> Value {
    commands::schema(
        ARTIFACT,
        &[],
        json!({}),
        &[
            "project", "slug", "version", "archived", "pinned", "tags", "anchor", "text", "parent",
            "comment", "resolved", // H1: the Artifact Studio's store
            "set",
        ],
    )
}

// inbox: an outside agent's mailbox

pub const INBOX: &str = "inbox";
/// Messages one `read` returns at most.
pub const INBOX_MAX: u32 = 50;
pub const INBOX_SPEC: ToolSpec = spec(
    INBOX,
    "Your mailbox, as an agent outside FTLL: what FTLL's threads sent you with the thread tool's \
`send` to `agent:<your name>`. `read` returns messages after `after` (by default, the ones you haven't read) \
and marks them read; `wait` waits up to `timeout_secs` for one to arrive. Answer a message with the thread \
tool's `send` to the thread it names.",
    inbox_schema,
);

fn inbox_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": { "type": "string", "enum": ["read", "wait"], "description": "What to do." },
            "after": { "type": "integer", "minimum": 0, "description": "Messages after this one's `seq`." },
            "limit": { "type": "integer", "minimum": 1, "maximum": INBOX_MAX, "description": "read: how many at most." },
            "timeout_secs": { "type": "integer", "minimum": 1, "maximum": super::thread::WAIT_MAX, "description": "wait: the most seconds to wait (300 by default)." }
        },
        "required": ["action"]
    })
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum InboxAction {
    Read {
        #[serde(default)]
        after: Option<i64>,
        #[serde(default)]
        limit: Option<u32>,
    },
    Wait {
        #[serde(default)]
        after: Option<i64>,
        #[serde(default)]
        timeout_secs: Option<u64>,
    },
}

pub const INBOX_USAGE: &str = "Call it with `action` set to `read` or `wait`.";

/// One message in a mailbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mail {
    pub seq: i64,
    /// Who sent it: a thread's id.
    pub from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub text: String,
    pub hop: u32,
    pub at: i64,
}

/// Every tool here, in listing order. `memory`, `inbox` and `artifact` are for outside agents only.
pub fn specs() -> [ToolSpec; 14] {
    [
        AUTOPILOT_SPEC,
        PROJECT_SPEC,
        SWARM_SPEC,
        QUEUE_SPEC,
        AUTOMATION_SPEC,
        GIT_SPEC,
        FILES_SPEC,
        TERMINAL_SPEC,
        SETTINGS_SPEC,
        ACCOUNT_SPEC,
        LOADOUT_SPEC,
        MEMORY_SPEC,
        INBOX_SPEC,
        // Artifacts (H5)
        ARTIFACT_SPEC,
    ]
}
