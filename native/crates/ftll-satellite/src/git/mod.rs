//! Source control: git status, branches, per-thread worktrees, checkpoints and diffs.
//!
//! Everything runs the `git` CLI ([`run`]) rather than a library: worktree management, rename
//! detection, porcelain status with ahead and behind, and the user's own config (hooks, helpers,
//! `safe.directory`) all behave exactly as in the user's terminal, and git's own locks keep it
//! safe beside an agent running git in the same checkout.
//!
//! - [`run`]: one `git` process with a deadline and an output cap.
//! - [`parse`]: what git prints, read.
//! - [`workspace`]: where a thread works, confined to its project; worktrees for new threads.
//! - [`ops`]: status, branches, worktrees, diffs and commits.
//! - [`checkpoint`]: a tree of the workspace as each turn ends, for turn diffs.
//! - [`watch`]: status pushed to thread subscriptions when the checkout changes.
//! - [`actions`]: commit, push and open a pull request, with drafted messages.
//! - [`forge`]: pull requests through `gh` and `glab`, behind a small trait.
//! - [`pr`]: a thread's pull request: linking, sync and watch.
//! - [`pull`]: pulling, starting a repository, and keeping a default branch up to date.
//! - [`restore`]: a thread's files put back as they were before a turn.

pub mod actions;
pub(crate) mod autopilot;
pub mod checkpoint;
mod create;
pub mod forge;
mod gitlab;
pub(crate) mod group;
pub mod ops;
pub mod parse;
pub mod pr;
mod preview;
mod publish;
mod selection;
mod upstream;
// Pull requests (N3)
pub mod review;
// Issues (N3)
pub mod issues;
// Cleanup (N3)
pub mod cleanup;
// Push hooks (N3)
pub(crate) mod hooks;
// Projects and scripts
pub mod pull;
pub mod restore;
pub(crate) mod retire;
pub mod run;
pub mod watch;
pub mod workspace;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use ftll_backend::Backend;
use ftll_protocol::{Command, ErrorCode, Reply, RpcError};

use crate::orchestrator::Orchestrator;
use crate::store::Outcome;
pub use run::GitError;
pub use workspace::Target;

/// The default prefix of a new worktree's branch.
pub const BRANCH_PREFIX: &str = "ftll/";
/// Diff blobs this satellite keeps at most; older ones are deleted as new ones are written.
const DIFF_BLOBS: usize = 16;

/// What the satellite keeps for git: where worktrees and blobs go, per-repository locks, the
/// status watchers.
pub struct Git {
    config: Mutex<Config>,
    /// Root of FTLL's copies and the link that supplies them.
    managed: Mutex<Option<(PathBuf, crate::mcp::UplinkSlot)>>,
    /// One per repository (by its common git folder): changes to it run one at a time and
    /// re-check state under the lock.
    locks: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
    /// Diff blobs this satellite wrote, oldest first.
    blobs: Mutex<VecDeque<PathBuf>>,
    pub(crate) watch: watch::Hub,
    // Git actions
    pub prs: pr::Prs,
    gitlab: gitlab::GitLab,
    // Projects and scripts
    /// Default branches were brought up to date once since this satellite started.
    pub(crate) auto_pulled: std::sync::atomic::AtomicBool,
    // Cleanup (N3)
    /// A test seam (feature `test-seams`, never in a build people run): cleanup stops right after
    /// recording a thread parked, as a satellite killed before the removal would.
    #[cfg(feature = "test-seams")]
    pub halt_after_park: std::sync::atomic::AtomicBool,
    /// Simulate a stop after publishing a grouped restore and before confirming it.
    #[cfg(feature = "test-seams")]
    pub halt_after_exchange: std::sync::atomic::AtomicBool,
}

#[derive(Clone, Debug)]
pub struct Config {
    /// Where new worktrees go, one folder per project. `None` refuses new worktrees.
    pub worktrees: Option<PathBuf>,
    /// The start of every new worktree's branch name.
    pub prefix: String,
    /// The satellite's blob folder, for diffs too large for a reply. `None` sends them inline,
    /// leaving out files that don't fit.
    pub blobs: Option<PathBuf>,
    // Settings and providers
    /// Projects whose settings name a prefix of their own.
    pub prefixes: std::collections::BTreeMap<ftll_protocol::ProjectId, String>,
}

impl Config {
    // Settings and providers
    /// The branch prefix for new worktrees of `project`.
    pub fn prefix_for(&self, project: &ftll_protocol::ProjectId) -> &str {
        self.prefixes.get(project).unwrap_or(&self.prefix)
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            worktrees: None,
            prefix: BRANCH_PREFIX.to_owned(),
            blobs: None,
            prefixes: std::collections::BTreeMap::new(),
        }
    }
}

