//! Source control on a satellite: where a thread works, its git status, branches, worktrees and
//! diffs.
//!
//! Git runs on the satellite, never in an app. A thread works in its project's folder (`Local`) or
//! in a worktree of the project. Its status arrives on the thread's own subscription as
//! [`crate::StreamItem::Git`], whenever the satellite sees the checkout change; everything else is
//! asked for with a `git.*` command. Large diffs travel as blobs on a lane ([`crate::lane`]).
//!
//! Git actions (commit, push, open a pull request, and the three combined) run on the satellite
//! too, with a message the user saw and could edit first (`git.message` drafts one with the
//! thread's model). A pull request a thread made or found is the thread's [`ThreadPr`], kept in
//! the log (`thread.pr_*` events) so every client's sidebar sees it.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::RunId;

/// Most commits `git.commits` returns.
pub const MAX_COMMITS: u32 = 100;
/// Most refs `git.refs` returns.
pub const MAX_REFS: u32 = 500;
/// Patch bytes a `git.diff` reply carries itself. A larger diff's patch is a blob, fetched on a
/// lane, so it never holds up chat events on the link.
pub const DIFF_INLINE_BYTES: usize = 1024 * 1024;
/// The largest diff a satellite reads.
pub const DIFF_MAX_BYTES: usize = 64 * 1024 * 1024;

/// One registered checkout and its location under a thread's root. Only the satellite
/// resolves the project ID to a machine path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repository {
    pub project: crate::ProjectId,
    pub folder: String,
}

/// Maximum number of Git worktrees a thread can own.
pub const MAX_REPOSITORIES: usize = 8;

/// Check a configured layout before saving it and again before using it on another
/// machine. An empty list disables grouping. Ordinary workspaces carry no members.
pub fn check_layout(owner: &crate::ProjectId, members: &[Repository]) -> Result<(), &'static str> {
    if members.is_empty() {
        return Ok(());
    }
    if !(2..=MAX_REPOSITORIES).contains(&members.len()) {
        return Err("Choose between two and eight repositories");
    }
    if &members[0].project != owner {
        return Err("The first repository must be this project");
    }
    let mut paths = Vec::<String>::new();
    for (i, member) in members.iter().enumerate() {
        if member.project.as_str().is_empty()
            || member.project.as_str().len() > 256
            || members[..i].iter().any(|m| m.project == member.project)
        {
            return Err("Choose a distinct project for each repository");
        }
        // Use the same portable spelling for path comparisons, Git patch headers
        // and file browsing. Reject aliases instead of normalizing user input.
        if member.folder.len() > 192
            || member.folder.split('/').any(|part| {
                part.is_empty()
                    || part.ends_with('.')
                    || part.eq_ignore_ascii_case(".git")
                    || !part
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
            })
        {
            return Err(
                "Use relative folders like apps/shop with letters, digits, dots, dashes or underscores",
            );
        }
        let path = format!("{}/", member.folder.to_ascii_lowercase());
        if paths.iter().any(|p| path.starts_with(p) || p.starts_with(&path)) {
            return Err("Repository folders cannot overlap");
        }
        paths.push(path);
    }
    Ok(())
}

/// Where a thread works, fixed when it is made.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Workspace {
    /// Absolute path on the satellite's machine, symlinks resolved.
    pub path: String,
    /// A worktree of the project, not its own folder.
    pub worktree: bool,
    // Cleanup (N3)
    /// The branch the worktree was on when cleanup removed it from an archived thread. The
    /// machine makes it again from that branch when the thread is unarchived or given work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parked: Option<String>,
    /// Ordered layout fixed at creation. When populated, `path` contains these
    /// worktrees and is not itself a Git checkout.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repositories: Vec<Repository>,
}

/// Where `thread.create` should put a new thread.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum WorkspaceChoice {
    /// The project's own folder.
    #[default]
    Local,
    /// The commander supplies this from the saved project layout, never a client's
    /// choice of member projects. An empty list means the ordinary local folder.
    Repositories { members: Vec<Repository> },
    /// A new worktree on a new branch, `<prefix><slug of the title>`, made from `base` (the
    /// project's current branch when `None`).
    NewWorktree {
        #[serde(default)]
        base: Option<String>,
    },
    /// A worktree the project already has, by its path.
    Worktree { path: String },
    // Git actions
    /// A new worktree checked out on pull request `number`'s head, linked to it.
    PullRequest { number: u64 },
}

