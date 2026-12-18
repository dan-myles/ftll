//! Tool actions that are one protocol command each: the action's other arguments are the
//! command's own fields, as the app sends them. This table is how "anything the app can do"
//! reaches agents without a handler per command: the commander builds the [`Row::command`] from
//! the agent's arguments, checks it exactly as it checks a client's (the device's scopes, or the
//! calling thread's reach), and routes it as the app's would be.
//!
//! Actions that need more than one command, or read the commander's own state (`thread wait`,
//! `machine status`, `queue list`), are typed in their tool's module instead.
//! [`crate::coverage`] holds both to the full list of commands and app actions.

use serde_json::{Map, Value, json};

/// One action that sends one command.
#[derive(Debug, Clone, Copy)]
pub struct Row {
    pub tool: &'static str,
    pub action: &'static str,
    /// The command's wire name, such as `git.diff`.
    pub command: &'static str,
    /// Fields filled in when the agent leaves them out, as a JSON object (`""` for none).
    pub defaults: &'static str,
    /// An argument the agent gives under another name, because the command's own name for it is
    /// `action`: `(argument, field)`.
    pub rename: Option<(&'static str, &'static str)>,
}

const fn row(tool: &'static str, action: &'static str, command: &'static str) -> Row {
    Row {
        tool,
        action,
        command,
        defaults: "",
        rename: None,
    }
}

const fn with(
    tool: &'static str,
    action: &'static str,
    command: &'static str,
    defaults: &'static str,
) -> Row {
    Row {
        tool,
        action,
        command,
        defaults,
        rename: None,
    }
}

/// A row whose command has its own `action` field, which the agent gives as `argument`.
const fn renamed(
    tool: &'static str,
    action: &'static str,
    command: &'static str,
    argument: &'static str,
) -> Row {
    Row {
        tool,
        action,
        command,
        defaults: "",
        rename: Some((argument, "action")),
    }
}