impl Default for Git {
    fn default() -> Self {
        Self {
            config: Mutex::new(Config::default()),
            managed: Mutex::default(),
            locks: Mutex::default(),
            blobs: Mutex::default(),
            watch: watch::Hub::default(),
            prs: pr::Prs::default(),
            gitlab: gitlab::GitLab::default(),
            auto_pulled: std::sync::atomic::AtomicBool::new(false),
            #[cfg(feature = "test-seams")]
            halt_after_park: std::sync::atomic::AtomicBool::new(false),
            #[cfg(feature = "test-seams")]
            halt_after_exchange: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Git {
    pub(crate) fn manage(&self, dir: PathBuf, link: crate::mcp::UplinkSlot) {
        *lock(&self.managed) = Some((dir, link));
    }

    pub(crate) fn relink(&self, slot: crate::mcp::UplinkSlot) {
        if let Some((_, link)) = lock(&self.managed).as_mut() {
            *link = slot;
        }
    }

    #[cfg(feature = "test-seams")]
    pub fn watched_folders(&self) -> usize {
        self.watch.watched()
    }

    pub fn configure(&self, config: Config) {
        *lock(&self.config) = config;
    }

    pub fn config(&self) -> Config {
        lock(&self.config).clone()
    }

    // Git actions
    /// Only a scripted fixture can supply a local GitHub CLI.
    #[cfg(feature = "test-seams")]
    pub fn forge(&self) -> Arc<dyn forge::Forge> {
        self.prs.forge()
    }

    async fn local_forge(&self, dir: &Path) -> Result<Arc<dyn forge::Forge>, RpcError> {
        let forge = match self.gitlab.for_repo(dir).await {
            Some(forge) => forge,
            #[cfg(feature = "test-seams")]
            None => self.forge(),
            #[cfg(not(feature = "test-seams"))]
            None => {
                return Err(RpcError::new(
                    ErrorCode::Unsupported,
                    "Open a project with a GitHub or GitLab origin to see issues and pull requests.",
                ));
            }
        };
        Ok(forge)
    }

    /// Uses `forge` for pull requests, read on `timing`.
    #[cfg(feature = "test-seams")]
    pub fn configure_forge(&self, forge: Arc<dyn forge::Forge>, timing: pr::Timing) {
        self.prs.configure(forge, timing);
    }

    /// The lock for the repository whose common git folder is `common`.
    pub(crate) fn repo_lock(&self, common: &Path) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = lock(&self.locks);
        locks.retain(|_, l| Arc::strong_count(l) > 1);
        locks.entry(common.to_owned()).or_default().clone()
    }

    /// Notes a diff blob this satellite wrote, and returns the ones to delete now.
    pub(crate) fn wrote_blob(&self, path: PathBuf) -> Vec<PathBuf> {
        let mut blobs = lock(&self.blobs);
        blobs.retain(|p| p != &path);
        blobs.push_back(path);
        let over = blobs.len().saturating_sub(DIFF_BLOBS);
        blobs.drain(..over).collect()
    }
}

/// Read-only commands: no receipt is stored (a diff can be large) and a repeat runs again.
pub fn is_read(command: &Command) -> bool {
    matches!(
        command,
        Command::GitRefresh { .. }
            | Command::GitRefs { .. }
            | Command::GitWorktrees { .. }
            | Command::GitDiff { .. }
            | Command::GitCommits { .. }
            | Command::GitPushPreview { .. }
            // Git actions
            | Command::GitForge { .. }
            | Command::GitPrRefresh { .. }
            | Command::GitPrResolve { .. }
    ) || matches!(command, Command::Pulls(pulls) if !pulls.changes())
        // Issues (N3)
        || matches!(command, Command::Issues(issues) if !issues.changes())
}

pub(crate) fn git_error(error: GitError) -> RpcError {
    match error {
        GitError::Failed { stderr, .. } => RpcError::new(ErrorCode::Conflict, first_line(&stderr)),
        GitError::TooLarge(_) => RpcError::new(ErrorCode::Conflict, "This is too large to show"),
        other => RpcError::new(ErrorCode::Internal, other.to_string()),
    }
}

/// Git's message without its prefix and hints.
pub(crate) fn first_line(stderr: &str) -> String {
    let line = stderr
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("hint:"))
        .unwrap_or("git failed");
    line.strip_prefix("fatal: ")
        .or_else(|| line.strip_prefix("error: "))
        .unwrap_or(line)
        .to_owned()
}

pub(crate) fn conflict(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::Conflict, message)
}

pub(crate) fn bad(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, message)
}

