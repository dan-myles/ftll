//! Where a thread works: its project's folder, or a worktree of the project.
//!
//! Every git command names a thread, never a path. The satellite resolves the thread's folder,
//! resolves symlinks, and checks it is still the folder it recorded and still a worktree of the
//! project's repository before git runs in it. New worktrees go under the satellite's data
//! folder, `<data>/worktrees/<project>/<branch>`, on a new branch `<prefix><slug of the title>`.

use std::path::{Path, PathBuf};

use ftll_backend::Backend;
use ftll_protocol::git::{DIRTY_WORKTREE, Workspace, WorkspaceChoice, WorktreeInfo};
use ftll_protocol::{ErrorCode, Project, Reply, RequestId, RpcError, Thread, ThreadId, ThreadStatus};

use super::run::{self, git};
use super::{conflict, git_error, parse};
use crate::orchestrator::{Orchestrator, internal, not_found};
use crate::store::Outcome;

/// A thread's workspace, resolved and checked.
#[derive(Debug, Clone)]
pub struct Target {
    pub thread: ThreadId,
    pub project: ftll_protocol::ProjectId,
    /// The folder git runs in, symlinks resolved.
    pub dir: PathBuf,
    pub worktree: bool,
    /// The repository's common git folder: one per repository, shared by its worktrees. `None`
    /// when the folder isn't in a repository.
    pub common: PathBuf,
    pub repo: bool,
}

impl Target {
    pub fn workspace(&self) -> String {
        self.dir.to_string_lossy().into_owned()
    }
}

async fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    tokio::fs::canonicalize(path).await
}

/// The repository's common git folder for `dir`, or `None` outside a repository.
pub(crate) async fn common_dir(dir: &Path) -> Result<Option<PathBuf>, RpcError> {
    match git(dir, ["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
        .await
    {
        Ok(out) => {
            let path = PathBuf::from(out.trim_end_matches('\n'));
            Ok(Some(canonical(&path).await.unwrap_or(path)))
        }
        Err(run::GitError::Failed { .. }) => Ok(None),
        Err(error) => Err(git_error(error)),
    }
}

/// Resolves where `thread` (in `project`) works, and checks it.
pub async fn resolve(thread: &Thread, project: &Project) -> Result<Target, RpcError> {
    let gone = |path: &str| RpcError::new(ErrorCode::NotFound, format!("The folder {path} is gone"));
    let root = canonical(Path::new(&project.path))
        .await
        .map_err(|_| gone(&project.path))?;
    let project_common = common_dir(&root).await?;
    let Some(workspace) = &thread.workspace else {
        return Ok(Target {
            thread: thread.id.clone(),
            project: project.id.clone(),
            repo: project_common.is_some(),
            common: project_common.unwrap_or_else(|| root.clone()),
            dir: root,
            worktree: false,
        });
    };
    if !workspace.repositories.is_empty() {
        return Err(RpcError::bad_request(
            "This action needs one repository. Use Git in the member folder.",
        ));
    }
    // Cleanup (N3)
    if let Some(branch) = &workspace.parked {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!(
                "This archived thread's worktree was cleaned up; its branch {branch} is kept. Unarchive the thread or give it work to bring it back."
            ),
        ));
    }
    let dir = canonical(Path::new(&workspace.path))
        .await
        .map_err(|_| gone(&workspace.path))?;
    // A symlink swapped in since the thread was made would point git somewhere else.
    if dir != Path::new(&workspace.path) {
        return Err(RpcError::bad_request(format!(
            "{} no longer resolves to itself; FTLL won't run git there",
            workspace.path
        )));
    }
    let common = common_dir(&dir).await?;
    match (&common, &project_common) {
        (Some(a), Some(b)) if a == b => {}
        _ => {
            return Err(RpcError::bad_request(format!(
                "{} is no longer a worktree of {}",
                workspace.path, project.name
            )));
        }
    }
    Ok(Target {
        thread: thread.id.clone(),
        project: project.id.clone(),
        dir,
        worktree: true,
        common: common.unwrap_or_default(),
        repo: true,
    })
}

/// A branch-name-safe slug: lowercase letters, digits and dashes, at most 40 characters.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= 40 {
            break;
        }
    }
    out.trim_matches('-').to_owned()
}

/// A short stable tag for `request`, so a retried `thread.create` names the same worktree.
fn tag(request: &RequestId) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    request.as_str().hash(&mut h);
    format!("{:08x}", h.finish() as u32)
}