/// A workspace's git state, as `git status` reports it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GitStatus {
    /// The folder the thread works in.
    pub workspace: String,
    pub worktree: bool,
    /// `false` when Git could not read the checkout or any member of a group.
    pub repo: bool,
    /// The checked-out branch; `None` when HEAD is detached or the repository has no commits.
    pub branch: Option<String>,
    /// HEAD's commit, abbreviated; `None` before the first commit.
    pub head: Option<String>,
    /// `origin/main`, say.
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub staged: u32,
    pub unstaged: u32,
    pub untracked: u32,
    pub conflicted: u32,
    /// The branch a "branch vs base" diff compares with: the remote's default branch, else
    /// `main` or `master`.
    pub base: Option<String>,
    /// When the satellite read it.
    pub at: Millis,
    // Git actions
    /// The remote a push goes to: the upstream's, else `origin`, else the only one. `None` with
    /// no remote at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    /// Commits on HEAD that `base` doesn't have: what a pull request would carry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ahead_of_base: Option<u32>,
    /// In layout order for a grouped thread. Ordinary checkouts use the fields above.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checkouts: Vec<CheckoutStatus>,
}

/// One member of a grouped workspace, from the same read as the aggregate counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckoutStatus {
    /// Relative to the thread root, as in [`Repository::folder`].
    pub folder: String,
    pub repo: bool,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub changed: u32,
}

impl GitStatus {
    /// Uncommitted files of any kind.
    pub fn changed(&self) -> u32 {
        self.staged + self.unstaged + self.untracked + self.conflicted
    }
}

/// A branch, local or remote.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GitRef {
    /// `feat/x`, or `origin/feat/x` for a remote branch.
    pub name: String,
    /// The remote it belongs to, for a remote branch.
    pub remote: Option<String>,
    /// Checked out in this workspace.
    pub current: bool,
    /// Checked out in another worktree, at this path. Switching to it here would fail.
    pub worktree: Option<String>,
    pub upstream: Option<String>,
    /// Local commits ahead of and behind the upstream. Absent for a missing upstream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracking: Option<Tracking>,
    /// The tip's commit time.
    pub at: Millis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Tracking {
    pub ahead: u32,
    pub behind: u32,
}

/// One worktree of a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeInfo {
    pub path: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    /// The project's own folder.
    pub main: bool,
    /// Made by this satellite, under its data folder.
    pub ours: bool,
}

/// What a diff compares.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DiffKind {
    /// What one run changed: the workspace when the turn began against when it ended (or now,
    /// while it runs).
    Turn { run: RunId },
    /// Everything not committed, untracked files included, against HEAD.
    Uncommitted,
    /// The workspace, committed or not, against where it left the base branch.
    Branch,
    /// One commit against its first parent.
    Commit { sha: String },
}

/// What happened to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileChange {
    Added,
    Deleted,
    Modified,
    Renamed,
    Copied,
    /// Only its mode changed.
    Mode,
}

/// One file of a diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffFile {
    /// The path after the change (before it, for a deleted file).
    pub path: String,
    /// The path before a rename or copy.
    pub old_path: Option<String>,
    pub change: FileChange,
    pub binary: bool,
    pub additions: u32,
    pub deletions: u32,
    /// This file's part of `git diff`, headers included. `None` when the diff came as a blob, or
    /// when this file alone was too large to show.
    pub patch: Option<String>,
}

/// A diff, as `git.diff` answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diff {
    pub kind: DiffKind,
    /// What the left side is, for a header: a branch, a commit or "start of turn".
    pub from: String,
    /// What the right side is.
    pub to: String,
    pub files: Vec<DiffFile>,
    /// The whole `git diff` output, when it was over [`DIFF_INLINE_BYTES`]: fetch it with
    /// `blob.get`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<crate::lane::BlobId>,
}

/// One commit in `git.commits`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    pub sha: String,
    pub short: String,
    pub subject: String,
    pub author: String,
    pub at: Millis,
}

/// A switch stopped for local edits, so the client can offer to review them.
pub const DIRTY_SWITCH: &str = "Your local changes would be overwritten by switching branches. Commit, stash, or discard them, then switch again.";

/// Why `git.worktree_remove` refused.
pub const DIRTY_WORKTREE: &str = "The worktree has uncommitted changes";

// Git actions

/// Longest commit subject or pull request title a satellite takes.
pub const MAX_SUBJECT: usize = 256;
/// Longest commit or pull request body a satellite takes (GitHub's own limit).
pub const MAX_BODY: usize = 65_536;
/// Longest pull request reference (a number or a URL).
pub const MAX_PR_REF: usize = 512;

/// What a git action does, always in this order: commit, push, open a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitAction {
    Commit,
    Push,
    /// Push, then open a pull request: a branch needs to be on the remote before one can.
    CreatePr,
    CommitPush,
    CommitPushPr,
}

