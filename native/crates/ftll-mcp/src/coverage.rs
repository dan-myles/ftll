//! "Agents can do anything the user can do in FTLL", kept true: every command a client may send,
//! every request kind, and every action in the app's registry (`ftll_ui::keys::registry`) is
//! either reached by a tool's action or named here as left out, with the reason.
//!
//! Commands that are one action each are in [`crate::tools::commands::ROWS`] already; the rest are
//! here. The tests read `ftll-protocol`'s source for every command name, so a unit that adds a
//! command and neither a tool action nor a line here fails the build's tests. The app's actions are
//! checked by a test in `ftll-ui` against [`APP_ACTIONS`].

/// How one command, request or app action is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cover {
    /// By this tool's action.
    Action(&'static str, &'static str),
    /// Not through tools, for this reason.
    Excluded(&'static str),
}

use Cover::{Action, Excluded};

const TRUST: Cover = Excluded(
    "pairing and trust stay with a person at the construct (`ftll pair`, `ftll devices`): an agent never \
mints, approves or revokes a device",
);
const SIGN_IN: Cover = Excluded(
    "signing in happens with the person, in a browser or the app; codes and keys never travel through agent \
tool calls",
);
const ONBOARDING: Cover = Excluded("onboarding, done once by the person in the app");
const SECRET: Cover = Excluded("carries a secret's value, and values never travel through agent tool calls");
const ACCOUNTS: Cover = Excluded(
    "changes the accounts agents run on; agents see accounts by name and state only, and the person manages \
them in the app",
);
// Boat machines (V1)
const RENT: Cover = Excluded(
    "rents, stops or deletes machines that cost the person money at Boat; the person decides that at the \
construct (`ftll machines boat`, the Machines screen). Agents see a rented machine once it joins, in `machine list`",
);
// Portable secrets (K2)
const VAULT: Cover = Excluded(
    "changes where the construct keeps its own secrets, or forgets one; the person does that in the app",
);
const PRESENCE: Cover = Excluded("the person's own presence at the app, which an agent can't stand in for");
// Builds (F2)
const REPOS_STEP: Cover = Excluded(
    "the construct's own step to carry a repository to or from one of its machines, never a client's",
);
const BUILD_STEP: Cover = Excluded(
    "a step of a build, which only the construct sends the machines involved; agents build with the build tool",
);
// Thread transfer (H9)
const TRANSFER_STEP: Cover = Excluded(
    "a step of a move, which only the construct sends its satellites; agents move a thread with `thread move`",
);

