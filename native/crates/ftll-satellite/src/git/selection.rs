//! Apply a reviewed set of literal paths. A selective restore creates its own
//! target tree before the existing recovery journal records it.
use std::collections::HashSet;
use std::path::Path;

use super::{
    conflict, git_error,
    group::Set,
    ops,
    run::{self, git},
};
use ftll_protocol::{
    RpcError,
    repo::{MAX_RESTORE_FILES, RestorePlan},
};

fn validate(paths: &[String]) -> Result<(), RpcError> {
    if paths.is_empty()
        || paths.len() > MAX_RESTORE_FILES
        || paths.iter().map(String::len).sum::<usize>() > 96 * 1024
    {
        return Err(RpcError::bad_request(
            "Choose between 1 and 1,000 files with at most 96 KiB of paths",
        ));
    }
    if paths
        .iter()
        .any(|p| p.contains('\0') || p.split('/').any(|c| matches!(c, "" | "." | "..")))
        || paths.iter().collect::<HashSet<_>>().len() != paths.len()
    {
        return Err(RpcError::bad_request(
            "Choose each file once, relative to the repository",
        ));
    }
    Ok(())
}

/// Give untracked files index entries so commit --only can see them.
/// A staged file outside the selection must stay staged.
pub(super) async fn prepare_commit(dir: &Path, paths: &[String]) -> Result<(), RpcError> {
    validate(paths)?;
    let base = match ops::rev(dir, "HEAD").await {
        Some(head) => head,
        None => ops::empty_tree(dir).await?,
    };
    let (tracked, new) = tokio::try_join!(
        git(
            dir,
            [
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--name-only",
                "-z",
                &base,
                "--"
            ]
        )
        .output(),
        git(dir, ["ls-files", "--others", "--exclude-standard", "-z"]).output()
    )
    .map_err(git_error)?;
    let tracked: HashSet<_> = tracked.split_terminator('\0').collect();
    let new: HashSet<_> = new.split_terminator('\0').collect();
    // A deleted file may now be a directory. Even a literal Git pathspec
    // recurses into directories, so reject that ambiguous selection.
    let selected: HashSet<_> = paths.iter().map(String::as_str).collect();
    for path in tracked.iter().chain(&new) {
        if path
            .match_indices('/')
            .any(|(i, _)| selected.contains(&path[..i]))
        {
            return Err(conflict(
                "A selected file became a directory. Review the commit again.",
            ));
        }
    }
    let mut add = vec!["add", "--intent-to-add", "--"];
    for path in paths {
        if new.contains(path.as_str()) {
            add.push(path);
        } else if !tracked.contains(path.as_str()) {
            return Err(conflict("The changed files moved. Review the commit again."));
        }
    }
    if add.len() > 3 {
        git(dir, add)
            .env("GIT_LITERAL_PATHSPECS", "1")
            .deadline(run::WRITE)
            .output()
            .await
            .map_err(git_error)?;
    }
    Ok(())
}

pub(super) async fn restore(
    set: &Set,
    plan: &RestorePlan,
    to: &str,
    paths: &[String],
) -> Result<String, RpcError> {
    validate(paths)?;
    let known: HashSet<_> = plan.files.iter().map(|f| f.path.as_str()).collect();
    if !paths.iter().all(|p| known.contains(p.as_str())) {
        return Err(RpcError::bad_request(
            "Choose files from the current restore plan",
        ));
    }
    let mut current = set.decode(&plan.now)?;
    let before = set.decode(to)?;
    for (i, target) in set.members.iter().enumerate() {
        let folder = set.folder(target);
        let local: Vec<_> = paths
            .iter()
            .filter_map(|path| {
                if folder.is_empty() {
                    Some(path.as_str())
                } else {
                    path.strip_prefix(folder)?.strip_prefix('/')
                }
            })
            .collect();
        if !local.is_empty() {
            current[i] = selected_tree(&target.dir, &current[i], &before[i], &local).await?;
        }
    }
    set.encode(&current)
}

pub(super) async fn selected_tree(
    dir: &Path,
    now: &str,
    before: &str,
    paths: &[&str],
) -> Result<String, RpcError> {
    let tmp = tokio::task::spawn_blocking(tempfile::tempdir)
        .await
        .map_err(|e| conflict(e.to_string()))?
        .map_err(|e| conflict(e.to_string()))?;
    let index = tmp.path().join("index").to_string_lossy().into_owned();
    let command = |args: Vec<&str>| {
        git(dir, args)
            .env("GIT_INDEX_FILE", &index)
            .env("GIT_LITERAL_PATHSPECS", "1")
            .deadline(run::WRITE)
    };
    command(vec!["read-tree", now])
        .output()
        .await
        .map_err(git_error)?;
    let mut restore = vec!["restore", "--staged", "--source", before, "--"];
    restore.extend_from_slice(paths);
    command(restore).output().await.map_err(git_error)?;
    let tree = command(vec!["write-tree"]).output().await.map_err(git_error)?;
    tokio::task::spawn_blocking(move || drop(tmp))
        .await
        .map_err(|e| conflict(e.to_string()))?;
    let tree = tree.trim();
    let changed = git(
        dir,
        ["diff", "--name-only", "--no-renames", "-z", now, tree, "--"],
    )
    .output()
    .await
    .map_err(git_error)?;
    if changed.split_terminator('\0').collect::<HashSet<_>>() != paths.iter().copied().collect() {
        return Err(conflict(
            "Restoring these files would affect another path. Review the selection.",
        ));
    }
    Ok(tree.to_owned())
}
