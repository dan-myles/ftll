//! What a client asks the daemon to do. Each command goes in a [`crate::Request`] whose id makes a
//! retry safe: the daemon runs a request id once and answers every repeat, including one sent while
//! the first is still running, with the first outcome (a [`Reply`] or an error).

use serde::{Deserialize, Serialize};

use crate::composer::{Attachment, AttachmentBytes, Delivery, FileMatch, ModelInfo, SlashCommand};
use crate::ids::{ApprovalId, ProjectId, QueuedId, RunId, ThreadId, TurnItemId};
use crate::model::{Answers, ApprovalDecision, PermissionGrant, Project, ProjectTrust, RuntimeMode, Thread};
use crate::sidebar::{Placement, SearchHit, Shelf};
// git
use crate::git::{Commit, Diff, DiffKind, GitRef, WorkspaceChoice, WorktreeInfo};
// Git actions
use crate::git::{CommitMessage, Forge, GitAction, GitActionDone, GitMessage, PrInfo, PrText};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Add a folder on the daemon's machine. Adding the same path again returns the existing project.
    #[serde(rename = "project.add")]
    ProjectAdd { path: String },
    #[serde(rename = "project.list")]
    ProjectList,
    // Session import (N1)
    /// A fresh session with the imported transcript above its session boundary.
    #[serde(rename = "thread.import")]
    ThreadImport {
        project: ProjectId,
        model: Option<String>,
        messages: Vec<crate::transcript::Message>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repositories: Option<Vec<crate::git::Repository>>,
    },
    #[serde(rename = "thread.create")]
    ThreadCreate {
        project: ProjectId,
        title: Option<String>,
        /// `provider/model`, or `None` for the backend's default.
        model: Option<String>,
        // git
        /// Where the thread works. A new worktree is made before the backend session starts.
        #[serde(default)]
        workspace: WorkspaceChoice,
    },
    /// Start a run with this message. While a run is going, `delivery` queues it for when the run
    /// completes or steers it into the run.
    #[serde(rename = "message.send")]
    MessageSend {
        thread: ThreadId,
        text: String,
        #[serde(default)]
        attachments: Vec<Attachment>,
        #[serde(default)]
        delivery: Delivery,
    },
    /// Ask the backend to stop `run`. The run ends with a `run.finished` event. Fails with
    /// `Conflict` once `run` is no longer the thread's running run, so a replayed interrupt can't
    /// stop a later one.
    #[serde(rename = "run.interrupt")]
    RunInterrupt { thread: ThreadId, run: RunId },
    /// Answer an approval request. Answering one already answered the same way is accepted
    /// again; one the agent stopped waiting on fails with [`crate::ErrorCode::Expired`].
    #[serde(rename = "approval.respond")]
    ApprovalRespond {
        thread: ThreadId,
        approval: ApprovalId,
        decision: ApprovalDecision,
    },
    // Sidebar & thread management
    #[serde(rename = "thread.rename")]
    ThreadRename { thread: ThreadId, title: String },
    /// Ask the backend to title the thread from its conversation.
    #[serde(rename = "thread.regenerate_title")]
    ThreadRegenerateTitle { thread: ThreadId },
    /// Pin, settle, snooze or archive a thread, or put it back. Replies [`Reply::Placed`].
    #[serde(rename = "thread.shelve")]
    ThreadShelve { thread: ThreadId, shelf: Shelf },
    /// Undo: put the thread back at `place`, only if nothing has placed it since the change it
    /// reverses, whose reply gave `revision`. Send it after that reply.
    #[serde(rename = "thread.restore")]
    ThreadRestore {
        thread: ThreadId,
        place: Placement,
        revision: u64,
    },
    /// Rank these threads in this order, as after a drag. Threads not listed keep their rank.
    #[serde(rename = "thread.reorder")]
    ThreadReorder { threads: Vec<ThreadId> },
    /// The user saw the thread with `through` runs finished; clears unread unless more have.
    #[serde(rename = "thread.mark_read")]
    ThreadMarkRead { thread: ThreadId, through: u64 },
    #[serde(rename = "thread.mark_unread")]
    ThreadMarkUnread { thread: ThreadId },
    // Thread groups (N1)
    /// Put the thread in group `group` (a name, at most [`crate::sidebar::MAX_GROUP`] characters),
    /// or out of its group with `None`. Groups are names: threads in any project or on any machine
    /// with the same name are one group.
    #[serde(rename = "thread.group_set")]
    ThreadGroupSet { thread: ThreadId, group: Option<String> },
    /// Sends "continue" to a thread whose last run failed or was interrupted, if that run is the
    /// one the client saw end: `after` is the thread's finished-run count then. A second click, or
    /// a click on a run that has since stopped again, is refused.
    #[serde(rename = "thread.resume")]
    ThreadResume { thread: ThreadId, after: u64 },
    // Resume at reset (U6)
    /// Has the thread's machine send `thread.resume` at `resume`'s time, also with no app open;
    /// `None` takes it back. A thread that ran again meanwhile isn't resumed.
    #[serde(rename = "thread.resume_at")]
    ThreadResumeAt {
        thread: ThreadId,
        resume: Option<crate::model::ResumeAt>,
    },
    /// Delete the thread and its backend session. Its events stay in the log.
    #[serde(rename = "thread.delete")]
    ThreadDelete { thread: ThreadId },
    /// A new thread with this one's history up to the end of `item`'s run (all of it when `None`).
    #[serde(rename = "thread.fork")]
    ThreadFork {
        thread: ThreadId,
        item: Option<TurnItemId>,
    },
    // Side chats (N1)
    /// Fork an idle thread and keep the result under its parent in the sidebar.
    #[serde(rename = "thread.side_chat")]
    ThreadSideChat { thread: ThreadId },
    // Move project (N1)
    /// Move the transcript to a fresh thread on this satellite. The old id retires.
    #[serde(rename = "thread.move_project")]
    ThreadMoveProject {
        thread: ThreadId,
        project: ProjectId,
        /// Defaults to the destination project's model, like a new thread.
        #[serde(default)]
        model: Option<String>,
        /// The source machine, also used to replay the receipt after the old thread is gone.
        #[serde(default)]
        machine: Option<crate::MachineId>,
    },
    /// Threads whose title or messages match `query`, best first. Archived threads are left out.
    /// A search on a `channel` stops any earlier one on it that's still going.
    #[serde(rename = "thread.search")]
    ThreadSearch {
        query: String,
        limit: u32,
        #[serde(default)]
        channel: Option<String>,
    },
    /// A thread in a new folder the daemon makes, with no project of the user's.
    #[serde(rename = "scratch.create")]
    ScratchCreate { model: Option<String> },
    /// Make a scratch folder a project of its own, in place.
    #[serde(rename = "project.promote")]
    ProjectPromote { project: ProjectId },
    // Project identity (N1)
    /// Changes the display name and mark together, leaving every checkout in place.
    #[serde(rename = "project.identity")]
    ProjectIdentity {
        project: ProjectId,
        name: String,
        icon: Option<crate::sidebar::ProjectIcon>,
        /// Omitted by name-only clients to preserve the current colour.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<crate::sidebar::ProjectColor>,
    },
    #[serde(rename = "project.pin")]
    ProjectPin { project: ProjectId, pinned: bool },
    #[serde(rename = "project.archive")]
    ProjectArchive { project: ProjectId, archived: bool },
    // git
    /// Read the thread's git status again now (the app regained focus, say). The new status
    /// arrives on the thread's subscription.
    #[serde(rename = "git.refresh")]
    GitRefresh { thread: ThreadId },
    /// Branches of the thread's repository, local first, newest first, at most `limit`
    /// ([`crate::git::MAX_REFS`] at most), filtered by `query` when given.
    #[serde(rename = "git.refs")]
    GitRefs {
        thread: ThreadId,
        #[serde(default)]
        query: Option<String>,
        limit: u32,
    },
    /// Make branch `name` from `from` (HEAD when `None`). Switch to it unless `stay` is set.
    #[serde(rename = "git.branch_create")]
    GitBranchCreate {
        thread: ThreadId,
        name: String,
        #[serde(default)]
        from: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        stay: bool,
    },
    /// Check out `branch` in the thread's workspace. A remote branch (`origin/x`) checks out a
    /// local branch tracking it. Refused while the workspace has uncommitted changes to tracked
    /// files, or when another worktree has the branch.
    #[serde(rename = "git.switch")]
    GitSwitch { thread: ThreadId, branch: String },
    /// The project's worktrees.
    #[serde(rename = "git.worktrees")]
    GitWorktrees {
        project: ProjectId,
        /// Query a registered checkout even if it has no threads. Exclusive with `thread`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<crate::MachineId>,
        /// List worktrees on this thread's machine when the project has multiple checkouts.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<ThreadId>,
    },
    /// Remove the thread's worktree (not its branch). Refused with `Conflict`
    /// ([`crate::git::DIRTY_WORKTREE`]) while it has uncommitted changes, unless `force`; refused
    /// while another thread works in it. A worktree already gone is accepted.
    #[serde(rename = "git.worktree_remove")]
    GitWorktreeRemove { thread: ThreadId, force: bool },
    /// A diff of the thread's workspace.
    #[serde(rename = "git.diff")]
    GitDiff { thread: ThreadId, diff: DiffKind },
    /// The newest commits on the workspace's HEAD, at most `limit` ([`crate::git::MAX_COMMITS`]
    /// at most).
    #[serde(rename = "git.commits")]
    GitCommits { thread: ThreadId, limit: u32 },
    // Approvals
    /// Answer a question, or dismiss it with `None`. Repeats and expiry as `approval.respond`.
    #[serde(rename = "question.respond")]
    QuestionRespond {
        thread: ThreadId,
        request: ApprovalId,
        answers: Option<Answers>,
        // Agent questions (U6)
        /// Files for questions that take the user's own words, by question key: the machine keeps
        /// them in its data folder and adds their paths to that question's answer. Inline bytes
        /// only, within the limits of a message's attachments ([`crate::composer::MAX_ATTACHMENTS`],
        /// [`crate::composer::MAX_MESSAGE_BYTES`]).
        #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        files: std::collections::BTreeMap<String, Vec<Attachment>>,
    },
    /// Takes effect on the agent's next request for permission.
    #[serde(rename = "thread.runtime_mode.set")]
    ThreadRuntimeModeSet { thread: ThreadId, mode: RuntimeMode },
    /// The mode new threads start in.
    #[serde(rename = "runtime_mode.default.set")]
    DefaultRuntimeModeSet { mode: RuntimeMode },
    /// Takes back an "always allow": requests it covered ask again from the next one. Revoking
    /// one the thread doesn't hold is accepted and changes nothing.
    #[serde(rename = "thread.grant.revoke")]
    ThreadGrantRevoke {
        thread: ThreadId,
        grant: PermissionGrant,
    },
    /// The user's choice about a project's own OpenCode config. New threads follow it; a thread
    /// that reads the config only goes on while the project is trusted.
    #[serde(rename = "project.trust.set")]
    ProjectTrustSet { project: ProjectId, trust: ProjectTrust },
    // Push review
    /// Read outgoing commits from the local tracking refs. Does not fetch or run hooks.
    #[serde(rename = "git.push_preview")]
    GitPushPreview { thread: ThreadId },
    // Git actions
    /// Draft the messages `action` needs, written by the thread's model from its diff and
    /// conversation. Nothing runs: the user edits them and sends `git.action`.
    #[serde(rename = "git.message")]
    GitMessage { thread: ThreadId, action: GitAction },
    /// Commit (everything not committed, untracked files included), push, open a pull request, or
    /// a combination, in that order, with these messages. A step whose work is already done (a
    /// retry after a crash) is skipped: nothing to commit, nothing to push, a pull request already
    /// open for the branch.
    #[serde(rename = "git.action")]
    GitAction {
        thread: ThreadId,
        action: GitAction,
        #[serde(default)]
        commit: Option<CommitMessage>,
        #[serde(default)]
        pr: Option<PrText>,
        /// Literal workspace-relative files to commit. Omit for all changes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        paths: Option<Vec<String>>,
        /// The review returned by git.push_preview, when the client showed a push preview.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reviewed: Option<String>,
        // Push hooks (N3)
        /// The digest from a PushHooks reply, after the user agrees to this push.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        approved_hooks: Option<crate::git::HookApproval>,
    },
    /// Whether this machine can work with pull requests ([`Reply::Forge`]).
    #[serde(rename = "git.forge")]
    GitForge { thread: ThreadId },
    /// Link pull request `pr` (a number or a URL) to the thread, replacing any other.
    #[serde(rename = "git.pr_link")]
    GitPrLink { thread: ThreadId, pr: String },
    /// Unlink the thread's pull request. It isn't linked again by its branch.
    #[serde(rename = "git.pr_unlink")]
    GitPrUnlink { thread: ThreadId },
    /// Tell the thread's agent when checks fail or reviews and comments come in, or stop.
    #[serde(rename = "git.pr_watch")]
    GitPrWatch { thread: ThreadId, watch: bool },
    /// Read the linked pull request again now. Its new state arrives as an event.
    #[serde(rename = "git.pr_refresh")]
    GitPrRefresh { thread: ThreadId },
    /// Look pull request `pr` (a number or a URL) up in the project's repository.
    #[serde(rename = "git.pr_resolve")]
    GitPrResolve { project: ProjectId, pr: String },
    // Composer
    /// The models the project's backend can run, and its default.
    #[serde(rename = "model.list")]
    ModelList { project: ProjectId },
    /// The backend's own slash commands for the project.
    #[serde(rename = "command.list")]
    SlashCommandList { project: ProjectId },
    // Usage limits (U6)
    /// The account's allowance where the project runs, when its agent harness reports one.
    /// Replies [`Reply::UsageLimits`].
    #[serde(rename = "usage.limits")]
    UsageLimits { project: ProjectId },
    /// Fuzzy-match workspace paths against `query`, best first.
    #[serde(rename = "file.search")]
    FileSearch {
        project: ProjectId,
        query: String,
        limit: u32,
    },
    // Per-thread login
    #[serde(rename = "thread.logins")]
    ThreadLogins { thread: ThreadId },
    #[serde(rename = "thread.login_set")]
    ThreadLoginSet {
        thread: ThreadId,
        revision: u64,
        selection: crate::credential::Selection,
    },
    /// Set the model and its variant for the thread's next messages.
    #[serde(rename = "thread.configure")]
    ThreadConfigure {
        thread: ThreadId,
        model: Option<String>,
        variant: Option<String>,
    },
    // N2: generate a draft without starting a turn or changing session history.
    #[serde(rename = "thread.suggest")]
    ThreadSuggest { thread: ThreadId, run: RunId },
    /// Summarize the conversation so far to free the context window. Runs like a message.
    #[serde(rename = "thread.compact")]
    ThreadCompact { thread: ThreadId },
    /// Start a fresh backend session in the same thread. The transcript stays; the agent forgets it.
    #[serde(rename = "thread.clear")]
    ThreadClear { thread: ThreadId },
    /// Drop the user message `item` and everything after it, from the transcript and the agent's
    /// history. Files are left as they are.
    #[serde(rename = "thread.rewind")]
    ThreadRewind { thread: ThreadId, item: TurnItemId },
    /// Run one of the backend's slash commands, like a message.
    #[serde(rename = "command.run")]
    SlashCommandRun {
        thread: ThreadId,
        name: String,
        arguments: String,
    },
    /// Send a queued message now: steered into the running run, or starting one.
    #[serde(rename = "queue.send_now")]
    QueueSendNow { thread: ThreadId, id: QueuedId },
    #[serde(rename = "queue.update")]
    QueueUpdate {
        thread: ThreadId,
        id: QueuedId,
        text: String,
    },
    #[serde(rename = "queue.remove")]
    QueueRemove { thread: ThreadId, id: QueuedId },
    /// Move a queued message to position `to` (0 is sent first).
    #[serde(rename = "queue.move")]
    QueueMove { thread: ThreadId, id: QueuedId, to: u32 },
    /// Send an undelivered message again, with the id it was first sent with.
    #[serde(rename = "delivery.retry")]
    DeliveryRetry { thread: ThreadId, item: TurnItemId },
    /// Give up on an undelivered message. It stays in the transcript, marked as not sent.
    #[serde(rename = "delivery.discard")]
    DeliveryDiscard { thread: ThreadId, item: TurnItemId },
    /// The bytes of attachment `position` (as listed in the message's attachments) of the user
    /// message `item`, for a preview. One attachment at a time, so a reply stays small.
    #[serde(rename = "attachment.read")]
    AttachmentRead {
        thread: ThreadId,
        item: TurnItemId,
        position: u32,
    },
    // Commander
    /// Add a folder on this machine as its checkout of `project`, a project another machine
    /// already has: a commander sends it for `placement.project_add` with a project. The same
    /// folder again returns the same project; a folder that is already another project is refused.
    #[serde(rename = "project.attach")]
    ProjectAttach { project: ProjectId, path: String },
    // One variant per subject, each wrapping that subject's own enum, whose variants carry their
    // dotted wire names (`machine.list`, `hub.board.create_task`). Untagged here, so the wire has
    // no extra level: a command name the variants above don't know is tried against each subject.
    // They stay last: serde tries untagged variants only after every tagged one.
    #[serde(untagged)]
    Machine(crate::machine::Command),
    #[serde(untagged)]
    Placement(crate::placement::Command),
    #[serde(untagged)]
    Config(crate::config::Command),
    #[serde(untagged)]
    Hub(crate::hub::Command),
    #[serde(untagged)]
    Automation(crate::automation::Command),
    // Board
    #[serde(untagged)]
    Board(crate::hub::board::Command),
    #[serde(untagged)]
    Captain(crate::captain::Command),
    // Batches (H10)
    #[serde(untagged)]
    Swarm(crate::swarm::Command),
    // Agent tools
    #[serde(untagged)]
    Tool(crate::tool::Command),
    // Executor
    #[serde(untagged)]
    Executor(crate::executor::Command),
    #[serde(untagged)]
    Catalog(crate::catalog::Command),
    // Onboarding
    #[serde(untagged)]
    Setup(crate::setup::Command),
    // Settings and providers
    #[serde(untagged)]
    Settings(crate::settings::Command),
    #[serde(untagged)]
    Provider(crate::provider::Command),
    // Files panel
    #[serde(untagged)]
    Files(crate::files::Command),
    // Memory (H2)
    #[serde(untagged)]
    Memory(crate::hub::memory::Command),
    // Outbox and the decision queue
    #[serde(untagged)]
    Queue(crate::queue::Command),
    // BYOK (K1): `account.*` from apps, and the commander's `credentials.*` pushes to satellites.
    #[serde(untagged)]
    Account(crate::credential::Command),
    #[serde(untagged)]
    Credentials(crate::credential::Push),
    // Portable secrets (K2)
    #[serde(untagged)]
    Secret(crate::secret::Command),
    // Issues agents file (I1)
    #[serde(untagged)]
    Feedback(crate::feedback::Command),
    // The Chief of Staff (C1)
    #[serde(untagged)]
    Chief(crate::chief::Command),
    // The generative canvas (G1)
    #[serde(untagged)]
    Canvas(crate::canvas::Command),
    // Autopilot (AP1)
    #[serde(untagged)]
    Autopilot(crate::autopilot::Command),
    // Self-update (U6)
    #[serde(untagged)]
    Update(crate::update::Command),
    // Agents' visuals (V1)
    #[serde(untagged)]
    Visual(crate::visual::Command),
    // Artifacts (H5)
    #[serde(untagged)]
    Artifact(crate::hub::artifact::Command),
    // Projects and scripts
    #[serde(untagged)]
    Repo(crate::repo::Command),
    // Dreaming (H8)
    #[serde(untagged)]
    Dream(crate::hub::dream::Command),
    // Export, import, backup (P3)
    #[serde(untagged)]
    Backup(crate::backup::Command),
    // Thread transfer (H9)
    #[serde(untagged)]
    Transfer(crate::transfer::Command),
    // Pull requests (N3)
    #[serde(untagged)]
    Pulls(crate::pulls::Command),
    // Issues (N3)
    #[serde(untagged)]
    Issues(crate::issues::Command),
    // Builds (F2)
    #[serde(untagged)]
    Build(crate::build::Command),
    // Repos, not folders (G1): the commander's steps to its machines.
    #[serde(untagged)]
    Repos(crate::repos::Command),
    // Build hosts and device mirrors (F1): `fleet.*` from apps, and the commander's `device.*`
    // to a device host.
    #[serde(untagged)]
    Fleet(crate::fleet::Command),
    #[serde(untagged)]
    Device(crate::fleet::Device),
    // Boat machines (V1): the commander rents and runs them.
    #[serde(untagged)]
    Provision(crate::provision::Command),
}

