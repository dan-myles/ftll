//! One thread, one root and one or more Git worktrees. Keep layout order for
//! checkpoint identity and patch paths. Acquire locks in common-directory order.
use super::run;
use super::workspace::{Prepared, check_branch};
use ftll_protocol::{RequestId, git::WorkspaceChoice};
use sha2::{Digest, Sha256};
use tokio::fs;

use std::path::{Path, PathBuf};

use ftll_backend::Backend;
use ftll_protocol::git::{Repository, Workspace, check_layout};
use ftll_protocol::{ErrorCode, Project, ProjectId, RpcError, ThreadId};
use tokio::sync::OwnedMutexGuard;

use super::run::git;
use super::workspace::{Target, common_dir};
use super::{Git, conflict, git_error};
use crate::orchestrator::{Orchestrator, internal, not_found};

pub(crate) struct Set {
    pub root: PathBuf,
    pub members: Vec<Target>,
}

impl Set {
    pub fn folder<'a>(&self, member: &'a Target) -> &'a str {
        // The empty prefix denotes an ordinary single checkout.
        member
            .dir
            .strip_prefix(&self.root)
            .expect("member under root")
            .to_str()
            .expect("workspace path")
    }

    pub async fn lock(&self, state: &Git) -> Vec<OwnedMutexGuard<()>> {
        lock_all(state, self.members.iter().map(|m| m.common.as_path())).await
    }

    pub fn refresh(&self, state: &Git) {
        for member in &self.members {
            state.watch.refresh(&member.dir);
        }
    }

    /// Single-checkout rows keep their original object ID. Include the layout
    /// in a grouped row so neither a reorder nor an unrelated tree can match.
    pub fn encode(&self, trees: &[String]) -> Result<String, RpcError> {
        if trees.len() != self.members.len() || trees.is_empty() {
            return Err(RpcError::bad_request("Incomplete checkpoint"));
        }
        if trees.len() == 1 {
            return Ok(trees[0].clone());
        }
        let parts: Vec<_> = self
            .members
            .iter()
            .zip(trees)
            .map(|(member, tree)| (&member.project, self.folder(member), tree))
            .collect();
        serde_json::to_string(&parts).map_err(|e| RpcError::bad_request(e.to_string()))
    }

    pub fn decode(&self, value: &str) -> Result<Vec<String>, RpcError> {
        let invalid = || conflict("This checkpoint does not match the thread's repositories");
        let trees = if self.members.len() == 1 {
            vec![value.to_owned()]
        } else {
            let parts: Vec<(ProjectId, String, String)> =
                serde_json::from_str(value).map_err(|_| invalid())?;
            if parts.len() != self.members.len()
                || parts
                    .iter()
                    .zip(&self.members)
                    .any(|((id, path, _), m)| id != &m.project || path != self.folder(m))
            {
                return Err(invalid());
            }
            parts.into_iter().map(|(_, _, tree)| tree).collect()
        };
        if trees
            .iter()
            .any(|t| !matches!(t.len(), 40 | 64) || !t.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(invalid());
        }
        Ok(trees)
    }

    pub async fn capture(&self) -> Result<String, RpcError> {
        let mut trees = Vec::new();
        for member in &self.members {
            trees.push(super::checkpoint::capture(&member.dir).await?);
        }
        self.encode(&trees)
    }

    pub async fn pin(&self, name: &str, value: &str) -> Result<(), RpcError> {
        for (member, tree) in self.members.iter().zip(self.decode(value)?) {
            git(&member.dir, ["update-ref", name, &tree])
                .output()
                .await
                .map_err(git_error)?;
        }
        Ok(())
    }
}

pub(crate) async fn lock_all<'a>(
    state: &Git,
    dirs: impl Iterator<Item = &'a Path>,
) -> Vec<OwnedMutexGuard<()>> {
    let mut sorted: Vec<_> = dirs.collect();
    sorted.sort_unstable();
    sorted.dedup();
    let mut held = Vec::new();
    for dir in sorted {
        held.push(state.repo_lock(dir).lock_owned().await);
    }
    held
}

pub(crate) async fn verify(dir: &Path, common: &Path) -> Result<(), RpcError> {
    let wrong = || conflict(format!("{} is no longer the expected worktree", dir.display()));
    if tokio::fs::canonicalize(dir).await.map_err(|_| wrong())? != dir
        || !tokio::fs::symlink_metadata(dir.join(".git"))
            .await
            .is_ok_and(|m| m.is_file())
        || common_dir(dir).await?.as_deref() != Some(common)
    {
        return Err(wrong());
    }
    let own = git(dir, ["rev-parse", "--absolute-git-dir"])
        .output()
        .await
        .map_err(git_error)?;
    let own = Path::new(own.trim_end_matches('\n'));
    // A copied .git file must not give another worktree ownership of this path.
    if own.parent() != Some(common.join("worktrees").as_path())
        || tokio::fs::canonicalize(own).await.map_err(|_| wrong())? != own
    {
        return Err(wrong());
    }
    let back = tokio::fs::read_to_string(own.join("gitdir"))
        .await
        .map_err(|_| wrong())?;
    if tokio::fs::canonicalize(own.join(back.trim_end_matches('\n')))
        .await
        .map_err(|_| wrong())?
        != dir.join(".git")
    {
        return Err(wrong());
    }
    Ok(())
}