/// Refuses a branch or ref name git wouldn't take, or that could read as an option.
pub(crate) async fn check_branch(dir: &Path, name: &str) -> Result<(), RpcError> {
    if name.is_empty() || name.starts_with('-') || name.len() > 200 {
        return Err(RpcError::bad_request(format!("“{name}” is not a branch name")));
    }
    git(dir, ["check-ref-format", "--branch", name])
        .output()
        .await
        .map(|_| ())
        .map_err(|_| RpcError::bad_request(format!("“{name}” is not a branch name")))
}

async fn has_ref(dir: &Path, full: &str) -> bool {
    git(dir, ["rev-parse", "--verify", "--quiet", full])
        .output()
        .await
        .is_ok()
}

/// A new thread's workspace, with its repository locked until the thread is recorded, so a
/// worktree being reused can't be removed in between.
pub struct Prepared {
    pub workspace: Option<Workspace>,
    // Git actions
    /// The pull request a thread made for one starts linked to.
    pub pr: Option<ftll_protocol::ThreadPr>,
    pub(super) _held: Vec<tokio::sync::OwnedMutexGuard<()>>,
}

/// Makes the workspace a new thread asks for, before its backend session starts. A retry of the
/// same request finds the worktree its first attempt made (the branch records the request) and
/// uses it, so a crash between making the worktree and recording the thread leaks nothing.
pub async fn prepare(
    request: &RequestId,
    project: &Project,
    choice: &WorkspaceChoice,
    title: Option<&str>,
    config: &super::Config,
    lock: &super::Git,
) -> Result<Prepared, RpcError> {
    if matches!(choice, WorkspaceChoice::Local) {
        return Ok(Prepared {
            workspace: None,
            pr: None,
            _held: Vec::new(),
        });
    }
    let root = canonical(Path::new(&project.path)).await.map_err(|_| {
        RpcError::new(
            ErrorCode::NotFound,
            format!("The folder {} is gone", project.path),
        )
    })?;
    let common = common_dir(&root)
        .await?
        .ok_or_else(|| RpcError::bad_request(format!("{} is not a git repository", project.name)))?;
    let held = lock.repo_lock(&common).lock_owned().await;
    let mut pr = None;
    let workspace = match choice {
        WorkspaceChoice::Local => None,
        WorkspaceChoice::Repositories { .. } => {
            return Err(RpcError::bad_request(
                "Use the project layout to create grouped worktrees",
            ));
        }
        WorkspaceChoice::Worktree { path } => {
            let wanted = canonical(Path::new(path))
                .await
                .map_err(|_| RpcError::new(ErrorCode::NotFound, format!("No worktree at {path}")))?;
            let listed = list(project, config.worktrees.as_deref()).await?;
            let found = listed
                .iter()
                .find(|w| Path::new(&w.path) == wanted)
                .ok_or_else(|| {
                    RpcError::bad_request(format!("{path} is not a worktree of {}", project.name))
                })?;
            (!found.main).then(|| Workspace {
                path: wanted.to_string_lossy().into_owned(),
                worktree: true,
                parked: None,
                repositories: Vec::new(),
            })
        }
        WorkspaceChoice::NewWorktree { base } => {
            let Some(worktrees) = &config.worktrees else {
                return Err(RpcError::new(
                    ErrorCode::Unsupported,
                    "This machine has no folder for worktrees",
                ));
            };
            let base = match base {
                Some(base) => base.clone(),
                None => current_branch(&root).await?.unwrap_or_else(|| "HEAD".to_owned()),
            };
            if base.starts_with('-') || !has_ref(&root, &format!("{base}^{{commit}}")).await {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    format!("No branch or commit “{base}”"),
                ));
            }
            let stem = match title.map(slug).filter(|s| !s.is_empty()) {
                Some(s) => s,
                None => format!("thread-{}", tag(request)),
            };
            let name = Some(slug(&project.name)).filter(|s| !s.is_empty());
            let folder = worktrees.join(name.unwrap_or_else(|| "project".into()));
            let path = make(
                &root,
                &folder,
                config.prefix_for(&project.id),
                &stem,
                &base,
                request,
            )
            .await?;
            Some(Workspace {
                path: path.to_string_lossy().into_owned(),
                worktree: true,
                parked: None,
                repositories: Vec::new(),
            })
        }
        // Git actions
        WorkspaceChoice::PullRequest { number } => {
            let Some(worktrees) = &config.worktrees else {
                return Err(RpcError::new(
                    ErrorCode::Unsupported,
                    "This machine has no folder for worktrees",
                ));
            };
            let (path, linked) = pull_request(
                request,
                project,
                &root,
                worktrees,
                config.prefix_for(&project.id),
                *number,
                lock,
            )
            .await?;
            pr = Some(linked);
            Some(Workspace {
                path: path.to_string_lossy().into_owned(),
                worktree: true,
                parked: None,
                repositories: Vec::new(),
            })
        }
    };
    Ok(Prepared {
        workspace,
        pr,
        _held: vec![held],
    })
}