impl GitAction {
    pub fn commits(self) -> bool {
        matches!(self, Self::Commit | Self::CommitPush | Self::CommitPushPr)
    }

    pub fn pushes(self) -> bool {
        !matches!(self, Self::Commit)
    }

    pub fn opens_pr(self) -> bool {
        matches!(self, Self::CreatePr | Self::CommitPushPr)
    }

    /// What a button running it says.
    pub fn label(self) -> &'static str {
        match self {
            Self::Commit => "Commit",
            Self::Push => "Push",
            Self::CreatePr => "Push & create PR",
            Self::CommitPush => "Commit & push",
            Self::CommitPushPr => "Commit, push & PR",
        }
    }
}

/// A commit's message: its subject line and an optional body.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct CommitMessage {
    pub subject: String,
    #[serde(default)]
    pub body: String,
}

/// A pull request's title and description.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct PrText {
    /// An explicit target on the push remote. Omitted to use the repository default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    pub title: String,
    #[serde(default)]
    pub body: String,
    /// Open it as a draft.
    #[serde(default)]
    pub draft: bool,
}

/// What `git.message` drafted for an action. Only the parts the action needs are filled.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GitMessage {
    pub commit: Option<CommitMessage>,
    pub pr: Option<PrText>,
    /// Why nothing was written for a part the action needs (the backend can't write text, or the
    /// model gave nothing usable), for the editor to say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unwritten: Option<String>,
}

/// What a `git.action` did.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GitActionDone {
    /// The new commit, abbreviated.
    pub commit: Option<String>,
    /// The branch on the remote it pushed to, as `origin/feat/x`.
    pub pushed: Option<String>,
    /// The pull request it opened, or found already open for the branch.
    pub pr: Option<ThreadPr>,
}

/// A pull request's state, as the forge says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrState {
    #[default]
    Open,
    Draft,
    Merged,
    Closed,
}

impl PrState {
    /// Open or draft: still changing, so worth following.
    pub fn is_open(self) -> bool {
        matches!(self, Self::Open | Self::Draft)
    }
}

/// Its checks, summed up: any failing is failing, else any still running is pending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrChecks {
    Pending,
    Passing,
    Failing,
    /// No checks reported.
    #[default]
    None,
}

/// Its review decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrReview {
    Approved,
    ChangesRequested,
    #[default]
    None,
}

/// A check in the thread inspector. Keep timestamps stable across identical syncs.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ThreadCheck {
    pub name: String,
    pub outcome: crate::pulls::CheckOutcome,
    pub started: Option<crate::Millis>,
    pub completed: Option<crate::Millis>,
}

/// The pull request a thread is linked to, as last synced: on [`crate::Thread::pr`], so the
/// sidebar shows it for every thread.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct ThreadPr {
    pub number: u64,
    pub url: String,
    pub state: PrState,
    pub checks: PrChecks,
    pub review: PrReview,
    #[serde(default)]
    pub title: String,
    /// The branch it merges from, and into.
    #[serde(default)]
    pub head: String,
    #[serde(default)]
    pub base: String,
    /// The thread's agent hears about failing checks and new reviews and comments.
    #[serde(default)]
    pub watch: bool,
    /// A small preview, since the shell carries a copy for every linked thread.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub check_rows: Vec<ThreadCheck>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more_checks: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requested: Vec<String>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Whether a machine can work with pull requests, through its forge CLI.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Forge {
    /// Not known yet.
    #[default]
    Unknown,
    /// The selected CLI is installed and signed in as `login`.
    Ready {
        login: Option<String>,
    },
    /// No `gh` on this machine.
    Missing,
    /// `gh` is installed but not signed in.
    SignedOut,
    // GitLab
    GlabMissing,
    GlabSignedOut,
    CommanderSignedOut,
}

impl Forge {
    pub fn ready(&self) -> bool {
        matches!(self, Self::Ready { .. })
    }

    /// One line on why pull requests aren't available, or `None` when they are (or it isn't
    /// known yet).
    pub fn why(&self) -> Option<&'static str> {
        match self {
            Self::Missing => {
                Some("Pull requests need the GitHub CLI. Install gh on this machine, then run gh auth login.")
            }
            Self::SignedOut => Some("Pull requests need GitHub sign-in. Run gh auth login on this machine."),
            Self::CommanderSignedOut => {
                Some("Sign in to GitHub on the construct or set github.token in Settings.")
            }
            Self::GlabMissing => Some("Install glab on this machine, then run glab auth login for GitLab."),
            Self::GlabSignedOut => Some("Sign in to GitLab with glab auth login on this machine."),
            Self::Ready { .. } | Self::Unknown => None,
        }
    }
}

