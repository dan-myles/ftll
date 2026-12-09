//! Source control on a satellite: where a thread works, its git status, branches, worktrees and
//! diffs.
//!
//! Git runs on the satellite, never in an app. A thread works in its project's folder (`Local`) or
//! in a worktree of the project. Its status arrives on the thread's own subscription as
//! [`crate::StreamItem::Git`], whenever the satellite sees the checkout change; everything else is
//! asked for with a `git.*` command. Large diffs travel as blobs on a lane ([`crate::lane`]).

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

/// Where a thread works, fixed when it is made.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Workspace {
    /// Absolute path on the satellite's machine, symlinks resolved.
    pub path: String,
    /// A worktree of the project, not its own folder.
    pub worktree: bool,
}

/// Where `thread.create` should put a new thread.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum WorkspaceChoice {
    /// The project's own folder.
    #[default]
    Local,
    /// A new worktree on a new branch, `<prefix><slug of the title>`, made from `base` (the
    /// project's current branch when `None`).
    NewWorktree {
        #[serde(default)]
        base: Option<String>,
    },
    /// A worktree the project already has, by its path.
    Worktree { path: String },
}

/// A workspace's git state, as `git status` reports it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GitStatus {
    /// The folder the thread works in.
    pub workspace: String,
    pub worktree: bool,
    /// `false` when the folder is not in a git repository; everything below is then empty.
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
    /// The tip's commit time.
    pub at: Millis,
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

/// Why `git.worktree_remove` refused.
pub const DIRTY_WORKTREE: &str = "The worktree has uncommitted changes";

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
