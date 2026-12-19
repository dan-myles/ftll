//! Grouped moves use one bounded blob on the existing transfer lane. The manifest
//! gives the byte length of each Git bundle in the thread's fixed layout order.
use super::*;
use crate::git::group::Set;
use ftll_protocol::git::WorkspaceChoice;
use tokio::fs;
use tokio::io::AsyncReadExt;

const MAX_HISTORY: usize = 2048;

// A dropped transfer may leave gigabytes of partial bundles. Keep their cleanup
// off the async executor, including on early returns.
struct Staging(PathBuf);

impl Staging {
    async fn new(parent: PathBuf) -> Result<Self, RpcError> {
        tokio::task::spawn_blocking(move || tempfile::tempdir_in(parent).map(|t| Self(t.keep())))
            .await
            .map_err(RpcError::internal)?
            .map_err(RpcError::internal)
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let path = std::mem::take(&mut self.0);
        tokio::task::spawn_blocking(move || {
            let _ = std::fs::remove_dir_all(path);
        });
    }
}

async fn no_ignored(dir: &Path) -> Result<(), RpcError> {
    let ignored = git(
        dir,
        [
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
        ],
    )
    .output()
    .await
    .map_err(git_error)?;
    if !ignored.is_empty() {
        return Err(conflict(
            "Move ignored files out of the worktrees before transferring this thread",
        ));
    }
    Ok(())
}