impl<B: Backend> Orchestrator<B> {
    pub(crate) async fn projects_for(
        &self,
        owner: &ProjectId,
        layout: &[Repository],
    ) -> Result<Vec<Project>, RpcError> {
        check_layout(owner, layout).map_err(RpcError::bad_request)?;
        let ids: Vec<_> = layout.iter().map(|r| r.project.clone()).collect();
        self.read(move |store| {
            ids.into_iter()
                .map(|id| {
                    store
                        .project(&id)
                        .map_err(internal)?
                        .ok_or_else(|| not_found(format!("checkout for project {id} on this machine")))
                })
                .collect()
        })
        .await
    }

    pub(crate) async fn git_set(&self, thread: &ThreadId) -> Result<Set, RpcError> {
        let id = thread.clone();
        let found = self
            .read(move |store| store.thread(&id))
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found(format!("thread {thread}")))?;
        if let Some(ws) = found.workspace.as_deref().filter(|w| !w.repositories.is_empty()) {
            return self.group_targets(thread, &found.project, ws).await;
        }
        let target = self.git_target(thread).await?;
        Ok(Set {
            root: target.dir.clone(),
            members: vec![target],
        })
    }

    pub(crate) async fn group_targets(
        &self,
        thread: &ThreadId,
        owner: &ProjectId,
        ws: &Workspace,
    ) -> Result<Set, RpcError> {
        if ws.parked.is_some() {
            return Err(RpcError::new(
                ErrorCode::NotFound,
                "Unarchive this thread to reopen its worktrees",
            ));
        }
        let projects = self.projects_for(owner, &ws.repositories).await?;
        let root = PathBuf::from(&ws.path);
        if root.parent() != Some(group_home(&self.git).await?.as_path()) {
            return Err(RpcError::bad_request("The thread is outside the worktree folder"));
        }
        let mut members = Vec::new();
        for (project, layout) in projects.into_iter().zip(&ws.repositories) {
            let common = common_dir(Path::new(&project.path)).await?.ok_or_else(|| {
                RpcError::bad_request(format!("{} is no longer a repository", project.name))
            })?;
            if members.iter().any(|m: &Target| m.common == common) {
                return Err(conflict("Two projects now refer to the same repository"));
            }
            let dir = root.join(&layout.folder);
            verify(&dir, &common).await?;
            members.push(Target {
                thread: thread.clone(),
                project: project.id,
                dir,
                worktree: true,
                common,
                repo: true,
            });
        }
        Ok(Set { root, members })
    }
}

fn io(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, e.to_string())
}

/// Create only normal directories under a canonical, FTLL-owned parent. A
/// previous attempt may have left a prefix, but never follow a replacement link.
pub(crate) async fn directories(root: &Path, relative: &Path) -> Result<PathBuf, RpcError> {
    let mut dir = root.to_owned();
    for component in relative.components() {
        let std::path::Component::Normal(part) = component else {
            return Err(RpcError::bad_request("A worktree folder must be relative"));
        };
        dir.push(part);
        match fs::create_dir(&dir).await {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(io(e)),
        }
        if fs::canonicalize(&dir).await.map_err(io)? != dir
            || !fs::symlink_metadata(&dir).await.map_err(io)?.is_dir()
        {
            return Err(conflict("A worktree folder was replaced"));
        }
    }
    Ok(dir)
}

pub(crate) fn root_tag(request: &RequestId, importing: bool) -> String {
    let mut hash = Sha256::new();
    if importing {
        hash.update(b"import\0");
    }
    hash.update(request.as_str().as_bytes());
    format!("{:x}", hash.finalize())
}

pub(crate) async fn group_home(state: &Git) -> Result<PathBuf, RpcError> {
    let parent = state
        .config()
        .worktrees
        .ok_or_else(|| RpcError::bad_request("This machine has no folder for worktrees"))?;
    fs::create_dir_all(&parent).await.map_err(io)?;
    directories(&fs::canonicalize(parent).await.map_err(io)?, Path::new(".groups")).await
}