/// A worktree on pull request `number`'s head: GitHub keeps every pull request's head at
/// `refs/pull/<n>/head` on its repository, forks included. A head in the same repository becomes
/// the branch's upstream, so a push from the thread updates the pull request.
async fn pull_request(
    request: &RequestId,
    project: &Project,
    root: &Path,
    worktrees: &Path,
    prefix: &str,
    number: u64,
    git_state: &super::Git,
) -> Result<(PathBuf, ftll_protocol::ThreadPr), RpcError> {
    let link = git_state.upstream_link(root, root).await?;
    let detail = git_state
        .find_pr(&project.id, root, root, number.to_string())
        .await?;
    let remotes = git(root, ["remote"]).output().await.map_err(git_error)?;
    let remotes: Vec<String> = remotes
        .lines()
        .map(str::to_owned)
        .filter(|r| !r.is_empty())
        .collect();
    let remote = super::ops::push_remote(None, &remotes)
        .ok_or_else(|| conflict("This repository has no remote to fetch the pull request from"))?;
    let local = format!("refs/ftll/pr/{number}");
    if let Some(link) = &link {
        let reference = if detail.same_repo {
            ftll_protocol::repos::FetchRef::Branch(detail.head.clone())
        } else {
            ftll_protocol::repos::FetchRef::Pull(number)
        };
        let oid = super::pull::fetch_tip(link, &project.id, reference, detail.same_repo).await?;
        if detail.head_oid.as_deref() != Some(&oid) {
            return Err(conflict(
                "The pull request changed. Refresh it before checking it out.",
            ));
        }
        git(root, ["update-ref", &local, &oid])
            .output()
            .await
            .map_err(git_error)?;
        if detail.same_repo {
            git(
                root,
                [
                    "update-ref",
                    &format!("refs/remotes/origin/{}", detail.head),
                    &oid,
                ],
            )
            .output()
            .await
            .map_err(git_error)?;
        }
    } else {
        let forge = git_state.local_forge(root).await?;
        let fetch = format!("+{}:{local}", forge.head_ref(number));
        git(
            root,
            ["fetch", "--no-tags", "--quiet", remote.as_str(), fetch.as_str()],
        )
        .deadline(super::actions::SLOW)
        .output()
        .await
        .map_err(git_error)?;
    }
    let title = slug(&detail.title);
    let stem: String = format!("pr-{number}-{title}").chars().take(48).collect();
    let stem = stem.trim_end_matches('-').to_owned();
    let name = Some(slug(&project.name)).filter(|s| !s.is_empty());
    let folder = worktrees.join(name.unwrap_or_else(|| "project".into()));
    let path = make(root, &folder, prefix, &stem, &local, request).await?;
    if detail.same_repo && !detail.head.is_empty() {
        let fetched = if link.is_some() {
            true
        } else {
            let tracking = format!("+refs/heads/{0}:refs/remotes/{remote}/{0}", detail.head);
            git(
                root,
                [
                    "fetch",
                    "--no-tags",
                    "--quiet",
                    remote.as_str(),
                    tracking.as_str(),
                ],
            )
            .deadline(super::actions::SLOW)
            .output()
            .await
            .is_ok()
        };
        if fetched {
            let upstream = format!("{remote}/{}", detail.head);
            let _ = git(&path, ["branch", "--set-upstream-to", upstream.as_str()])
                .output()
                .await;
        }
    }
    Ok((path, detail.thread_pr(false)))
}

async fn current_branch(dir: &Path) -> Result<Option<String>, RpcError> {
    let out = git(
        dir,
        [
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=no",
        ],
    )
    .output()
    .await
    .map_err(git_error)?;
    Ok(parse::status(&out).branch)
}