impl Transfers {
    // Another editor may have written to a frozen worktree since export.
    // Called under the same locks as the root rename.
    pub(crate) async fn check_release(&self, thread: &ThreadId, set: &Set) -> Result<(), RpcError> {
        let Some((transfer, _)) = self.frozen_for(thread) else {
            return Ok(());
        };
        for member in &set.members {
            let dir = &member.dir;
            no_ignored(dir).await?;
            let head = rev(dir, &hidden(&transfer, "head")).await;
            let edits = rev(dir, &format!("{}^{{tree}}", hidden(&transfer, "edits"))).await;
            let expected = match edits {
                Some(edits) => Some(edits),
                None => rev(dir, &format!("{}^{{tree}}", hidden(&transfer, "head"))).await,
            };
            if head.is_none()
                || rev(dir, "HEAD").await != head
                || Some(crate::git::checkpoint::capture(dir).await?) != expected
            {
                return Err(conflict(
                    "A worktree has changed since export. The source files were kept.",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Group {
    parts: Vec<(Git, u64)>,
    pub history: Vec<(Option<ftll_protocol::RunId>, String)>,
}

impl<B: Backend> Orchestrator<B> {
    pub(super) async fn export_group(
        &self,
        thread: &Thread,
        ws: &Workspace,
        transfer: &str,
        blobs: &Path,
    ) -> Result<(Group, BlobId, u64), RpcError> {
        if !self.terminals.list(&thread.id).is_empty() {
            return Err(conflict(
                "Close the thread's terminals before moving these worktrees",
            ));
        }
        let set = self.group_targets(&thread.id, &thread.project, ws).await?;
        let _held = set.lock(&self.git).await;
        crate::git::retire::managed(ws).await?;
        let id = thread.id.clone();
        let (rows, latest) = self
            .read(move |store| -> crate::store::Result<_> {
                Ok((
                    crate::git::checkpoint::checkpoints(store, &id)?,
                    store.last_run(&id)?,
                ))
            })
            .await
            .map_err(internal)?;
        if latest.is_some() && !rows.iter().any(|c| c.run == latest) {
            return Err(conflict(
                "Wait for the last turn's checkpoint before moving this thread",
            ));
        }
        if rows.len() > MAX_HISTORY {
            return Err(conflict("This thread has too many checkpoints to move together"));
        }
        let mut history = Vec::new();
        for (i, row) in rows.into_iter().enumerate() {
            set.pin(&hidden(transfer, &format!("history/{i}")), &row.tree)
                .await?;
            history.push((row.run, row.tree));
        }
        let mut parts = Vec::new();
        let staging = blobs.join("tmp");
        fs::create_dir_all(&staging).await.map_err(RpcError::internal)?;
        let staging = Staging::new(staging).await?;
        let packed = staging.0.join("group");
        let mut output = fs::File::create(&packed).await.map_err(RpcError::internal)?;
        let mut size = 0;
        for target in &set.members {
            no_ignored(&target.dir).await?;
            let (part, path) = export_git(&target.dir, transfer, true, &staging.0, !history.is_empty())
                .await?
                .ok_or_else(|| conflict("Every repository needs a commit to move"))?;
            let mut input = fs::File::open(&path).await.map_err(RpcError::internal)?;
            let n = input.metadata().await.map_err(RpcError::internal)?.len();
            if n == 0 || n > MAX_BLOB - size {
                return Err(conflict("The repositories exceed the move size limit"));
            }
            if tokio::io::copy(&mut input, &mut output)
                .await
                .map_err(RpcError::internal)?
                != n
            {
                return Err(conflict("Incomplete Git bundle"));
            }
            fs::remove_file(path).await.map_err(RpcError::internal)?;
            parts.push((part, n));
            size += n;
        }
        output.sync_all().await.map_err(RpcError::internal)?;
        drop(output);
        let (blob, bytes) = store_file(blobs, packed).await?;
        Ok((Group { parts, history }, blob, bytes))
    }

    pub(super) async fn import_group(
        &self,
        owner: &Project,
        thread: &Thread,
        group: &Group,
        file: &Path,
        transfer: &str,
    ) -> Result<Workspace, RpcError> {
        let ws = thread
            .workspace
            .as_deref()
            .ok_or_else(|| RpcError::bad_request("Missing layout"))?;
        let layout = &ws.repositories;
        if layout.is_empty() || layout.len() != group.parts.len() || group.history.len() > MAX_HISTORY {
            return Err(RpcError::bad_request("Incomplete repository set"));
        }
        let projects = self.projects_for(&owner.id, layout).await?;
        let mut source = fs::File::open(file).await.map_err(RpcError::internal)?;
        let mut left = source.metadata().await.map_err(RpcError::internal)?.len();
        if left > MAX_BLOB {
            return Err(RpcError::bad_request("This move exceeds the blob limit"));
        }
        let valid = |oid: &str| matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit());
        for (part, n) in &group.parts {
            if *n == 0 || *n > left || !valid(&part.head) || part.edits.as_deref().is_some_and(|s| !valid(s))
            {
                return Err(RpcError::bad_request("Invalid Git bundle manifest"));
            }
            left -= n;
        }
        if left != 0 {
            return Err(RpcError::bad_request("Unexpected bytes in Git bundles"));
        }
        let parent = file
            .parent()
            .ok_or_else(|| RpcError::bad_request("Missing transfer directory"))?
            .to_owned();
        let staging = Staging::new(parent).await?;
        let mut bases = Vec::new();
        for (i, (project, (part, n))) in projects.iter().zip(&group.parts).enumerate() {
            let dir = Path::new(&project.path);
            let bundle = staging.0.join(format!("{i}.bundle"));
            let mut output = fs::File::create(&bundle).await.map_err(RpcError::internal)?;
            if tokio::io::copy(&mut (&mut source).take(*n), &mut output)
                .await
                .map_err(RpcError::internal)?
                != *n
            {
                return Err(RpcError::bad_request("Incomplete bundle"));
            }
            output.sync_all().await.map_err(RpcError::internal)?;
            drop(output);
            let path = bundle.to_string_lossy();
            git(dir, ["bundle", "verify", "--quiet", &path])
                .output()
                .await
                .map_err(|_| {
                    conflict(format!(
                        "Pull {} on the destination before moving this thread",
                        project.name
                    ))
                })?;
            let refs = hidden(transfer, "*");
            git(
                dir,
                [
                    "-c",
                    "core.hooksPath=/dev/null",
                    "fetch",
                    "--quiet",
                    "--no-tags",
                    "--",
                    &path,
                    &format!("+{refs}:{refs}"),
                ],
            )
            .deadline(crate::git::actions::SLOW)
            .output()
            .await
            .map_err(git_error)?;
            for commit in std::iter::once(&part.head).chain(part.edits.iter()) {
                if rev(dir, &format!("{commit}^{{commit}}")).await.as_ref() != Some(commit) {
                    return Err(conflict("A repository commit did not arrive"));
                }
            }
            bases.push(part.head.clone());
        }
        let request = import_request(transfer, &thread.id);
        let prepared = self
            .prepare_group(
                owner,
                &request,
                &WorkspaceChoice::Local,
                layout.clone(),
                Some(&bases),
            )
            .await?;
        let arrived = prepared
            .workspace
            .as_ref()
            .ok_or_else(|| RpcError::bad_request("Missing imported worktrees"))?;
        let set: Set = self.group_targets(&thread.id, &owner.id, arrived).await?;
        for (i, target) in set.members.iter().enumerate() {
            let part = &group.parts[i].0;
            if let Some(edits) = &part.edits {
                git(
                    &target.dir,
                    ["restore", &format!("--source={edits}"), "--worktree", "--", "."],
                )
                .deadline(run::WRITE)
                .output()
                .await
                .map_err(git_error)?;
            }
            let wanted = part.edits.as_ref().unwrap_or(&part.head);
            let captured = crate::git::checkpoint::capture(&target.dir).await?;
            if rev(&target.dir, &format!("{wanted}^{{tree}}")).await.as_ref() != Some(&captured) {
                return Err(conflict("The moved files differ from the original worktree"));
            }
        }
        for (i, (_, trees)) in group.history.iter().enumerate() {
            set.pin(&hidden(transfer, &format!("history/{i}")), trees).await?;
        }
        Ok(arrived.clone())
    }
}

// Import and abandon must agree on the private directory even if the satellite
// died before the thread, session and transfer receipt committed.
fn import_request(transfer: &str, thread: &ThreadId) -> RequestId {
    RequestId(format!("move/{transfer}/{thread}"))
}

impl<B: Backend> Orchestrator<B> {
    pub(super) async fn abandon_preparation(
        &self,
        transfer: &str,
        thread: &ThreadId,
    ) -> Result<(), RpcError> {
        if self.git.config().worktrees.is_none() {
            return Ok(());
        }
        let home = crate::git::group::group_home(&self.git).await?;
        let tag = crate::git::group::root_tag(&import_request(transfer, thread), true);
        let intent = home.join(format!("{tag}.json"));
        let bytes = match fs::read(&intent).await {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(RpcError::internal(e)),
        };
        let (layout, branch, _): (Vec<ftll_protocol::git::Repository>, String, Vec<String>) =
            serde_json::from_slice(&bytes).map_err(RpcError::internal)?;
        let owner = layout
            .first()
            .ok_or_else(|| RpcError::bad_request("Missing repository owner"))?;
        let projects = self.projects_for(&owner.project, &layout).await?;
        let root = home.join(&tag);
        let ws = Workspace {
            path: root.to_string_lossy().into_owned(),
            repositories: layout,
            worktree: true,
            parked: None,
        };
        let mut commons = Vec::new();
        for p in &projects {
            commons.push(
                workspace::common_dir(Path::new(&p.path))
                    .await?
                    .ok_or_else(|| RpcError::bad_request("Missing imported repository"))?,
            );
        }
        let _held = crate::git::group::lock_all(&self.git, commons.iter().map(PathBuf::as_path)).await;
        let retired = home.join(format!(".retired-{tag}"));
        if fs::try_exists(&root).await.map_err(RpcError::internal)? {
            crate::git::retire::managed(&ws).await?;
            for (i, member) in ws.repositories.iter().enumerate() {
                let path = root.join(&member.folder);
                if fs::try_exists(&path).await.map_err(RpcError::internal)? {
                    crate::git::group::verify(&path, &commons[i]).await?;
                    let name = git(&path, ["symbolic-ref", "HEAD"])
                        .output()
                        .await
                        .map_err(git_error)?;
                    if name.trim() != format!("refs/heads/{branch}") {
                        return Err(conflict("An imported worktree has been reused"));
                    }
                }
            }
            fs::rename(&root, &retired).await.map_err(RpcError::internal)?;
        }
        crate::git::retire::finish_retirement(&ws, &retired, &projects, &commons).await?;
        fs::remove_file(intent).await.map_err(RpcError::internal)
    }
}