impl<B: Backend> Orchestrator<B> {
    pub(crate) async fn prepare_group(
        &self,
        owner: &Project,
        request: &RequestId,
        choice: &WorkspaceChoice,
        layout: Vec<Repository>,
        imported: Option<&[String]>,
    ) -> Result<Prepared, RpcError> {
        if !matches!(
            choice,
            WorkspaceChoice::Local | WorkspaceChoice::NewWorktree { base: None }
        ) {
            return Err(RpcError::bad_request(
                "A grouped thread starts from each project's current commit. Open one repository to choose a branch, worktree or pull request.",
            ));
        }
        let projects = self.projects_for(&owner.id, &layout).await?;
        let mut commons = Vec::new();
        for project in &projects {
            let dir = Path::new(&project.path);
            let top = git(dir, ["rev-parse", "--show-toplevel"])
                .output()
                .await
                .map_err(git_error)?;
            let common = common_dir(dir)
                .await?
                .ok_or_else(|| RpcError::bad_request("A member is not a Git checkout"))?;
            if Path::new(top.trim_end_matches('\n')) != dir || commons.contains(&common) {
                return Err(RpcError::bad_request("Choose distinct Git repository roots"));
            }
            commons.push(common);
        }
        let held = lock_all(&self.git, commons.iter().map(PathBuf::as_path)).await;
        let tag = root_tag(request, imported.is_some());
        let branch = format!("{}group-{}", self.git.config().prefix_for(&owner.id), &tag[..16]);
        let home = group_home(&self.git).await?;
        let root = home.join(&tag);
        let mut heads = Vec::new();
        for project in &projects {
            let dir = Path::new(&project.path);
            check_branch(dir, &branch).await?;
            let head = git(dir, ["rev-parse", "--verify", "HEAD^{commit}"])
                .output()
                .await
                .map_err(git_error)?;
            heads.push(head.trim().to_owned());
        }
        if let Some(imported) = imported {
            if imported.len() != heads.len() {
                return Err(RpcError::bad_request("Incomplete imported heads"));
            }
            heads.clone_from_slice(imported);
        }
        // Write the complete intent before the first worktree. A retry cannot
        // adopt another request's branch or silently change its layout or bases.
        let intent = home.join(format!("{tag}.json"));
        let bases = match fs::read(&intent).await {
            Ok(bytes) => {
                let (saved, name, bases): (Vec<Repository>, String, Vec<String>) =
                    serde_json::from_slice(&bytes).map_err(io)?;
                if imported.is_some_and(|ids| ids != bases)
                    || saved != layout
                    || name != branch
                    || bases.len() != layout.len()
                    || bases
                        .iter()
                        .any(|s| !matches!(s.len(), 40 | 64) || !s.bytes().all(|c| c.is_ascii_hexdigit()))
                {
                    return Err(conflict("This request already prepared a different layout"));
                }
                bases
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if fs::try_exists(&root).await.map_err(io)? {
                    return Err(conflict("The thread's worktree folder already exists"));
                }
                for project in &projects {
                    if git(
                        Path::new(&project.path),
                        ["show-ref", "--verify", "--quiet", &format!("refs/heads/{branch}")],
                    )
                    .output()
                    .await
                    .is_ok()
                    {
                        return Err(conflict("The thread's worktree branch already exists"));
                    }
                }
                let tmp = home.join(format!("{}.tmp", uuid::Uuid::new_v4()));
                fs::write(&tmp, serde_json::to_vec(&(&layout, &branch, &heads)).map_err(io)?)
                    .await
                    .map_err(io)?;
                let linked = fs::hard_link(&tmp, &intent).await;
                let _ = fs::remove_file(tmp).await;
                linked.map_err(io)?;
                heads
            }
            Err(e) => return Err(io(e)),
        };
        directories(&home, Path::new(&tag)).await?;
        for (i, member) in layout.iter().enumerate() {
            let dir = Path::new(&projects[i].path);
            let path = root.join(&member.folder);
            if !fs::try_exists(&path).await.map_err(io)? {
                if let Some(parent) = Path::new(&member.folder).parent() {
                    directories(&root, parent).await?;
                }
                let path = path
                    .to_str()
                    .ok_or_else(|| RpcError::bad_request("Worktree folder must be UTF-8"))?;
                let existing = git(dir, ["rev-parse", "--verify", &format!("refs/heads/{branch}")])
                    .output()
                    .await;
                let args = if let Ok(existing) = existing {
                    if existing.trim() != bases[i] {
                        return Err(conflict("A worktree branch changed during creation"));
                    }
                    vec!["worktree", "add", "--", path, &branch]
                } else {
                    vec!["worktree", "add", "-b", &branch, "--", path, &bases[i]]
                };
                git(dir, args)
                    .env("GIT_CONFIG_COUNT", "1")
                    .env("GIT_CONFIG_KEY_0", "core.hooksPath")
                    .env("GIT_CONFIG_VALUE_0", "/dev/null")
                    .deadline(run::WRITE)
                    .output()
                    .await
                    .map_err(git_error)?;
            }
            verify(&path, &commons[i]).await?;
            let current = git(&path, ["symbolic-ref", "HEAD"])
                .output()
                .await
                .map_err(git_error)?;
            let tip = git(&path, ["rev-parse", "HEAD"])
                .output()
                .await
                .map_err(git_error)?;
            if current.trim() != format!("refs/heads/{branch}") || tip.trim() != bases[i] {
                return Err(conflict("A worktree changed branches during creation"));
            }
        }
        Ok(Prepared {
            workspace: Some(Workspace {
                path: root.to_string_lossy().into_owned(),
                worktree: true,
                parked: None,
                repositories: layout,
            }),
            pr: None,
            _held: held,
        })
    }
}