/// Finds a free branch and folder for `stem` (or the ones `request` already made) and makes the
/// worktree.
async fn make(
    root: &Path,
    folder: &Path,
    prefix: &str,
    stem: &str,
    base: &str,
    request: &RequestId,
) -> Result<PathBuf, RpcError> {
    tokio::fs::create_dir_all(folder)
        .await
        .map_err(|e| internal_io(&e))?;
    let folder = canonical(folder).await.map_err(|e| internal_io(&e))?;
    for n in 1..=100u32 {
        let leaf = if n == 1 {
            stem.to_owned()
        } else {
            format!("{stem}-{n}")
        };
        let branch = format!("{prefix}{leaf}");
        check_branch(root, &branch).await?;
        let path = folder.join(&leaf);
        let key = format!("branch.{branch}.ftllrequest");
        let mine = git(root, ["config", "--get", &key])
            .output()
            .await
            .is_ok_and(|v| v.trim() == request.as_str());
        let branch_exists = has_ref(root, &format!("refs/heads/{branch}")).await;
        let path_exists = tokio::fs::try_exists(&path).await.unwrap_or(true);
        if mine {
            if path_exists {
                return canonical(&path).await.map_err(|e| internal_io(&e));
            }
            let path_str = path.to_string_lossy().into_owned();
            let args: Vec<&str> = if branch_exists {
                vec!["worktree", "add", &path_str, &branch]
            } else {
                vec!["worktree", "add", "-b", &branch, &path_str, base]
            };
            git(root, args)
                .deadline(run::WRITE)
                .output()
                .await
                .map_err(git_error)?;
            return canonical(&path).await.map_err(|e| internal_io(&e));
        }
        if branch_exists || path_exists {
            continue;
        }
        // Recorded first, so a retry after a crash in `worktree add` recognises its own branch.
        git(root, ["config", &key, request.as_str()])
            .output()
            .await
            .map_err(git_error)?;
        let path_str = path.to_string_lossy().into_owned();
        git(root, ["worktree", "add", "-b", &branch, &path_str, base])
            .deadline(run::WRITE)
            .output()
            .await
            .map_err(git_error)?;
        return canonical(&path).await.map_err(|e| internal_io(&e));
    }
    Err(conflict(format!(
        "No free name for a worktree like {prefix}{stem}"
    )))
}

fn internal_io(error: &std::io::Error) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

/// The project's worktrees, the project's own folder first.
pub async fn list(project: &Project, ours: Option<&Path>) -> Result<Vec<WorktreeInfo>, RpcError> {
    let root = canonical(Path::new(&project.path)).await.map_err(|_| {
        RpcError::new(
            ErrorCode::NotFound,
            format!("The folder {} is gone", project.path),
        )
    })?;
    if common_dir(&root).await?.is_none() {
        return Ok(Vec::new());
    }
    let out = git(&root, ["worktree", "list", "--porcelain", "-z"])
        .output()
        .await
        .map_err(git_error)?;
    let ours = match ours {
        Some(dir) => canonical(dir).await.ok(),
        None => None,
    };
    let mut list = parse::worktrees(&out);
    for w in &mut list {
        if let Ok(path) = canonical(Path::new(&w.path)).await {
            w.path = path.to_string_lossy().into_owned();
        }
        w.ours = ours.as_ref().is_some_and(|o| Path::new(&w.path).starts_with(o));
    }
    if let Some(ours) = ours {
        let private = ours.join(".groups");
        list.retain(|w| !Path::new(&w.path).starts_with(&private));
    }
    Ok(list)
}

/// Whether a thread in this status is working (or waiting on the user mid-run).
pub(crate) fn busy(status: ThreadStatus) -> bool {
    matches!(
        status,
        ThreadStatus::Running | ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput
    )
}

