//! The contract between FTLL clients (desktop, web, mobile) and the machines they drive.
//!
//! Messages are JSON payloads in the frames of a link ([`link`]): in memory, over TCP, or over an
//! SSH session's stdio. Nothing here may assume the client and the machine share a filesystem.
//!
//! - [`composer`]: attachments, delivery while running, queued messages, models, slash commands,
//!   workspace files and context usage.
//! - [`link`]: the link framing, its handshake and roles.
//! - [`lane`]: bulk byte streams beside a link's control traffic, and blob ids.
//! - [`rpc`]: what a client asks for and what comes back: requests, errors, stream items.
//! - [`model`]: what the daemon owns: projects, threads, runs and turn items.
//! - [`command`]: what a client asks the daemon to do, and the replies.
//! - [`event`]: what happened, as appended to the daemon's event log.
//! - [`shell`]: the sidebar stream: every project and thread, as a snapshot then events.
//! - [`thread`]: one thread's stream: its runs and turn items, as a snapshot then events.
//! - [`sidebar`]: where threads and projects sit in the sidebar, and thread search.
//! - [`git`]: where a thread works, its git status, branches, worktrees and diffs.
//! - [`terminal`]: integrated terminals: their ids, sizes and the frames on their lanes.
//! - [`files`]: a workspace's files: the tree, reading and saving, file and content search, and
//!   opening one in an editor on its machine.
//! - The commander's subjects, one module each: [`machine`] (the registry and the satellite
//!   uplink), [`placement`], [`config`] (loadouts), [`executor`], [`catalog`] (MCP servers into Executor), [`hub`],
//!   [`automation`], [`captain`], [`settings`] (the schema and the commander's values),
//!   [`provider`] (providers and accounts on one machine), [`credential`] (accounts the commander
//!   keeps for every machine). Each has its own
//!   `Command` and `Event`, wrapped by [`Command`] and [`Event`].
//! - [`repo`]: a repository's own config and scripts, cloning, pulling and starting a repository,
//!   and restoring a thread's files to before a turn.
//! - [`setup`]: onboarding: its progress, the agent check, and importing agent setups.
//! - [`tool`]: FTLL's agent tools: a call on its way from a satellite to the commander, and the
//!   questions agents ask the user.
//! - [`transfer`]: moving a thread to another machine.
//! - [`visual`]: agents' visuals: what `ftll_visual` posts, and rendering it on the commander.
//! - [`pulls`]: reviewing a project's pull requests through the user's `gh` on its machine.
//! - [`issues`]: a project's issues, and the issue a thread works on.
//! - [`canvas`]: the generative canvas the Construct's conversation draws, and its patches.
//!
//! Events carry a [`Seq`] from the daemon's log, so a client that reconnects asks for everything
//! after the last one it saw instead of starting over.

pub mod automation;
// Export, import, backup (P3)
pub mod backup;
// Builds (F2)
pub mod build;
pub mod captain;
// The generative canvas (G1)
pub mod canvas;
pub mod catalog;
pub mod command;
pub mod composer;
pub mod config;
// BYOK (K1)
pub mod credential;
// Autopilot (AP1)
pub mod autopilot;
// The Chief of Staff (C1)
pub mod chief;
// Portable secrets (K2)
pub mod event;
pub mod executor;
pub mod secret;
// Files panel
pub mod files;
// Build hosts and device mirrors (F1)
pub mod fleet;
// The fleet map (V2)
pub mod flows;
pub mod git;
pub mod hub;
pub mod ids;
pub mod lane;
pub mod link;
pub mod machine;
pub mod model;
pub mod placement;
// Settings and providers
pub mod provider;
// Boat machines (V1)
pub mod provision;
// Pull requests (N3)
pub mod pulls;
// Issues (N3)
pub mod issues;
// Issues agents file (I1)
pub mod feedback;
// Outbox and the decision queue
pub mod queue;
// Projects and scripts
pub mod repo;
pub mod rpc;
// Baku (B1): a thread's 3D scene on a stage lane.
pub mod scene;
pub mod settings;
pub mod setup;
pub mod shell;
pub mod sidebar;
// Session import (N1)
pub mod transcript;
// Batches (H10)
pub mod swarm;
pub mod terminal;
pub mod thread;
pub mod tool;
pub mod usage;
// Thread transfer (H9)
pub mod transfer;
// Self-update (U6)
pub mod update;
// Agents' visuals (V1)
pub mod visual;
// Repos, not folders (G1)
pub mod repos;