/// Commands that are not one action each ([`crate::tools::commands::ROWS`] holds those).
pub const COMMANDS: &[(&str, Cover)] = &[
    ("project.add", Action("project", "add")),
    (
        "memory.habit_add",
        Excluded("an agent proposes its own habits through project_memory"),
    ),
    (
        "memory.habit_edit",
        Excluded("only a person can rewrite a kept habit"),
    ),
    (
        "dream.stop",
        Excluded("a person ends a specific dream from its live progress view"),
    ),
    // Batches (H10): typed, so a thread's batch belongs to its own swarm.
    (
        "captain.repositories",
        Excluded("only a person may extend the set of repositories a swarm can use"),
    ),
    ("swarm.launch", Action("swarm", "launch")),
    ("swarm.cancel", Action("swarm", "cancel")),
    ("swarm.report", Action("swarm", "report")),
    ("project.attach", Action("project", "add")),
    ("thread.create", Action("thread", "launch")),
    ("placement.thread_create", Action("thread", "launch")),
    (
        "thread.suggest",
        Excluded("predicts the person's next message for their private draft and uses model quota"),
    ),
    ("message.send", Action("thread", "send")),
    ("run.interrupt", Action("thread", "interrupt")),
    ("thread.shelve", Action("thread", "organize")),
    ("thread.search", Action("thread", "search")),
    ("approval.respond", Action("queue", "answer")),
    ("question.respond", Action("queue", "answer")),
    ("machine.list", Action("machine", "list")),
    ("provider.list", Action("account", "list")),
    ("provider.account", ACCOUNTS),
    (
        "account.usage",
        Excluded("per-login spending and rate limits are for the person managing their accounts"),
    ),
    ("account.activate", ACCOUNTS),
    ("account.rename", ACCOUNTS),
    ("account.set_machines", ACCOUNTS),
    ("account.remove", ACCOUNTS),
    ("account.import", ACCOUNTS),
    ("account.add_key", SECRET),
    ("tool.secret_answer", SECRET),
    ("account.add_endpoint", SECRET),
    // Portable secrets (K2)
    ("secret.create", SECRET),
    ("secret.set", SECRET),
    ("secret.use_store", VAULT),
    ("secret.remove", VAULT),
    ("secret.policy", VAULT),
    ("secret.set_scope", VAULT),
    ("build.secret_run", BUILD_STEP),
    ("account.sign_in", SIGN_IN),
    (
        "thread.restore",
        Excluded("the app's undo of a shelf change; `thread organize` puts a thread anywhere directly"),
    ),
    (
        "thread.reorder",
        Excluded("the sidebar's drag order, the person's own arrangement"),
    ),
    // Hub finish (H11)
    (
        "hub.pause",
        Excluded("only a person may resume a project swarm they paused"),
    ),
    (
        "hub.reorder",
        Excluded("the sidebar's drag order of swarms, the person's own arrangement"),
    ),
    ("thread.mark_read", Excluded("the person's own unread marks")),
    ("thread.mark_unread", Excluded("the person's own unread marks")),
    // Dreaming: code drift (N3/S5)
    (
        "files.exist",
        Excluded(
            "the construct's check of the paths and identifiers memory cites, which a dream gets as `drift`; agents read files with `files`",
        ),
    ),
    (
        "attachment.read",
        Excluded("an attachment's bytes for the app's preview; `thread read` names attachments"),
    ),
    (
        "backup.export",
        Excluded("only an admin client may export a saved backup"),
    ),
    ("device.list", TRUST),
    ("device.pair", TRUST),
    ("device.approve", TRUST),
    ("device.revoke", TRUST),
    // Dogfood follow-ups (F3)
    (
        "machine.reach",
        Excluded(
            "opening the construct to other machines is a person's decision about their network, as \
pairing is; agents read it with `machine network`",
        ),
    ),
    // SSH bootstrap (P2)
    (
        "machine.ssh_add",
        Excluded(
            "adding a machine signs in to it with the person's own SSH keys and runs FTLL there: a trust decision \
about their machines, as pairing is; agents see the machines with `machine list`",
        ),
    ),
    (
        "machine.ssh_remove",
        Excluded("unlinking a machine the person added over SSH is theirs to do, as revoking a device is"),
    ),
    ("config.secret_set", SECRET),
    (
        "git.hook_preview",
        Excluded("a private preview for the person deciding whether to run code"),
    ),
    (
        "config.apply",
        Excluded("the construct's own command to a satellite"),
    ),
    ("automation.rotate_secret", SECRET),
    ("provider.sign_in", SIGN_IN),
    ("provider.sign_in_wait", SIGN_IN),
    ("provider.sign_in_code", SIGN_IN),
    ("provider.sign_in_cancel", SIGN_IN),
    ("setup.state", ONBOARDING),
    ("setup.save", ONBOARDING),
    ("setup.import_scan", ONBOARDING),
    ("setup.import_apply", ONBOARDING),
    ("queue.seen", PRESENCE),
    ("queue.brief_dismiss", PRESENCE),
    ("tool.call", Excluded("the tool call itself")),
    // Thread transfer (H9): the client's move, and the commander's own steps of it.
    ("thread.move", Action("thread", "move")),
    // Build hosts and device mirrors (F1)
    ("fleet.release", Action("device", "release")),
    (
        "fleet.setup",
        Excluded("installs software on a machine, which the person confirms in the app"),
    ),
    ("transfer.freeze", TRANSFER_STEP),
    ("transfer.export", TRANSFER_STEP),
    ("transfer.import", TRANSFER_STEP),
    ("transfer.release", TRANSFER_STEP),
    ("transfer.thaw", TRANSFER_STEP),
    // Self-update (U6)
    (
        "update.machine",
        Excluded(
            "replaces a machine's FTLL binary and restarts it under every thread running there; the person \
decides when, in the app's Machines screen",
        ),
    ),
    (
        "update.apply",
        Excluded("the construct's own step to its satellites, never a client's"),
    ),
    (
        "update.app",
        Excluded("the app's own bundle, which only the app takes, for itself"),
    ),
    (
        "update.opencode",
        Excluded(
            "reinstalls a machine's agent harness and restarts it under every thread running there; the \
person decides when, in the app's Machines screen",
        ),
    ),
    // Auto-updates (U7)
    (
        "update.now",
        Excluded(
            "restarts the construct and then every machine on a new release; the person decides when, in \
Settings › Updates",
        ),
    ),
    (
        "update.fleet",
        Excluded("only a person starts a fleet restart in Settings"),
    ),
    (
        "update.retry",
        Excluded("only a person retries a failed machine restart"),
    ),
    (
        "update.logs",
        Excluded("the administrator's update history can include local paths and host details"),
    ),
    (
        "update.release",
        Excluded("the construct's own step to its satellites, never a client's"),
    ),
    ("transfer.abandon", TRANSFER_STEP),
    // Builds (F2): the app's cancel and log reads, and the commander's own steps.
    ("build.cancel", Action("build", "cancel")),
    ("build.logs", Action("build", "logs")),
    ("build.snapshot", BUILD_STEP),
    ("build.bundle", BUILD_STEP),
    ("build.place", BUILD_STEP),
    ("build.have", BUILD_STEP),
    ("build.start", BUILD_STEP),
    ("build.watch", BUILD_STEP),
    ("build.status", BUILD_STEP),
    ("build.stop", BUILD_STEP),
    // Repos, not folders (G1): projects are added as repositories (`project add`); a folder is
    // the commander's own copy of one. Scratch projects are the Commander's alone.
    (
        "placement.project_add",
        Excluded("adds a folder; projects are added as git repositories with `project add`"),
    ),
    (
        "placement.github_repos",
        Excluded("the Add a repo picker's list; an agent adds a repository by address with `project add`"),
    ),
    (
        "scratch.create",
        Excluded("only the Construct makes scratch projects"),
    ),
    (
        "project.promote",
        Excluded("only the Construct makes scratch projects"),
    ),
    // Repos, not folders (G1): the commander's own steps to its machines.
    ("repos.prepare_clone", REPOS_STEP),
    ("repos.finish_clone", REPOS_STEP),
    ("repos.heads", REPOS_STEP),
    ("repos.receive", REPOS_STEP),
    ("repos.autopilot", REPOS_STEP),
    ("repos.send", REPOS_STEP),
    // Board: a thread's own `project_board`, the caller from its link.
    // Autopilot (AP1)
    (
        "autopilot.candidate",
        Excluded("only a person can review an unpublished diff for a one-time approval"),
    ),
    (
        "autopilot.configure",
        Excluded("only a person can authorize spending and merging"),
    ),
    (
        "autopilot.pause_all",
        Excluded("only a person can pause or resume all Autopilot jobs"),
    ),
    // The Chief of Staff (C1)
    ("chief.snapshot", Action("chief", "today")),
    ("chief.activity", Action("chief", "activity")),
    (
        "chief.review",
        Excluded("only a person may accept a dream's proposal into Construct’s profile or standing orders"),
    ),
    (
        "chief.undo_idea",
        Excluded("only a person can withdraw an idea from a swarm"),
    ),
    ("chief.errand", Action("chief", "errand")),
    (
        "chief.open",
        Excluded("turning Construct on is the person's, the first time they open it in the app"),
    ),
    (
        "chief.pause",
        Excluded("pausing Construct is the person's control over it; an agent never pauses or resumes it"),
    ),
    (
        "chief.pause_until",
        Excluded("only a person may choose when Construct resumes"),
    ),
    (
        "chief.resume",
        Excluded("pausing Construct is the person's control over it; an agent never pauses or resumes it"),
    ),
    // Issues agents file (I1): agents search and comment through `ftll_issue`; triage is a person's.
    (
        "feedback.cleanup",
        Excluded("only a person may enable automatic work and spending in a repository"),
    ),
    ("feedback.list", Action("issue", "search")),
    ("feedback.get", Action("issue", "search")),
    ("feedback.comment", Action("issue", "comment")),
    ("feedback.triage", Action("issue", "triage")),
    ("feedback.merge", Action("issue", "merge")),
    (
        "feedback.task",
        Excluded(
            "a person turns an issue into a Board task from the Issues screen; agents make tasks with project_board",
        ),
    ),
    ("board.task_create", Action("project_board", "create_task")),
    ("board.task_set_status", Action("project_board", "update_task")),
    ("board.post", Action("project_board", "post")),
    (
        "board.review_changes",
        Excluded("a person's response to a review, including work waiting for a grant"),
    ),
    (
        "board.review_grant",
        Excluded(
            "a review round past its cap is a person's grant, never an agent's; agents ask, and the person \
answers in the Inbox",
        ),
    ),
    // Agents' visuals (V1): agents post visuals with `visual`; these show one to the person.
    (
        "visual.render",
        Excluded("the app drawing a visual an agent already posted with `visual`"),
    ),
    (
        "visual.open",
        Excluded("opening a visual in the person's own browser"),
    ),
    (
        "artifact.share",
        Excluded("only an admin client can grant or revoke a bearer link to the local network"),
    ),
    // Artifacts (H5): agents read an HTML artifact's source with `read`; these show it to the person.
    (
        "artifact.preview",
        Excluded("the app drawing an HTML artifact's preview; agents read its source with `read`"),
    ),
    (
        "artifact.open",
        Excluded("opening an HTML artifact in the person's own browser"),
    ),
    // Boat machines (V1)
    ("provision.connect", SECRET),
    ("provision.status", RENT),
    ("provision.disconnect", RENT),
    ("provision.guard", RENT),
    ("provision.add", RENT),
    ("provision.cancel", RENT),
    ("provision.stop", RENT),
    ("provision.resume", RENT),
    ("provision.drain", RENT),
    ("provision.delete", RENT),
    ("provision.retry", RENT),
];