/// Every action that is one command, by tool.
pub const ROWS: &[Row] = &[
    // thread
    // Thread groups (N1)
    row("thread", "group", "thread.group_set"),
    row("thread", "rename", "thread.rename"),
    row("thread", "retitle", "thread.regenerate_title"),
    // Side chats (N1)
    row("thread", "side_chat", "thread.side_chat"),
    row("thread", "move_project", "thread.move_project"),
    row("thread", "fork", "thread.fork"),
    row("thread", "clear", "thread.clear"),
    row("thread", "compact", "thread.compact"),
    row("thread", "rewind", "thread.rewind"),
    row("thread", "delete", "thread.delete"),
    row("thread", "resume", "thread.resume"),
    // Resume at reset (U6)
    row("thread", "resume_at", "thread.resume_at"),
    row("thread", "logins", "thread.logins"),
    row("thread", "login_set", "thread.login_set"),
    row("thread", "configure", "thread.configure"),
    row("thread", "runtime_mode", "thread.runtime_mode.set"),
    row("thread", "revoke_grant", "thread.grant.revoke"),
    with("thread", "slash", "command.run", r#"{"arguments":""}"#),
    row("thread", "queued_send_now", "queue.send_now"),
    row("thread", "queued_update", "queue.update"),
    row("thread", "queued_remove", "queue.remove"),
    row("thread", "queued_move", "queue.move"),
    row("thread", "retry_delivery", "delivery.retry"),
    row("thread", "discard_delivery", "delivery.discard"),
    // Issues (N3)
    row("thread", "link_issue", "issue.link"),
    // project
    row("project", "list", "project.list"),
    // Repos, not folders (G1): a project is added as a git repository, by its address.
    row("project", "add", "placement.repo_add"),
    row("project", "github_budget", "placement.github_budget"),
    // Autopilot (AP1)
    row("autopilot", "status", "autopilot.status"),
    row("autopilot", "on", "autopilot.on"),
    row("autopilot", "off", "autopilot.off"),
    row("autopilot", "pause", "autopilot.pause"),
    // Session import (N1)
    row("project", "import", "thread.import"),
    // Project identity (N1)
    row("project", "identity", "project.identity"),
    row("project", "pin", "project.pin"),
    row("project", "archive", "project.archive"),
    row("project", "trust", "project.trust.set"),
    row("project", "models", "model.list"),
    row("project", "slash_commands", "command.list"),
    // Usage limits (U6)
    row("project", "usage_limits", "usage.limits"),
    row("project", "worktrees", "git.worktrees"),
    row("project", "resolve_pr", "git.pr_resolve"),
    // Pull requests (N3)
    with(
        "project",
        "prs",
        "pr.list",
        r#"{"filter":"open","query":"","limit":30}"#,
    ),
    row("project", "pr", "pr.view"),
    row("project", "pr_diff", "pr.diff"),
    row("project", "pr_act", "pr.act"),
    row("project", "pr_guide", "pr.guide"),
    // Issues (N3)
    with(
        "project",
        "issues",
        "issue.list",
        r#"{"filter":"open","query":"","limit":30}"#,
    ),
    row("project", "issue", "issue.view"),
    row("project", "issue_act", "issue.act"),
    // Projects and scripts (U5)
    row("project", "clone", "clone.start"),
    row("project", "clones", "clone.list"),
    row("project", "clone_cancel", "clone.cancel"),
    row("project", "repos", "clone.repos"),
    row("project", "init", "git.init"),
    // New and publish (N1)
    row("project", "create", "project.create"),
    row("project", "publish", "git.publish"),
    row("project", "publish_owners", "git.publish_owners"),
    row("project", "scripts", "scripts.list"),
    row("project", "run_script", "scripts.run"),
    row("project", "stop_script", "scripts.stop"),
    // machine
    row("machine", "network", "machine.network"),
    row("machine", "rename", "machine.rename"),
    row("machine", "remirror", "machine.remirror"),
    row("machine", "doctor", "setup.doctor"),
    row("machine", "fix", "setup.fix"),
    // Diagnostics (N3/S5)
    row("machine", "diagnose", "machine.diagnose"),
    // swarm
    // Named swarms (H7): a project's other standing orchestrators, by `captain` id.
    row("swarm", "create_named", "captain.create"),
    row("swarm", "promote", "captain.promote"),
    row("swarm", "configure_named", "captain.configure"),
    row("swarm", "archive", "captain.archive"),
    row("swarm", "restore", "captain.restore"),
    row("swarm", "demote", "captain.demote"),
    row("swarm", "delete", "captain.delete"),
    row("swarm", "add_thread", "captain.crew_add"),
    row("swarm", "release_thread", "captain.crew_release"),
    row("swarm", "wake_named", "captain.wake"),
    row("swarm", "reset_named", "captain.reset"),
    row("swarm", "drive_list", "captain.drive_list"),
    row("swarm", "drive_read", "captain.drive_read"),
    row("swarm", "drive_history", "captain.drive_history"),
    row("swarm", "drive_write", "captain.drive_write"),
    row("swarm", "enable", "hub.enable"),
    row("swarm", "disable", "hub.disable"),
    row("swarm", "configure", "hub.configure"),
    row("swarm", "wake", "hub.wake"),
    row("swarm", "reset", "hub.reset"),
    // queue (the Inbox)
    row("queue", "answer", "queue.answer"),
    row("queue", "pause", "queue.pause"),
    row("queue", "questions", "tool.questions"),
    row("queue", "answer_question", "tool.answer"),
    // automation
    row("automation", "create", "automation.create"),
    row("automation", "update", "automation.update"),
    row("automation", "pause", "automation.pause"),
    row("automation", "resume", "automation.resume"),
    row("automation", "delete", "automation.delete"),
    row("automation", "run", "automation.run"),
    row("automation", "preview", "automation.preview"),
    // git
    row("git", "refresh", "git.refresh"),
    with("git", "refs", "git.refs", r#"{"limit":100}"#),
    row("git", "branch", "git.branch_create"),
    row("git", "switch", "git.switch"),
    with(
        "git",
        "remove_worktree",
        "git.worktree_remove",
        r#"{"force":false}"#,
    ),
    with("git", "diff", "git.diff", r#"{"diff":{"kind":"uncommitted"}}"#),
    with("git", "commits", "git.commits", r#"{"limit":20}"#),
    row("git", "push_preview", "git.push_preview"),
    renamed("git", "draft_message", "git.message", "git_action"),
    renamed("git", "act", "git.action", "git_action"),
    row("git", "forge", "git.forge"),
    row("git", "link_pr", "git.pr_link"),
    row("git", "unlink_pr", "git.pr_unlink"),
    row("git", "watch_pr", "git.pr_watch"),
    row("git", "refresh_pr", "git.pr_refresh"),
    // Projects and scripts (U5)
    row("git", "pull", "git.pull"),
    row("git", "restore_plan", "git.restore_plan"),
    row("git", "restore", "git.restore"),
    row("git", "restore_undo", "git.restore_undo"),
    // files
    with("files", "list", "files.list", r#"{"dir":""}"#),
    row("files", "read", "files.read"),
    row("files", "write", "files.write"),
    with("files", "find", "files.find", r#"{"query":"","limit":50}"#),
    with("files", "search", "file.search", r#"{"limit":50}"#),
    row("files", "editors", "files.editors"),
    row("files", "open", "files.open"),
    // settings
    row("settings", "get", "settings.get"),
    with(
        "settings",
        "slack_list",
        "settings.slack_list",
        r#"{"list":"channels"}"#,
    ),
    with("settings", "usage", "settings.usage", r#"{"days":7}"#),
    with("settings", "set", "settings.set", r#"{"level":{"on":"global"}}"#),
    row("settings", "default_runtime_mode", "runtime_mode.default.set"),
    row("settings", "mcp_assignments", "settings.mcp_assignments"),
    with(
        "settings",
        "mcp_assign",
        "settings.mcp_assign",
        r#"{"level":{"on":"global"}}"#,
    ),
    // Export, import, backup (P3)
    row("settings", "backups", "backup.list"),
    row("settings", "backup_now", "backup.now"),
    // Auto-updates (U7)
    row("settings", "updates", "update.status"),
    row("settings", "update_check", "update.check"),
    // account: names and states only (`list`, typed); the vault's names and states
    row("account", "vault", "account.list"),
    row("account", "local", "account.local"),
    // Portable secrets (K2): the commander's store and its secrets' names and states, never values
    row("account", "secrets", "secret.overview"),
    // loadout: agent setups, the MCP catalog and Executor (changes need `admin`)
    row("loadout", "list", "config.loadout_list"),
    row("loadout", "get", "config.loadout_get"),
    row("loadout", "put", "config.loadout_put"),
    row("loadout", "delete", "config.loadout_delete"),
    row("loadout", "assign", "config.assign"),
    row("loadout", "unassign", "config.unassign"),
    row("loadout", "resolve", "config.resolve"),
    row("loadout", "status", "config.status"),
    row("loadout", "sync", "config.sync"),
    row("loadout", "secret_names", "config.secret_list"),
    row("loadout", "secret_remove", "config.secret_remove"),
    row("loadout", "mcp_list", "config.mcp_list"),
    row("loadout", "mcp_get", "config.mcp_get"),
    row("loadout", "mcp_put", "config.mcp_put"),
    row("loadout", "mcp_delete", "config.mcp_delete"),
    row("loadout", "executor_status", "executor.status"),
    row("loadout", "executor_configure", "executor.configure"),
    row("loadout", "executor_install", "executor.install"),
    row("loadout", "catalog_exposed", "catalog.exposed"),
    row("loadout", "catalog_test", "catalog.test"),
    row("loadout", "catalog_to_executor", "catalog.to_executor"),
    // memory, for outside agents (threads use `project_memory`)
    row("memory", "list", "memory.list"),
    row("memory", "read", "memory.read"),
    row("memory", "history", "memory.history"),
    row("memory", "diff", "memory.diff"),
    row("memory", "write", "memory.write"),
    row("memory", "revert", "memory.revert"),
    renamed("memory", "habit", "memory.habit", "habit_action"),
    row("memory", "request_open", "memory.request_open"),
    row("memory", "request_set", "memory.request_set"),
    // Dreaming (H8)
    row("memory", "dream_list", "dream.list"),
    row("memory", "dream", "dream.start"),
    row("memory", "dream_configure", "dream.configure"),
    row("memory", "dream_revert", "dream.revert"),
    // Artifacts (H5): for outside agents (threads use `project_artifact`)
    row("artifact", "list", "artifact.list"),
    row("artifact", "read", "artifact.read"),
    row("artifact", "history", "artifact.history"),
    row("artifact", "pin", "artifact.pin"),
    row("artifact", "archive", "artifact.archive"),
    row("artifact", "tag", "artifact.tag"),
    row("artifact", "comment", "artifact.comment"),
    row("artifact", "resolve", "artifact.resolve"),
    // H1: the Artifact Studio's store.
    row("artifact", "kv", "artifact.kv"),
];

/// The row for `tool`'s `action`, if it is one command.
pub fn find(tool: &str, action: &str) -> Option<&'static Row> {
    ROWS.iter().find(|row| row.tool == tool && row.action == action)
}

/// `tool`'s one-command actions, in table order.
pub fn actions(tool: &str) -> impl Iterator<Item = &'static str> + use<'_> {
    ROWS.iter()
        .filter(move |row| row.tool == tool)
        .map(|row| row.action)
}

/// The command `row` sends for `arguments`: its defaults, then the agent's arguments (but
/// `action`), under the command's name. Whether it is a valid command is the protocol's to say.
pub fn command_json(row: &Row, arguments: &Value) -> Value {
    let mut fields: Map<String, Value> = match serde_json::from_str(row.defaults) {
        Ok(Value::Object(defaults)) => defaults,
        _ => Map::new(),
    };
    if let Value::Object(arguments) = arguments {
        for (key, value) in arguments {
            if key == "action" || key == "command" || value.is_null() {
                continue;
            }
            let key = match row.rename {
                Some((argument, field)) if argument == key => field.to_owned(),
                _ => key.clone(),
            };
            fields.insert(key, value.clone());
        }
    }
    fields.insert("command".into(), json!(row.command));
    Value::Object(fields)
}

/// What each field means, across the tools that take it.
pub const FIELDS: &[(&str, &str)] = &[
    ("thread", "A thread's id."),
    ("project", "A project's id (see the project tool's `list`)."),
    ("machine", "A machine's id (see the machine tool's `list`)."),
    // Repos, not folders (G1)
    (
        "url",
        "project add: the repository's address, https://host/owner/repo or git@host:owner/repo.",
    ),
    (
        "destination",
        "project add: request a background clone with an object containing an optional parent path and folder name on the selected machine.",
    ),
    ("title", "rename: the new title; launch: the batch's title."),
    (
        "item",
        "fork, rewind, retry_delivery, discard_delivery: a transcript item's id.",
    ),
    (
        "after",
        "resume: how many runs had finished when you saw it stop.",
    ),
    ("model", "`provider/model`."),
    // Batches (H10)
    ("batch", "A batch's id (see `status`)."),
    (
        "brief",
        "launch: what each agent is asked; `{key}` and `{input}` are filled in per item.",
    ),
    (
        "items",
        "launch: the items, as keys or {key, input, brief}; one agent each (per model).",
    ),
    (
        "stages",
        "launch: up to seven later prompts. Each gets the preceding result and its thread ID. Failures stop just that item.",
    ),
    ("models", "launch: run each item once per model here."),
    (
        "max_parallel",
        "launch: at most this many agents at work at once (1 to 32, 4 by default).",
    ),
    (
        "retry",
        "launch: {attempts, failed}: tries per item, and whether a failed turn is tried again.",
    ),
    (
        "collect",
        "launch: `report` (default) gathers final answers. `review` adds one reviewer per result (up to 50 results). `none` skips the report.",
    ),
    (
        "placement",
        "launch: {on: any} or {on: machines, machines: [...]}.",
    ),
    ("worktree", "launch: each agent in a new worktree of its own."),
    ("variant", "configure: the model's variant (reasoning effort)."),
    (
        "mode",
        "runtime_mode, default_runtime_mode: `approval_required`, `auto_accept_edits`, `auto` or \
`full_access`.",
    ),
    ("grant", "revoke_grant: the grant, as the thread lists it."),
    (
        "name",
        "slash: the slash command. rename (machine): the new name. Loadouts and catalog entries: their name. \
branch: the new branch.",
    ),
    ("arguments", "slash: its arguments."),
    (
        "text",
        "queued_update: the new text. files write: the whole new content. memory: the text.",
    ),
    ("to", "queued_move: its new place, from 0."),
    ("path", "files and memory: a path inside the scope or memory."),
    ("pinned", "project pin: true or false."),
    ("archived", "project archive: true or false."),
    ("trust", "project trust: `trusted` or `untrusted`."),
    ("pr", "resolve_pr, link_pr: a pull request's number or URL."),
    ("fix", "machine fix: a fix the doctor offered, as it named it."),
    ("goal", "swarm enable: the swarm's goal."),
    (
        "days",
        "Usage for 1, 7, 30 or 90 calendar days including today in the Construct's time zone.",
    ),
    ("settings", "swarm configure: the settings to change."),
    // Named swarms (H7)
    (
        "captain",
        "swarm (named swarms): its id. create_named: a new id you choose, letters, digits, - and _.",
    ),
    (
        "runs_on",
        "swarm create_named, promote, configure_named: where its threads run, `{\"on\":\"any\"}` or `{\"on\":\"machines\",\"machines\":[\"<machine>\"]}`.",
    ),
    ("entry", "queue answer: the entry's key, from `list`."),
    (
        "answer",
        "queue answer: {\"answer\":\"approval\",\"decision\":\"once\"|\"always\"|\"reject\"}, \
{\"answer\":\"text\",\"text\":…}, {\"answer\":\"answers\",…} or {\"answer\":\"dismiss\"}. answer_question: the words.",
    ),
    (
        "until",
        "queue pause: do not disturb until this time (Unix ms), or null to end it.",
    ),
    ("question", "answer_question: the question's id."),
    ("automation", "An automation's id, from `list`."),
    (
        "draft",
        "automation create, update: {name, trigger, action}, as the Automations screen makes them.",
    ),
    ("schedule", "automation preview: a schedule."),
    ("query", "refs, files find, files search: text to match."),
    ("limit", "How many at most."),
    ("from", "branch: where to branch from (HEAD by default)."),
    // Projects and scripts (U5)
    (
        "url",
        "clone: the repository, as https://, ssh:// or git@host:owner/repo (`repos` lists the Construct's GitHub repositories).",
    ),
    (
        "parent",
        "clone: the folder the clone goes in, on the machine (`~/Developer` when left out).",
    ),
    ("job", "clone_cancel: the clone's id, from `clone` or `clones`."),
    (
        "script",
        "run_script, stop_script: the script's id, from `scripts` (the repository's ftll.json or t3.json).",
    ),
    (
        "run",
        "restore_plan, restore: the turn (run id) whose files go back to how they were before it.",
    ),
    (
        "expect",
        "restore: the plan's `now`, so files that changed since the plan are refused rather than lost.",
    ),
    (
        "kept",
        "restore_undo: the ref a restore saved the files it replaced under, as its notice names it.",
    ),
    ("branch", "switch: the branch to check out."),
    ("force", "remove_worktree: remove it with uncommitted changes."),
    (
        "diff",
        "git diff: {\"kind\":\"uncommitted\"} (default), {\"kind\":\"branch\"}, \
{\"kind\":\"turn\",\"run\":…} or {\"kind\":\"commit\",\"sha\":…}.",
    ),
    ("action", "What to do."),
    ("commit", "git act: {subject, body} for the commit."),
    (
        "git_action",
        "git draft_message, act: `commit`, `push`, `create_pr`, `commit_push` or `commit_push_pr`.",
    ),
    ("habit_action", "memory habit: what to do with the habit."),
    ("watch", "watch_pr: true or false."),
    (
        "scope",
        "files: {\"thread\":<id>} (its checkout) or {\"project\":<id>}.",
    ),
    ("id", "queued_*: the queued message's id."),
    ("dir", "files list: a folder inside the scope, \"\" for its top."),
    (
        "base",
        "files write: the hash `read` gave, so a file changed since is never overwritten.",
    ),
    ("editor", "files open: an editor from `editors`."),
    ("line", "files open: the line to open at."),
    ("key", "settings set: the setting's key."),
    (
        "level",
        "settings set, mcp_assign: {\"on\":\"global\"}, {\"on\":\"machine\",\"machine\":…} or \
{\"on\":\"project\",\"project\":…}.",
    ),
    (
        "value",
        "settings set: the new value, or null to remove it at that level.",
    ),
    (
        "expect",
        "settings set: the values' revision you read. Loadouts: as the protocol has it.",
    ),
    (
        "server",
        "mcp_assign: the MCP server's name. Loadout mcp_put: the server.",
    ),
    ("on", "mcp_assign: true to assign, false to take it away."),
    ("loadout", "loadout put: the loadout."),
    ("assignment", "loadout assign, unassign: the assignment."),
    ("revision", "memory: a revision."),
    (
        "expected_revision",
        "memory write, revert: the revision you read (0 for a new file).",
    ),
    ("habit", "memory habit: the habit's number."),
    ("request", "memory request_set: the request's number."),
    ("open", "memory request_set: true to reopen."),
    // Dreaming (H8)
    ("run", "memory dream_revert: the dream's number, from dream_list."),
    (
        "config",
        "memory dream_configure: the whole config: `idle`, `idle_minutes`, `min_events`, `nightly`, \
`nightly_at` (`HH:MM`), `timezone`, `cap_minutes`, `model`.",
    ),
];

/// The description of `field`, if known.
pub fn field(name: &str) -> Option<&'static str> {
    FIELDS
        .iter()
        .find(|(field, _)| *field == name)
        .map(|(_, doc)| *doc)
}

/// The arguments schema of `tool`: `action` (its typed actions, then its one-command ones), the
/// typed actions' own `properties`, and every field its one-command actions may take.
pub fn schema(tool: &str, typed: &[&str], properties: Value, fields: &[&str]) -> Value {
    let mut all: Vec<&str> = typed.to_vec();
    all.extend(ROWS.iter().filter(|row| row.tool == tool).map(|row| row.action));
    let mut props = match properties {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    props.insert(
        "action".into(),
        json!({ "type": "string", "enum": all, "description": "What to do." }),
    );
    props.insert("decision_card".into(), json!({
        "type":"object", "description":"Construct only. For actions needing approval, use the decision_card schema of ftll_ask_user with question and options labelled Approve and Decline."
    }));
    for name in fields {
        if !props.contains_key(*name) {
            let doc = field(name).unwrap_or("As the app sends it.");
            props.insert((*name).into(), json!({ "description": doc }));
        }
    }
    json!({ "type": "object", "properties": props, "required": ["action"] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rows_arguments_become_its_command() {
        let row = find("git", "diff").unwrap();
        assert_eq!(
            command_json(row, &json!({ "action": "diff", "thread": "t1" })),
            json!({ "command": "git.diff", "thread": "t1", "diff": { "kind": "uncommitted" } })
        );
        // The agent's own value wins over a default, and can't rename the command.
        assert_eq!(
            command_json(
                row,
                &json!({ "action": "diff", "thread": "t1", "diff": { "kind": "branch" }, "command": "thread.delete" })
            ),
            json!({ "command": "git.diff", "thread": "t1", "diff": { "kind": "branch" } })
        );
        let parsed: ftll_protocol::Command =
            serde_json::from_value(command_json(row, &json!({ "thread": "t1" }))).unwrap();
        assert!(matches!(parsed, ftll_protocol::Command::GitDiff { .. }));
        // A command whose own field is called `action` takes it under another name.
        let act = find("git", "act").unwrap();
        let parsed: ftll_protocol::Command = serde_json::from_value(command_json(
            act,
            &json!({ "action": "act", "thread": "t1", "git_action": "commit" }),
        ))
        .unwrap();
        assert!(matches!(
            parsed,
            ftll_protocol::Command::GitAction {
                action: ftll_protocol::git::GitAction::Commit,
                ..
            }
        ));
    }

    #[test]
    fn every_row_is_one_action_and_its_defaults_are_an_object() {
        for (i, row) in ROWS.iter().enumerate() {
            assert!(
                !ROWS[..i]
                    .iter()
                    .any(|other| other.tool == row.tool && other.action == row.action),
                "{} {} twice",
                row.tool,
                row.action
            );
            if !row.defaults.is_empty() {
                assert!(
                    serde_json::from_str::<Value>(row.defaults).is_ok_and(|v| v.is_object()),
                    "{} {}",
                    row.tool,
                    row.action
                );
            }
        }
    }
}