impl<B: Backend> Orchestrator<B> {
    /// The thread's workspace, resolved and checked.
    pub(crate) async fn git_target(&self, thread: &ThreadId) -> Result<Target, RpcError> {
        let id = thread.clone();
        let (thread, project) = self
            .read(move |store| -> crate::store::Result<_> {
                let Some(thread) = store.thread(&id)? else {
                    return Ok(None);
                };
                let project = store.project(&thread.project)?;
                Ok(project.map(|p| (thread, p)))
            })
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found(format!("thread {thread}")))?;
        let target = resolve(&thread, &project).await?;
        if !target.repo {
            return Err(RpcError::new(
                ErrorCode::Unsupported,
                format!("{} is not a git repository", project.name),
            ));
        }
        Ok(target)
    }

    /// Refuses while a thread works in the same checkout: switching branches under a running
    /// agent would change the files it is editing.
    pub(crate) async fn git_checkout_free(&self, target: &Target) -> Result<(), RpcError> {
        let me = target.thread.clone();
        let threads = self.read(move |store| store.threads()).await.map_err(internal)?;
        let Some(mine) = threads.iter().find(|t| t.id == me) else {
            return Err(not_found(format!("thread {me}")));
        };
        let same = |t: &Thread| match (&t.workspace, &mine.workspace) {
            (Some(a), Some(b)) => a.path == b.path,
            (None, None) => t.project == mine.project,
            _ => false,
        };
        if let Some(other) = threads.iter().find(|t| same(t) && busy(t.status)) {
            return Err(conflict(format!(
                "“{}” is still working in this checkout. Wait for it to finish, or use a worktree for a separate branch.",
                other.title
            )));
        }
        Ok(())
    }

    /// Removes the thread's worktree; see `git.worktree_remove`.
    pub(crate) async fn git_remove_worktree(&self, thread: ThreadId, force: bool) -> Outcome {
        let id = thread.clone();
        let (thread, project, others) = self
            .read(move |store| -> crate::store::Result<_> {
                let Some(thread) = store.thread(&id)? else {
                    return Ok(None);
                };
                let Some(project) = store.project(&thread.project)? else {
                    return Ok(None);
                };
                let others: Vec<Thread> = store
                    .threads()?
                    .into_iter()
                    .filter(|t| t.id != id && t.workspace.is_some() && t.workspace == thread.workspace)
                    .collect();
                Ok(Some((thread, project, others)))
            })
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found(format!("thread {thread}")))?;
        let Some(workspace) = thread.workspace.clone() else {
            return Err(RpcError::bad_request(
                "This thread works in its project's folder, not a worktree",
            ));
        };
        if let Some(other) = others.first() {
            return Err(conflict(format!("“{}” also works in this worktree", other.title)));
        }
        if !workspace.repositories.is_empty() {
            self.retire_group(&thread, &workspace, Some(force)).await?;
            return Ok(Reply::Accepted);
        }
        if busy(thread.status) {
            return Err(conflict("Stop the thread before removing its worktree"));
        }
        let root = canonical(Path::new(&project.path)).await.map_err(|_| {
            RpcError::new(
                ErrorCode::NotFound,
                format!("The folder {} is gone", project.path),
            )
        })?;
        let Some(common) = common_dir(&root).await? else {
            return Err(RpcError::bad_request(format!(
                "{} is not a git repository",
                project.name
            )));
        };
        let repo = self.git.repo_lock(&common);
        let _held = repo.lock().await;
        let path = Path::new(&workspace.path);
        if !tokio::fs::try_exists(path).await.unwrap_or(false) {
            // Already gone: forget it.
            git(&root, ["worktree", "prune"])
                .output()
                .await
                .map_err(git_error)?;
            return Ok(Reply::Accepted);
        }
        let listed = list(&project, None).await?;
        if !listed.iter().any(|w| !w.main && Path::new(&w.path) == path) {
            return Err(RpcError::bad_request(format!(
                "{} is not a worktree of {}",
                workspace.path, project.name
            )));
        }
        if !force {
            let out = git(
                path,
                ["status", "--porcelain=v2", "-z", "--untracked-files=normal"],
            )
            .output()
            .await
            .map_err(git_error)?;
            let s = parse::status(&out);
            if s.tracked_changes() + s.untracked > 0 {
                return Err(conflict(DIRTY_WORKTREE));
            }
        }
        let mut args = vec!["worktree", "remove"];
        if force {
            args.push("--force");
        }
        args.extend(["--", workspace.path.as_str()]);
        git(&root, args)
            .deadline(run::WRITE)
            .output()
            .await
            .map_err(git_error)?;
        Ok(Reply::Accepted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_branch_safe() {
        assert_eq!(
            slug("Fix the Outbox: answers reach the captain!"),
            "fix-the-outbox-answers-reach-the-captain"
        );
        assert_eq!(slug("  --Ünïcode ok  "), "n-code-ok");
        assert_eq!(slug("???"), "");
    }

    #[test]
    fn a_request_tags_the_same_every_time() {
        let a = tag(&"req_1".into());
        assert_eq!(a, tag(&"req_1".into()));
        assert_ne!(a, tag(&"req_2".into()));
        assert_eq!(a.len(), 8);
    }
}