/// Request kinds other than `command`.
pub const REQUESTS: &[(&str, Cover)] = &[
    ("command", Excluded("its commands are covered one by one")),
    ("subscribe_shell", Action("thread", "list")),
    ("subscribe_thread", Action("thread", "read")),
    ("subscribe_live", Action("git", "status")),
    ("subscribe_fleet", Action("machine", "status")),
    // The fleet map (V2)
    (
        "subscribe_flows",
        Excluded("live samples drive the visible map. A single tool read has no interval to measure a rate"),
    ),
    ("subscribe_hub", Action("swarm", "list")),
    ("subscribe_grep", Action("files", "grep")),
    ("subscribe_automations", Action("automation", "list")),
    ("subscribe_queue", Action("queue", "list")),
    // Board
    ("subscribe_board", Action("project_board", "list_tasks")),
    ("terminal_attach", Action("terminal", "open")),
    // Build hosts and device mirrors (F1)
    (
        "device_watch",
        Excluded("a live picture for a person's eyes; agents read the device with `device run`"),
    ),
    // Baku (B1)
    (
        "scene_watch",
        Excluded("a live picture for a person's eyes; agents render and read the scene with `3d render`"),
    ),
    ("terminal_list", Action("terminal", "list")),
    ("terminal_close", Action("terminal", "close")),
    (
        "terminal_resize",
        Excluded("a terminal's size is the app window's; agents read output, not a screen"),
    ),
    (
        "unsubscribe",
        Excluded("tools read a stream once; there is nothing to unsubscribe"),
    ),
    ("backup_get", Excluded("private backup bytes for an admin client")),
    (
        "blob_get",
        Excluded("bulk bytes on lanes; tools carry text and JSON"),
    ),
    (
        "blob_put",
        Excluded("bulk bytes on lanes; tools carry text and JSON"),
    ),
    (
        "subscribe_log",
        Excluded("a satellite's log, for its construct only"),
    ),
];