/// A pull request as `git.pr_resolve` finds it, before a thread works on it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PrInfo {
    pub number: u64,
    pub url: String,
    pub title: String,
    pub state: PrState,
    pub head: String,
    pub base: String,
    pub author: Option<String>,
    /// Its description, cut to a few thousand characters.
    pub body: String,
    /// Its head branch lives in the same repository, so a push from the thread updates it.
    pub same_repo: bool,
    pub additions: u32,
    pub deletions: u32,
    pub files: u32,
}

// Push hooks (N3)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookChoice {
    Once,
    Always,
    Skip,
}

impl HookChoice {
    pub fn label(self) -> &'static str {
        match self {
            Self::Once => "Allow once",
            Self::Always => "Always allow these hooks in this project",
            Self::Skip => "Push without hooks",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HookApproval {
    pub digest: String,
    pub choice: HookChoice,
}

/// A bounded view of the outgoing history at a specific local HEAD and tracking ref.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PushPreview {
    pub source: String,
    pub destination: String,
    pub count: u32,
    pub files: u32,
    /// Newest first, at most 20 even when the branch is longer.
    pub commits: Vec<OutgoingCommit>,
    /// Identifies the source branch, HEAD, destination and local tracking tip.
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OutgoingCommit {
    pub short: String,
    pub subject: String,
    pub author: String,
    pub additions: u32,
    pub deletions: u32,
}

/// A push that needs a decision. Paths and config keys are safe to show in the Inbox.
/// Only an explicit preview asks the satellite for script or command text.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PushHooks {
    /// Existing commits only. A combined action can also create a commit after approval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<Box<PushPreview>>,
    pub destination: String,
    pub project: crate::ProjectId,
    pub thread: Option<crate::ThreadId>,
    pub names: Vec<String>,
    /// Binds one retry to the destination and the files and settings just inspected.
    pub digest: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Command;

    #[test]
    fn workspace_choices_read_as_tagged_objects() {
        let local: WorkspaceChoice = serde_json::from_str(r#"{"mode":"local"}"#).unwrap();
        assert_eq!(local, WorkspaceChoice::Local);
        let new: WorkspaceChoice = serde_json::from_str(r#"{"mode":"new_worktree"}"#).unwrap();
        assert_eq!(new, WorkspaceChoice::NewWorktree { base: None });
    }

    #[test]
    fn a_thread_create_from_before_workspaces_is_local() {
        let old = r#"{"command":"thread.create","project":"p","title":null,"model":null}"#;
        let Command::ThreadCreate { workspace, .. } = serde_json::from_str(old).unwrap() else {
            panic!("not a thread.create");
        };
        assert_eq!(workspace, WorkspaceChoice::Local);
    }

    #[test]
    fn diff_kinds_name_their_kind() {
        let line = serde_json::to_string(&DiffKind::Turn { run: "r1".into() }).unwrap();
        assert_eq!(line, r#"{"kind":"turn","run":"r1"}"#);
        let line = serde_json::to_string(&Command::GitDiff {
            thread: "t1".into(),
            diff: DiffKind::Uncommitted,
        })
        .unwrap();
        assert_eq!(
            line,
            r#"{"command":"git.diff","thread":"t1","diff":{"kind":"uncommitted"}}"#
        );
    }
}

#[cfg(test)]
mod layouts {
    use super::*;

    #[test]
    fn layouts_round_trip_and_reject_aliases_before_resolving_machine_paths() {
        let mut root: Workspace = serde_json::from_str(r#"{"path":"/w","worktree":true}"#).unwrap();
        assert!(root.repositories.is_empty());
        let owner = crate::ProjectId::from("shop");
        let mut layout = vec![
            Repository {
                project: owner.clone(),
                folder: "apps/shop".into(),
            },
            Repository {
                project: "inventory".into(),
                folder: "apps/stock".into(),
            },
        ];
        check_layout(&owner, &layout).unwrap();
        root.repositories.clone_from(&layout);
        let copy: Workspace = serde_json::from_slice(&serde_json::to_vec(&root).unwrap()).unwrap();
        assert_eq!(root, copy);
        assert!(check_layout(&layout[1].project, &layout).is_err());
        for folder in [
            "apps",
            "apps/Shop",
            "APPS/shop/db",
            "../db",
            ".git/db",
            "/db",
            "a//b",
            "a/./b",
            r"a\b",
            "C:/db",
        ] {
            layout[1].folder = folder.into();
            assert!(check_layout(&owner, &layout).is_err(), "{folder}");
        }
        layout[1].folder = "stock".into();
        layout[1].project = owner.clone();
        assert!(check_layout(&owner, &layout).is_err());
    }
}