impl Command {
    /// Whether a machine (a satellite) runs this command, rather than the commander itself.
    /// Where a commander sends it is [`Command::target`].
    pub fn is_machine_command(&self) -> bool {
        !matches!(
            self,
            Command::Machine(_)
                | Command::Placement(_)
                | Command::Config(_)
                | Command::Hub(_)
                | Command::Automation(_)
                // Board
                | Command::Board(_)
                | Command::Captain(_)
                // The generative canvas (G1)
                | Command::Canvas(_)
                // Batches (H10)
                | Command::Swarm(_)
                | Command::Tool(_)
                | Command::Executor(_)
                | Command::Catalog(_)
                // Onboarding: the commander answers, forwarding `setup.doctor` and `setup.fix`.
                | Command::Setup(_)
                // Settings and providers: the commander answers, forwarding `provider.*` to the
                // machine it names.
                | Command::Settings(_)
                | Command::Provider(_)
                // Memory (H2)
                | Command::Memory(_)
                // Outbox and the decision queue: the commander answers, routing approvals'
                // answers to their machines itself.
                | Command::Queue(_)
                // BYOK (K1): the commander answers accounts; it sends `credentials.*` itself, on
                // a satellite's own link, never through routing.
                | Command::Account(_)
                | Command::Credentials(_)
                // Portable secrets (K2): the commander answers; its secrets never leave it.
                | Command::Secret(_)
                // Issues agents file (I1): the commander keeps them.
                | Command::Feedback(_)
                // The Chief of Staff (C1): the commander keeps it.
                | Command::Chief(_)
                | Command::Autopilot(_)
                // Agents' visuals (V1): the commander renders them.
                | Command::Visual(_)
                // Artifacts (H5)
                | Command::Artifact(_)
                // Dreaming (H8)
                | Command::Dream(_)
                // Export, import, backup (P3): the commander backs itself up.
                | Command::Backup(_)
                // Thread transfer (H9): the commander runs a move, sending its steps itself.
                | Command::Transfer(_)
                // Builds (F2): the commander runs the queue, sending its steps itself.
                | Command::Build(_)
                // Repos, not folders (G1): the commander sends these steps itself.
                | Command::Repos(_)
                // Build hosts and device mirrors (F1): the commander answers `fleet.*` and sends
                // `device.*` itself, on a device host's own link.
                | Command::Fleet(_)
                | Command::Device(_)
                // Boat machines (V1): the commander rents machines itself.
                | Command::Provision(_)
        )
    }
}