pub use command::{Command, Reply};
pub use composer::{
    Attachment, AttachmentBytes, AttachmentKind, AttachmentMeta, ComposerState, DeliveryState, FileMatch,
    ModelInfo, QueuedMessage, SlashCommand, Undelivered, Usage,
};
pub use event::{Event, EventRecord};
pub use git::{Diff, DiffFile, DiffKind, GitStatus, ThreadPr, Workspace, WorkspaceChoice};
pub use ids::{
    ApprovalId, LogId, MachineId, ProjectId, QueuedId, RequestId, RunId, Seq, ThreadId, TurnItemId,
};
pub use model::{
    Answers, ApprovalDecision, ApprovalKind, FilePatch, ImagePart, ItemStatus, PermissionGrant, Project,
    ProjectTrust, Question, QuestionOption, Run, RunOutcome, RunStatus, RuntimeMode, Thread, ThreadStatus,
    Todo, TodoStatus, TokenUsage, TurnItem, TurnItemBody,
};
// Thread extras (U4)
pub use model::ForkOrigin;
// Resume at reset (U6)
pub use model::ResumeAt;
pub use placement::{Checkout, Delivery};
pub use rpc::{ClientRequest, ErrorCode, Notification, Request, RpcError, StreamItem};
pub use shell::ShellSnapshot;
pub use sidebar::SearchField;
pub use sidebar::{Abilities, Placement, ProjectSidebar, SearchHit, Shelf, ThreadSidebar, TitleSource};
pub use thread::ThreadSnapshot;

use serde::{Deserialize, Serialize};