const VIEW: Cover = Excluded("the app's own view: what the window shows, not something FTLL does");
const LOOK: Cover = Excluded("the app's look, the person's choice for their window");
const KEYS: Cover = Excluded("the app's own keys and windows");

/// Every action in the app's registry, by its id.
pub const APP_ACTIONS: &[(&str, Cover)] = &[
    ("palette.toggle", KEYS),
    ("settings.open", KEYS),
    ("keybindings.open", KEYS),
    ("app.quit", KEYS),
    // Self-update (U6)
    (
        "app.update",
        Excluded("restarts the person's own app on a new build; an agent never restarts it"),
    ),
    ("thread.new", Action("thread", "launch")),
    ("project.add", Action("project", "add")),
    // Projects and scripts (U5)
    ("scripts.show", Action("project", "scripts")),
    ("git.pull", Action("git", "pull")),
    ("git.init", Action("project", "init")),
    // New and publish (N1)
    ("project.new", Action("project", "create")),
    ("project.publish", Action("project", "publish")),
    ("git.restore", Action("git", "restore")),
    ("git.restore_undo", Action("git", "restore_undo")),
    ("thread.rename", Action("thread", "rename")),
    ("thread.pin", Action("thread", "organize")),
    ("thread.settle", Action("thread", "settle")),
    ("thread.markUnread", Excluded("the person's own unread marks")),
    ("thread.stop", Action("thread", "interrupt")),
    ("thread.find", Action("thread", "search")),
    ("thread.copyId", Action("thread", "list")),
    // Organize (N1): the link and branch are in what `thread get` returns; a snooze until a time
    // is `thread organize` with `until`.
    ("thread.copyLink", Action("thread", "list")),
    ("thread.copyBranch", Action("git", "status")),
    ("thread.snoozeUntil", Action("thread", "organize")),
    (
        "cli.install",
        Excluded(
            "puts a command on the person's own device for their terminal; agents already have the tools",
        ),
    ),
    ("thread.close", VIEW),
    ("thread.archive", Action("thread", "organize")),
    ("thread.undo", Action("thread", "organize")),
    // N2: keyboard focus inside the person's window.
    ("focus.nextRegion", VIEW),
    ("focus.previousRegion", VIEW),
    ("thread.next", VIEW),
    ("thread.previous", VIEW),
    ("thread.jump.1", VIEW),
    ("thread.jump.2", VIEW),
    ("thread.jump.3", VIEW),
    ("thread.jump.4", VIEW),
    ("thread.jump.5", VIEW),
    ("thread.jump.6", VIEW),
    ("thread.jump.7", VIEW),
    ("thread.jump.8", VIEW),
    ("thread.jump.9", VIEW),
    ("chief.open", VIEW),
    ("chief.pause", Excluded("only a person may pause Construct")),
    ("navigation.back", VIEW),
    ("navigation.forward", VIEW),
    ("view.inbox", Action("queue", "list")),
    ("view.threads", Action("thread", "list")),
    ("view.search", Action("thread", "search")),
    ("sidebar.toggle", VIEW),
    ("terminal.toggle", Action("terminal", "open")),
    ("diff.toggle", Action("git", "diff")),
    ("view.groupByProject", VIEW),
    ("view.groupByTime", VIEW),
    ("theme.system", LOOK),
    ("theme.dark", LOOK),
    ("theme.light", LOOK),
    ("texture.full", LOOK),
    ("texture.quiet", LOOK),
    ("texture.off", LOOK),
    ("settings.general", Action("settings", "get")),
    ("settings.chat", Action("settings", "get")),
    ("settings.threads", Action("settings", "get")),
    ("settings.providers", Action("account", "list")),
    ("settings.accounts", Action("account", "vault")),
    ("settings.tools", Action("loadout", "list")),
    ("settings.source_control", Action("settings", "get")),
    ("settings.diffs", Action("settings", "get")),
    ("settings.worktrees", Action("settings", "get")),
    // Export, import, backup (P3)
    ("settings.backups", Action("settings", "backups")),
    // Diagnostics (N3/S5)
    ("settings.diagnostics", Action("machine", "diagnose")),
    ("settings.usage", Action("settings", "usage")),
    ("settings.appearance", LOOK),
    ("machines.show", Action("machine", "list")),
    // Pull requests (N3)
    ("pulls.show", Action("project", "prs")),
    // Issues (N3)
    ("issues.show", Action("project", "issues")),
    ("machines.pair", TRUST),
    // SSH bootstrap (P2): the sheet that sends `machine.ssh_add`, excluded above.
    (
        "machines.add_ssh",
        Excluded("opens the sheet for `machine.ssh_add`, a person's trust decision about their machines"),
    ),
    ("machines.connect", TRUST),
    ("setup.again", ONBOARDING),
    ("swarm.start", Action("swarm", "enable")),
    ("swarm.open", Action("swarm", "list")),
    ("swarm.board", Action("project_board", "list_tasks")),
    ("swarm.wake", Action("swarm", "wake")),
    ("swarm.resume", Action("swarm", "reset")),
    ("swarm.stop", Action("swarm", "disable")),
    // Dreaming (H8)
    ("swarm.dream", Action("memory", "dream")),
    // Batches (H10)
    ("swarm.batch", Action("swarm", "launch")),
    ("automations.show", Action("automation", "list")),
    ("automations.new", Action("automation", "create")),
    ("composer.pickModel", Action("thread", "configure")),
    ("composer.pickEffort", Action("thread", "configure")),
    ("composer.sendBackground", Action("thread", "send")),
    ("composer.sendAndNextThread", Action("thread", "send")),
    ("composer.compareModels", Action("swarm", "launch")),
    ("composer.queue", Action("thread", "send")),
    (
        "composer.toggleSuggestions",
        Excluded("a device preference that opts the person into model usage"),
    ),
    ("composer.steer", Action("thread", "steer")),
    // N2: an agent starts a thread with `thread launch` and its prompt, not through a link.
    (
        "composer.copyPromptLink",
        Excluded("a link to the person's own unsent draft, put on their clipboard"),
    ),
    ("filePicker.toggle", Action("files", "find")),
    ("projectSearch.toggle", Action("files", "grep")),
    ("files.toggle", Action("files", "list")),
    ("rightPanel.toggle", VIEW),
    // Thread extras (U4): Details is the app's panel; a fresh session is the thread tool's clear.
    ("thread.details", VIEW),
    ("thread.newSession", Action("thread", "clear")),
    // Thread transfer (H9)
    ("thread.move", Action("thread", "move")),
    ("rightPanel.nextTab", VIEW),
    ("rightPanel.previousTab", VIEW),
    ("editor.openFavorite", Action("files", "open")),
];