impl<B: Backend> Orchestrator<B> {
    /// Runs a `git.*` command.
    pub(crate) async fn git_command(&self, request: ftll_protocol::RequestId, command: Command) -> Outcome {
        match command {
            Command::GitRefresh { thread } => {
                self.git_set(&thread).await?.refresh(&self.git);
                Ok(Reply::Accepted)
            }
            Command::GitRefs { thread, query, limit } => {
                let target = self.git_target(&thread).await?;
                let (refs, truncated) = ops::refs(&target, query.as_deref(), limit).await?;
                Ok(Reply::GitRefs { refs, truncated })
            }
            Command::GitBranchCreate {
                thread,
                name,
                from,
                stay,
            } => {
                let target = self.git_target(&thread).await?;
                let repo = self.git.repo_lock(&target.common);
                let _held = repo.lock().await;
                self.git_checkout_free(&target).await?;
                let done = ops::create_branch(&target, &name, from.as_deref(), stay).await;
                self.git.watch.refresh(&target.dir);
                done.map(|()| Reply::Accepted)
            }
            Command::GitSwitch { thread, branch } => {
                let target = self.git_target(&thread).await?;
                let repo = self.git.repo_lock(&target.common);
                let _held = repo.lock().await;
                self.git_checkout_free(&target).await?;
                let done = ops::switch(&target, &branch).await;
                self.git.watch.refresh(&target.dir);
                done.map(|()| Reply::Accepted)
            }
            Command::GitWorktrees {
                project,
                thread,
                machine,
            } => {
                if machine.is_some() && thread.is_some() {
                    return Err(RpcError::new(
                        ErrorCode::BadRequest,
                        "Choose a machine or a thread for worktrees.",
                    ));
                }
                let project = self
                    .read(move |store| {
                        if let Some(id) = thread
                            && store.thread(&id)?.is_none_or(|t| t.project != project)
                        {
                            return Ok(None);
                        }
                        store.project(&project)
                    })
                    .await
                    .map_err(crate::orchestrator::internal)?
                    .ok_or_else(|| crate::orchestrator::not_found("that project"))?;
                let root = self.git.config().worktrees;
                Ok(Reply::Worktrees {
                    worktrees: workspace::list(&project, root.as_deref()).await?,
                })
            }
            Command::GitWorktreeRemove { thread, force } => self.git_remove_worktree(thread, force).await,
            Command::GitDiff { thread, diff: kind } => {
                let set = self.git_set(&thread).await?;
                let diff = ops::diff(self, &set, kind).await?;
                Ok(Reply::Diff { diff: Box::new(diff) })
            }
            Command::GitPushPreview { thread } => {
                let target = self.git_target(&thread).await?;
                let repo = self.git.repo_lock(&target.common);
                let _held = repo.lock().await;
                let status = ops::status(&target.dir, target.worktree).await;
                let range = preview::Range::read(&target.dir, &status).await?;
                Ok(Reply::GitPushPreview {
                    preview: Box::new(range.preview(&target.dir).await?),
                })
            }
            Command::GitCommits { thread, limit } => {
                let target = self.git_target(&thread).await?;
                Ok(Reply::Commits {
                    commits: ops::commits(&target, limit).await?,
                })
            }
            // Git actions
            Command::GitMessage { thread, action } => self.git_message(thread, action).await,
            Command::GitAction {
                thread,
                action,
                commit,
                pr,
                paths,
                reviewed,
                approved_hooks,
            } => {
                self.git_action(
                    request,
                    thread,
                    action,
                    commit,
                    pr,
                    actions::Review {
                        paths,
                        reviewed,
                        approved_hooks,
                    },
                )
                .await
            }
            Command::GitForge { thread } => {
                let target = self.git_target(&thread).await?;
                let forge = match self.managed_push(&target, request, false).await? {
                    Some(managed) => managed.forge().await?,
                    None => match self.git.local_forge(&target.dir).await {
                        Ok(forge) => forge.status().await,
                        Err(_) => ftll_protocol::git::Forge::Unknown,
                    },
                };
                Ok(Reply::Forge { forge })
            }
            command @ (Command::GitPrLink { .. }
            | Command::GitPrUnlink { .. }
            | Command::GitPrWatch { .. }
            | Command::GitPrRefresh { .. }
            | Command::GitPrResolve { .. }) => self.pr_command(command).await,
            _ => Err(RpcError::new(ErrorCode::Internal, "not a git command")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_keep_gits_reason_without_its_prefix_or_hints() {
        assert_eq!(
            first_line("hint: try this\nfatal: invalid reference: nope\n"),
            "invalid reference: nope"
        );
        assert_eq!(first_line(""), "git failed");
    }

    #[test]
    fn only_the_newest_diff_blobs_are_kept() {
        let git = Git::default();
        let mut deleted = Vec::new();
        for n in 0..DIFF_BLOBS + 3 {
            deleted.extend(git.wrote_blob(PathBuf::from(format!("/b/{n}"))));
        }
        assert_eq!(deleted, [PathBuf::from("/b/0"), "/b/1".into(), "/b/2".into()]);
        // Writing one already kept moves it to the back instead of keeping it twice.
        assert!(git.wrote_blob(PathBuf::from("/b/3")).is_empty());
    }
}