/// Bumped on any change old clients or daemons would misread. 2: commands, the event log, and the
/// shell and thread streams. 3: `run.interrupt` names the run it stops.
/// 4: thread statuses, shelves, search and thread management. 6: todo, subagent, compaction and
/// usage items; item times and parents (5 went to another branch). 7: clients and satellites
/// talk over `ftll-link` (framing `FTLL-LINK/1`) instead of JSON lines; blobs travel on lanes.
/// 8: git: thread workspaces, `git.*` commands and git status on thread streams.
/// 9: the commander: satellites register and stream their log to it (`subscribe_log`), thread
/// snapshots name their log, and commands and events gain a variant per commander subject.
/// 10: trust: credentials in `Hello.auth`, `device.*` commands and replies, and
/// `ErrorCode::Forbidden` for a request outside a device's scopes.
/// 11: routing through the commander: request delivery, `Unreachable`, `Queued`, logical projects
/// with checkouts, threads naming their machine, `subscribe_live`.
/// 14: agent tools: `hub.tool_call` on the uplink, `Reply::ToolResult`, and the `tool.*` questions
/// agents ask the user (12 and 13 are taken by other branches).
/// 15: terminals: `terminal_*` requests, their replies, and terminal lanes.
/// 16: runtime modes and grants, questions, project trust, and threads waiting on the user.
/// 17: loadouts: `config.*` commands, replies and events, `config.apply` to satellites, and the
/// `config.blob` uplink.
/// 18: unused (once held for the executor, E1, which landed after 19).
/// 19: git actions and pull requests: `git.message`, `git.action`, `git.forge`, `git.pr_*`,
/// `Thread::pr` with the `thread.pr_*` events, and `WorkspaceChoice::PullRequest`.
/// 20: Executor and the MCP catalog: `executor.*` and `catalog.*` commands, replies and events,
/// the `executor.mcp` uplink and its reply, and the `executor` MCP transport.
/// 21: reserved for the composer, which landed as 28.
/// 22: the Fleet UI: `subscribe_fleet` and `StreamItem::Fleet`, `machine.rename` with
/// `machine.renamed`, and backend health on the uplink.
/// 23: a mirror whose machine's history went backwards: `SubscribeLog.at`, `Machine::diverged`,
/// the `machine.diverged` and `machine.remirrored` events, and `machine.remirror`.
/// 25: the project hub: `hub.*` commands and events, `subscribe_hub` and `StreamItem::Hub`, and
/// the `hub.context` uplink with its reply (24 is onboarding's).
/// 26: onboarding: `setup.*` commands and replies (24 was held for it; it landed after 25).
/// 27: settings and providers: `settings.*` and `provider.*` commands and replies, and
/// `Bundle::settings`.
/// 28: the composer's attachments, delivery, queue, models, slash commands, file search, rewind
/// and usage.
/// 29: workspace files: `files.*` commands and replies, `subscribe_grep` and `StreamItem::Grep`
///.
/// 34: automations: `automation.*` commands, replies and events, `subscribe_automations` and
/// `StreamItem::Automations`, and the `automation_fired` inbox kind (30 to 33 are other units').
/// 35: a swarm's memory: `memory.*` commands and replies, and `Hub::memory`.
/// 36: the decision queue: `queue.*` commands and events, `subscribe_queue` and
/// `StreamItem::Queue`, and the `outbox_answered` inbox kind.
/// 37: accounts on the commander (BYOK): `account.*` commands and replies, the commander's
/// `credentials.*` pushes, the `credential.*` uplinks, sign-in method questions, the settings page
/// `accounts` and the onboarding step `accounts`.
/// 38: FTLL's tools for outside agents: `tool.call`, answered with `Reply::ToolResult`.
/// 39: thread extras: fork origins (`Thread::forked_from`), image sizes, and search hits with their
/// field, marks and machine; and no interaction mode (user: no plan mode): `Thread::mode` and the
/// `mode` of `thread.configure` and `thread.configured` are gone.
/// 40: the Board: `board.*` commands and events, `subscribe_board` and `StreamItem::Board`, its
/// inbox kinds, `Hub::board` (what on it waits on the user, also in the decision queue), and Board task triggers.
/// 41: agents' visuals: `visual.render` and `visual.open` commands and their replies.
/// 42: a swarm's artifacts: `artifact.*` commands and replies, `Hub::artifacts`, the
/// `artifact_published` and `artifact_comment` inbox kinds, `ToolCall::upload` and the
/// `artifact.blob` uplink request.
/// 43: projects and scripts: `scripts.*`, `clone.*`, `git.pull`, `git.init`, `git.restore_plan`,
/// `git.restore` and `git.restore_undo` with their replies.
/// 44: who can reach the commander: `machine.reach`, and `Network::reach` and `reach_fixed`;
/// onboarding's `Progress::folder`.
/// 45: dreaming: `dream.*` commands and replies, `Hub::dream`, and the dream worker's context role
/// (`Role::Dream`).
/// 46: named swarms (captains): `captain.*` commands, events and Drive replies, `Hubs::captains`,
/// the `captain` and `crew` context roles, and the `thread_waiting` inbox kind.
/// 47: adding a machine over SSH: `machine.ssh_add` and `machine.ssh_remove`, `Fleet::ssh` with
/// its jobs, and `Route::Ssh`.
/// 48: backups: `backup.*` commands and replies, the settings page `backups` and the `backups.*`
/// settings.
/// 49: thread transfer: `thread.move` and the commander's `transfer.*` steps with their replies,
/// `thread.imported` in a satellite's log, `transfer.progress` in the commander's, and
/// `Fleet::moves`.
/// 50: a swarm's finish: `hub.reorder` and `hub.reordered`, `Hub::rank` and `Hub::metrics` (with
/// usage by role), the settings `worker_preferences` and `accept_messages`, the captain commands'
/// settings boxed (same wire), and the `project_message` inbox kind.
/// 51: machines report which accounts runs used (the `credential.used` uplink); Board tasks link
/// artifacts (`Task::artifacts`, `TaskDetail::artifacts`, `board.task_create`'s `artifacts`, and
/// the tasks on an artifact's read); `board.post`'s `kind` goes out as `post_kind` (it clashed with
/// `Request`'s own `kind` tag, so a post never read back).
/// 52: batches: `swarm.launch`, `swarm.cancel` and `swarm.report` with their events and reply,
/// `Hubs::batches`, and the `batch_settled` inbox kind.
/// 53: automations launch batches (`Action::LaunchSwarm` carries its items, fixed or from a
/// webhook's body), and wake or start threads for a named swarm (`captain` on `WakeSwarm` and
/// `Template`).
/// 54: U6, the composer and app gaps: files in answers to agent questions (`question.respond`'s
/// `files`); `$` skills (`Attachment::Skill`, `AttachmentKind::Skill`, `SlashCommand::skill`);
/// usage limits (`usage.limits` and `Reply::UsageLimits`).
/// 55: Settings › Swarms: the settings page `swarms` (`Page::Swarms`).
/// 56: resume at reset on the machine: `thread.resume_at`, `thread.resume_set` and
/// `Thread::resume_at`.
/// 57: who started a thread: `ShellSnapshot::agents` and the commander's `thread.launched`.
/// 58: pull requests (N3): `pr.list`, `pr.view`, `pr.diff` and `pr.act` with their replies.
/// 59: self-update: `update.machine`, `update.apply`, `update.opencode` and `update.app`,
/// `Reply::AppBundle`, `Fleet::software`, `BackendHealth::supported`, and machines announcing
/// their build in `software`.
/// 60: N1, new and publish: `project.create` (`Reply::Created`), `git.publish`
/// (`Reply::Published`) and `git.publish_owners` (`Reply::PublishOwners`).
/// 61: issues (N3): `issue.list`, `issue.view`, `issue.act` and `issue.link` with their replies,
/// `Thread::issue` and the `thread.issue_set` event.
/// 62: N1, the device setting `threads.working` (the sidebar's Working section).
/// 63: Tailscale vouching: `Device::approved_by`, and the setting `machines.tailscale_approve`
/// (both removed in 91).
/// 64: worktree cleanup (N3): `Workspace::parked`, the `thread.worktree_parked` event and the
/// `worktrees.cleanup_archived_days` setting.
/// 65: N1, thread groups: `thread.group_set` (command and event) and `Thread::group`.
/// 66: diagnostics (N3/S5): `machine.diagnose` and its `Diagnosis`; settings page `diagnostics`.
/// 67: optional local OpenTelemetry export (`diagnostics.otlp_endpoint`).
/// 68: N2, optional follow-up drafts (`thread.suggest` and `Reply::Suggestion`).
/// 69: push hooks (N3): `git.action` and `git.publish` decisions, Inbox details and `git.hook_preview`.
/// 70: N1, `thread.side_chat` and the side chat marker on `ForkOrigin`.
/// 71: dream code drift, `files.exist` and its `files.missing` reply.
/// 72: N1, import user and assistant text with `thread.import`.
/// 73: N3, private Inbox requests and the admin-only `tool.secret_answer` command.
/// 74: N3, usage by model, the Usage settings page and custom prices.
/// 75: N1, move a conversation to a new project session with `thread.move_project`.
/// 76: `files.exist` can check a cited identifier in a file and report inconclusive checks.
/// 77: N1, project names and icons via `project.identity` and `ProjectSidebar::icon`.
/// 78: N3, idle compaction delay in the satellite settings.
/// 79: N3, revocable artifact.share links.
/// 80: N3, the opt-in Slack Socket Mode bridge.
/// 81: N3, optional named swarm filter on pr.list.
/// 82: N3, per-result review and durable follow-up stages for batches and automations.
/// 83: Diagnostics describes the local collector's resource metrics.
/// 84: N2, GitHub stacks, inline review threads and pull request guides.
/// 85: N3, admin-only Slack workspace, channel and member choices.
/// 86: N3, a thread can retain an ordered layout of repository worktrees.
/// 87: N3, the commander pins the project's repository layout on create and import.
/// 88: a satellite identifies the calling run so a crew question waits only for that turn.
/// 89: GitLab CLI availability for a checkout.
/// 90: the device settings catalogue defaults to a solid sidebar and names the instrument fonts.
/// 91: T1, no Tailscale: `Reach` is this machine or the LAN (`tailnet` reads as `lan`),
/// `Device::approved_by` and `machines.tailscale_approve` are gone.
/// 92: F1, build and device hosts: `fleet.*` machine settings, detected labels in a registration
/// and `machine.labels`, and each fleet machine's `host`.
/// 93: H1, the Artifact Studio's store: `artifact.kv` and `artifact::Summary::kv`.
/// 94: F2, builds: the `build.*` steps between a commander and its machines (snapshot, bundle,
/// place, have, start, watch, status, stop), and a build's `project`, `error` and `cancelling`
/// and an artifact's `dir`.
/// 95: F1, device leases: `device.*` from a commander to its device hosts, `fleet.release` and
/// `fleet.setup` from apps, and leases in the fleet's `activity`.
/// 96: F1, device mirrors: `Request::DeviceWatch`, the `Screen` lane, `fleet::Input` and
/// `fleet::Reply::Watching`.
/// 97: V1, Boat machines: `provision.*` (status, connect, disconnect, guard, add, stop, resume,
/// drain, delete, retry).
/// 98: B1, Baku: `fleet.setup` and `device.setup` name the `tool` they install; the `3d` role, a
/// host's `scenes_open` and `capabilities`, and `machine.tools`.
/// 99: K2, Settings › Secrets: `secret.overview`, `secret.use_store`, `secret.set` and
/// `secret.remove`, with `secret::Reply::Overview`.
/// 100: F1, fleet roles: the `fleet` duties a pairing grants (`device.pair`) and a joining
/// satellite asks for (`machine.register`), applied as it registers; `fleet.cordon`.
/// 101: V1, Boat machines in the fleet snapshot: `machine::Fleet::rent`.
/// 102: B1, the 3D tab: `Request::SceneWatch`, the `Stage` lane and `scene::{Down, Up}`.
/// 103: U7, auto-updates: `update.status`, `update.check`, `update.now` and `update.release`,
/// `update::Reply::Status`, the settings page `updates` and its `updates.*` settings, and a
/// version refusal's `software`.
/// 104: I1, issues agents file: `feedback.*` commands and replies, and `ToolCall::checkout`.
/// 105: I1, issues in swarms: `feedback.task`, `TaskLink::done`, the `issue_filed` trigger and
/// inbox kind, and the swarm setting `triage_issues`.
/// 106: G1, repos: the commander's `repos.heads`, `repos.receive` and `repos.send` to its machines.
/// 107: C1, the Chief of Staff: `chief.snapshot` and `chief.open`, with `chief::Reply::Chief`.
/// 108: G1, projects are repositories: `Project::git`, `remote` and `repo`, `placement.repo_add`,
/// and `git.init`'s `remote`.
/// 109: C1, Commander acts: `chief.pause`, `chief.resume`, and spend, budget and pause in `Today`.
/// 110: K3, the FTLL Vault: `secret::Store::Vault`, the default store.
/// 111: G1, Add a repo: `placement.github_repos`, with `repos::Reply::GitHub`.
/// 112: O2, `machine::Fleet::you` identifies the paired app receiving the snapshot.
/// 113: C1, `chief.errand`, first-message deadlines, errand summaries, inbox events and Drive revisions.
/// 114: K3, secret scopes and audit, live command and build environments.
/// 115: V2, the fleet map: `Request::SubscribeFlows`, `StreamItem::Flows` and `flows::*`.
/// 116: G1, `placement.github_budget` reads the commander's cached GitHub limits (`repos.github_budget`).
/// 117: C1, `chief.activity` and Commander on the hub stream.
/// 118: G1, `repos.publish`, `repos.fetch`, `repos.pull_read` and `repos.forge` for managed checkouts, `Forge::CommanderSignedOut`.
/// 119: K3, `secret.create` with initial scope, and revision checks on scope, rotation and removal.
/// 120: C1, Construct dream proposals, return briefs and structured decisions.
/// 121: AP1, `autopilot.*` controls and status for a linked PR on the Construct.
/// 122: I2, repository cleanup settings, issue routes and Today counts.
/// 123: AP1, `repos.autopilot` binds the PR to a satellite and requests a tool-free session proposal.
/// 124: C1, idea routes in Today and Activity, and chief.undo_idea.
/// 125: AP1, isolated agent turns, metered patches and checks on a pinned candidate.
/// 126: Construct can pause until a specific instant.
/// 127: U7, per-login allowances through `account.usage` and `credentials.usage`.
/// 128: show individual PR checks and reviewers, and select a base branch on creation.
/// 129: Include optional current activity in thread summaries and status events.
/// 130: Named swarm repository attachments, per-item batch targets and project swarm pause.
/// 131: fetch the exact Autopilot candidate diff for a one-time review.
/// 132: per-checkout branch, HEAD and change counts in grouped Git status.
/// 133: Add a habit, edit a kept habit and stop a particular dream.
/// 134: read the issue linked to a thread through the Construct's GitHub account.
/// 135: P1, background mirror checkouts with a destination, progress and cancellation.
/// 136: create a branch without switching, report upstream counts and list worktrees by thread.
/// 137: read GitHub review records and patches through the Construct.
/// 138: Include reviewed comments in a read-only artifact link on request.
/// 139: report database copies and let admins export and download a saved backup.
/// 140: A portable helper can report the previous host and its last successful use.
/// 141: request changes on a Board review and bind each grant to its request.
/// 142: select files for commits and restores, and review outgoing commits before pushing.
/// 143: name a Boat rental and cancel setup before it finishes.
/// 144: create a GitHub repository and push its first branch through the Construct.
/// 145: Settings usage includes daily input and output on the Construct's calendar.
/// 146: SSH adds can require an existing matching binary independently of service installation.
/// 147: a visual render can explicitly retry a cached failure.
/// 148: distinguish store and device mirror findings in machine diagnostics.
/// 149: queued messages can wait for a machine slot and retain a typed command.
/// 150: machines report thread occupancy and publish slot waits to the sidebar.
/// 151: project colours, archive dates and worktree queries by checkout machine.
/// 152: fleet release attempts, targeted retries, client staging and structured version refusals.
/// 153: a satellite names its machine in `Hello`, and one paired as another machine is refused.
/// 154: a thread's backend session and its freezing for a move are events in its log.
/// 155: list available thread logins and set a versioned pin against the thread's login revision.
/// 156: the generative canvas: `SubscribeCanvas`, its snapshot and patches, and `canvas.*`.
pub const PROTOCOL_VERSION: u32 = 156;

/// Encodes one message as a single line, newline included.
pub fn encode<T: Serialize>(message: &T) -> serde_json::Result<String> {
    let mut line = serde_json::to_string(message)?;
    line.push('\n');
    Ok(line)
}

/// How long [`encode`]'s line would be, without its newline and without building it.
pub fn encoded_len<T: Serialize>(message: &T) -> serde_json::Result<usize> {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    serde_json::to_writer(&mut count, message)?;
    Ok(count.0)
}

/// Decodes one line produced by [`encode`].
pub fn decode<'a, T: Deserialize<'a>>(line: &'a str) -> serde_json::Result<T> {
    serde_json::from_str(line.trim_end())
}

/// Milliseconds since the Unix epoch, the only clock on the wire.
pub type Millis = i64;