// A reply is built once per request and serialized at once; a whole `Thread` inline is fine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "snake_case")]
pub enum Reply {
    // Per-thread login
    ThreadLogins {
        current: crate::credential::ThreadLogin,
        choices: Vec<crate::credential::LoginChoice>,
    },
    Project {
        project: Project,
    },
    Projects {
        projects: Vec<Project>,
    },
    Thread {
        thread: Thread,
    },
    MessageSent {
        run: RunId,
        item: TurnItemId,
    },
    /// The command was accepted; its effects arrive as events.
    Accepted,
    /// A subscription started; its items arrive as [`crate::Notification::Stream`].
    Subscribed,
    // Sidebar & thread management
    SearchResults {
        query: String,
        hits: Vec<SearchHit>,
    },
    /// Where a thread was and is now, and its placement revision now, for undo.
    Placed {
        before: Placement,
        after: Placement,
        revision: u64,
    },
    // Links
    /// The answer to [`crate::Request::BlobGet`]: accept `ticket` to read the blob's `size` bytes.
    Blob {
        ticket: crate::lane::LaneTicket,
        size: u64,
    },
    // git
    GitRefs {
        refs: Vec<GitRef>,
        /// More matched than `limit`.
        truncated: bool,
    },
    Worktrees {
        worktrees: Vec<WorktreeInfo>,
    },
    Diff {
        diff: Box<Diff>,
    },
    Commits {
        commits: Vec<Commit>,
    },
    // Push review
    GitPushPreview {
        preview: Box<crate::git::PushPreview>,
    },
    // Git actions
    GitMessage {
        message: GitMessage,
    },
    GitActionDone {
        done: GitActionDone,
    },
    Forge {
        forge: Forge,
    },
    PullRequest {
        pr: PrInfo,
    },
    // Push hooks (N3)
    PushHooks {
        hooks: crate::git::PushHooks,
    },
    // Commander
    /// The answer to [`crate::machine::Command::List`].
    Machines {
        machines: Vec<crate::machine::Machine>,
    },
    /// The answer to [`crate::machine::Uplink::Reach`]: `ftll://<key>?relay=…&addr=…`, a pairing
    /// link with no code, or `None` when the commander doesn't run iroh.
    Reach {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
    },
    /// The answer to [`crate::machine::Command::Network`].
    Network {
        network: crate::machine::Network,
    },
    // Diagnostics (N3/S5)
    /// The answer to [`crate::machine::Command::Diagnose`].
    Diagnosis {
        diagnosis: crate::machine::Diagnosis,
    },
    // Trust
    /// The answer to `device.list`.
    Devices {
        devices: Vec<crate::machine::Device>,
    },
    /// The answer to `device.pair`.
    Pairing {
        pairing: crate::machine::Pairing,
    },
    /// The answer to `device.approve`: the device as it is now.
    Device {
        device: crate::machine::Device,
    },
    /// The answer to `device.revoke`: the device as it was, and how many live links closed.
    Revoked {
        device: crate::machine::Device,
        closed: u32,
    },
    // Commander
    /// The command's machine is offline, so the commander keeps it until the machine is back and
    /// runs it then, unless `expires_at` passes first. Sending the same request id again answers
    /// this again while it waits, and its outcome once it ran.
    Queued {
        machine: crate::MachineId,
        expires_at: crate::Millis,
    },
    // Agent tools
    /// The answer to an agent's tool call ([`crate::machine::Uplink::ToolCall`]).
    ToolResult {
        result: crate::tool::ToolResult,
    },
    /// The answer to `tool.questions`.
    Questions {
        questions: Vec<crate::tool::Question>,
    },
    // terminal
    /// The answer to [`crate::Request::TerminalAttach`]: accept `ticket` for the terminal's lane.
    /// Output on it starts at offset `from`; with `reset` the client clears what it showed
    /// first, since `from` is not where its last attach left off.
    TerminalAttached {
        terminal: crate::terminal::TerminalInfo,
        ticket: crate::lane::LaneTicket,
        from: u64,
        reset: bool,
    },
    /// The answer to [`crate::Request::TerminalList`].
    Terminals {
        terminals: Vec<crate::terminal::TerminalInfo>,
    },
    // Executor
    /// The answer to an `executor.mcp` uplink: Executor's response to the tunnelled request.
    ExecutorMcp {
        response: crate::executor::McpResponse,
    },
    // Hub core
    /// The answer to [`crate::machine::Uplink::HubContext`]: `None` when the thread's project has
    /// no hub on, so its session carries no hub entry.
    HubContext {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context: Option<crate::hub::Context>,
    },
    // Composer
    /// The message waits in the thread's queue.
    MessageQueued {
        id: QueuedId,
    },
    Models {
        models: Vec<ModelInfo>,
        /// `provider/model` the backend uses when a thread names none.
        default: Option<String>,
    },
    // N2: no suggestion if the run is stale or there is no useful next message.
    Suggestion {
        text: Option<String>,
    },
    SlashCommands {
        commands: Vec<SlashCommand>,
    },
    // Usage limits (U6)
    /// `None` when the harness reports no allowance for the account in use.
    UsageLimits {
        limits: Option<crate::composer::UsageLimits>,
    },
    Files {
        files: Vec<FileMatch>,
    },
    Attachment {
        attachment: AttachmentBytes,
    },
    // Self-update (U6)
    /// The commander's app bundle, packed as a zip in its blob store (`update.app`): `build` is
    /// the build of the `ftll` inside it.
    AppBundle {
        blob: crate::lane::BlobId,
        size: u64,
        build: String,
    },
    // Loadouts
    /// The answer to a `config.*` command: untagged and last, its variants carry their own dotted
    /// names (`config.status`).
    #[serde(untagged)]
    Config(crate::config::Reply),
    // Executor
    #[serde(untagged)]
    Executor(crate::executor::Reply),
    #[serde(untagged)]
    Catalog(crate::catalog::Reply),
    // Onboarding
    #[serde(untagged)]
    Setup(crate::setup::Reply),
    // Settings and providers
    #[serde(untagged)]
    Settings(crate::settings::Reply),
    #[serde(untagged)]
    Provider(crate::provider::Reply),
    // Files panel: the workspace's files (`files.*` replies; the composer's `file.search` answers
    // with `Files` above).
    #[serde(untagged)]
    Workspace(crate::files::Reply),
    // Automations
    #[serde(untagged)]
    Automation(crate::automation::Reply),
    // Memory (H2)
    #[serde(untagged)]
    Memory(crate::hub::memory::Reply),
    // BYOK (K1)
    #[serde(untagged)]
    Account(crate::credential::Reply),
    // Portable secrets (K2)
    #[serde(untagged)]
    Secret(crate::secret::Reply),
    // Issues agents file (I1)
    #[serde(untagged)]
    Feedback(crate::feedback::Reply),
    // The Chief of Staff (C1)
    #[serde(untagged)]
    Chief(crate::chief::Reply),
    // The generative canvas (G1)
    #[serde(untagged)]
    Canvas(crate::canvas::Reply),
    // Autopilot (AP1)
    #[serde(untagged)]
    Autopilot(crate::autopilot::Reply),
    // Agents' visuals (V1)
    #[serde(untagged)]
    Visual(crate::visual::Reply),
    // Artifacts (H5)
    #[serde(untagged)]
    Artifact(crate::hub::artifact::Reply),
    // Projects and scripts
    #[serde(untagged)]
    Repo(crate::repo::Reply),
    // Dreaming (H8)
    #[serde(untagged)]
    Dream(crate::hub::dream::Reply),
    // Named swarms (H7): a captain's Drive.
    #[serde(untagged)]
    Captain(crate::captain::Reply),
    // Export, import, backup (P3)
    #[serde(untagged)]
    Backup(crate::backup::Reply),
    // Thread transfer (H9)
    #[serde(untagged)]
    Transfer(crate::transfer::Reply),
    // Builds (F2)
    #[serde(untagged)]
    Build(crate::build::Reply),
    // Repos, not folders (G1)
    #[serde(untagged)]
    Repos(crate::repos::Reply),
    // Batches (H10)
    #[serde(untagged)]
    Swarm(crate::swarm::Reply),
    // Pull requests (N3)
    #[serde(untagged)]
    Pulls(crate::pulls::Reply),
    // Issues (N3)
    #[serde(untagged)]
    Issues(crate::issues::Reply),
    // Build hosts and device mirrors (F1)
    #[serde(untagged)]
    Fleet(crate::fleet::Reply),
    // Boat machines (V1)
    #[serde(untagged)]
    Provision(crate::provision::Reply),
    // Auto-updates (U7)
    #[serde(untagged)]
    Release(crate::update::Reply),
}