/// How `command` (a wire name) is covered, if at all.
pub fn command(name: &str) -> Option<Cover> {
    if let Some(row) = crate::tools::commands::ROWS
        .iter()
        .find(|row| row.command == name)
    {
        return Some(Action(row.tool, row.action));
    }
    COMMANDS
        .iter()
        .find(|(command, _)| *command == name)
        .map(|(_, cover)| *cover)
}

/// How the app's action `id` is covered, if at all.
pub fn app_action(id: &str) -> Option<Cover> {
    APP_ACTIONS
        .iter()
        .find(|(action, _)| *action == id)
        .map(|(_, cover)| *cover)
}

/// Whether some tool, for threads or for outside agents, lists `action` in its schema.
pub fn offered(tool: &str, action: &str) -> bool {
    crate::tools::defaults()
        .into_iter()
        .chain(crate::tools::outside())
        .filter(|spec| spec.name == tool)
        .any(|spec| {
            (spec.schema)()["properties"]["action"]["enum"]
                .as_array()
                .is_some_and(|actions| actions.iter().any(|a| a == action))
        })
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    /// The body of each `pub enum <name> {` in `text`, to its closing brace.
    fn enums<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
        let opening = format!("pub enum {name} {{");
        let mut found = Vec::new();
        let mut rest = text;
        while let Some(at) = rest.find(&opening) {
            let body = &rest[at + opening.len()..];
            let mut depth = 1usize;
            let mut end = body.len();
            for (i, c) in body.char_indices() {
                match c {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = i;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            found.push(&body[..end]);
            rest = &body[end..];
        }
        found
    }

    /// Every command name `ftll-protocol` defines: the `rename`s in every `Command` enum.
    fn protocol_commands() -> Vec<String> {
        let mut files = Vec::new();
        sources(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../ftll-protocol/src"),
            &mut files,
        );
        let mut names = Vec::new();
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            for body in enums(&text, "Command") {
                for line in body.lines() {
                    // A variant's rename names a command; a field's (deeper in) only renames the field.
                    let variant = line.starts_with("    #") && !line.starts_with("     ");
                    if let Some(rest) = line.trim().strip_prefix("#[serde(rename = \"")
                        && variant
                    {
                        names.push(rest.split('"').next().unwrap().to_owned());
                    }
                }
            }
        }
        names
    }

    /// Every request kind: `Request`'s variants, in snake case.
    fn protocol_requests() -> Vec<String> {
        let text = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../ftll-protocol/src/rpc.rs"),
        )
        .unwrap();
        let body = enums(&text, "Request").remove(0);
        body.lines()
            .filter(|line| line.starts_with("    ") && !line.starts_with("     "))
            .filter_map(|line| {
                let name: String = line
                    .trim()
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric())
                    .collect();
                name.starts_with(|c: char| c.is_ascii_uppercase()).then_some(name)
            })
            .map(|name| {
                let mut snake = String::new();
                for (i, c) in name.chars().enumerate() {
                    if c.is_ascii_uppercase() && i > 0 {
                        snake.push('_');
                    }
                    snake.push(c.to_ascii_lowercase());
                }
                snake
            })
            .collect()
    }

    fn check(what: &str, cover: Cover) -> Option<String> {
        match cover {
            Action(tool, action) if !offered(tool, action) => Some(format!(
                "{what} is covered by {tool} {action}, which no tool offers"
            )),
            Excluded(reason) if reason.trim().is_empty() => {
                Some(format!("{what} is left out with no reason"))
            }
            _ => None,
        }
    }

    #[test]
    fn every_command_has_a_tool_action_or_a_reason() {
        let names = protocol_commands();
        assert!(
            names.len() > 120 && names.iter().any(|n| n == "message.send"),
            "the scan found too few commands: {names:?}"
        );
        let mut problems = Vec::new();
        for name in &names {
            match command(name) {
                None => problems.push(format!(
                    "{name}: add a tool action for it (crate::tools::commands::ROWS or a typed action), or a \
                     line in coverage::COMMANDS saying why agents don't get it"
                )),
                Some(cover) => problems.extend(check(name, cover)),
            }
        }
        // And nothing listed that the protocol no longer has.
        for (name, _) in COMMANDS {
            if !names.iter().any(|n| n == name) {
                problems.push(format!(
                    "coverage::COMMANDS lists {name}, which the protocol doesn't have"
                ));
            }
        }
        for row in crate::tools::commands::ROWS {
            if !names.iter().any(|n| n == row.command) {
                problems.push(format!(
                    "{} {} sends {}, which the protocol doesn't have",
                    row.tool, row.action, row.command
                ));
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn every_request_kind_has_a_tool_action_or_a_reason() {
        let kinds = protocol_requests();
        assert!(kinds.iter().any(|k| k == "subscribe_thread"), "{kinds:?}");
        let mut problems = Vec::new();
        for kind in &kinds {
            match REQUESTS.iter().find(|(name, _)| name == kind) {
                None => problems.push(format!(
                    "request {kind}: add a tool action or a line in coverage::REQUESTS"
                )),
                Some((_, cover)) => problems.extend(check(kind, *cover)),
            }
        }
        for (kind, _) in REQUESTS {
            if !kinds.iter().any(|k| k == kind) {
                problems.push(format!(
                    "coverage::REQUESTS lists {kind}, which the protocol doesn't have"
                ));
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn every_app_action_listed_is_offered() {
        let problems: Vec<_> = APP_ACTIONS
            .iter()
            .filter_map(|(id, cover)| check(id, *cover))
            .collect();
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }
}
