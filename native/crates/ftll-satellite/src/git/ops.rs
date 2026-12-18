//! What the `git.*` commands do: status, branches, diffs and commits.

use std::path::Path;

use ftll_backend::Backend;
use ftll_protocol::git::{
    Commit, DIFF_INLINE_BYTES, DIFF_MAX_BYTES, Diff, DiffKind, GitRef, GitStatus, MAX_COMMITS, MAX_REFS,
};
use ftll_protocol::lane::BlobId;
use ftll_protocol::{ErrorCode, RpcError};
use sha2::{Digest, Sha256};

use super::run::{self, GitError, git};
use super::workspace::{Target, check_branch};
use super::{conflict, git_error, parse};
use crate::orchestrator::Orchestrator;

pub use ftll_protocol::git::DIRTY_SWITCH;

/// The workspace's status. Never fails: a folder git can't read is `repo: false`.
pub async fn status(dir: &Path, worktree: bool) -> GitStatus {
    let mut status = GitStatus {
        workspace: dir.to_string_lossy().into_owned(),
        worktree,
        at: ftll_store::now(),
        ..GitStatus::default()
    };
    let read = git(
        dir,
        [
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=normal",
        ],
    )
    .output();
    let (out, base, remotes) = tokio::join!(read, base(dir), git(dir, ["remote"]).output());
    let Ok(out) = out else { return status };
    let s = parse::status(&out);
    // Git actions: where a push goes, and what a pull request would carry.
    let remotes: Vec<String> = remotes
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .filter(|r| !r.is_empty())
        .collect();
    status.remote = push_remote(s.upstream.as_deref(), &remotes);
    if let Some(base) = &base
        && s.oid.is_some()
    {
        let range = format!("{base}..HEAD");
        status.ahead_of_base = git(dir, ["rev-list", "--count", range.as_str(), "--"])
            .output()
            .await
            .ok()
            .and_then(|n| n.trim().parse().ok());
    }
    status.repo = true;
    status.branch = s.branch;
    status.head = s.oid.map(|oid| oid.chars().take(7).collect());
    status.upstream = s.upstream;
    status.ahead = s.ahead;
    status.behind = s.behind;
    status.staged = s.staged;
    status.unstaged = s.unstaged;
    status.untracked = s.untracked;
    status.conflicted = s.conflicted;
    status.base = base;
    status
}

/// The remote a push goes to: the upstream's, else `origin`, else the only one.
pub fn push_remote(upstream: Option<&str>, remotes: &[String]) -> Option<String> {
    if let Some(upstream) = upstream
        && let Some(remote) = remotes
            .iter()
            .filter(|r| upstream.starts_with(&format!("{r}/")))
            .max_by_key(|r| r.len())
    {
        return Some(remote.clone());
    }
    if remotes.iter().any(|r| r == "origin") {
        return Some("origin".into());
    }
    match remotes {
        [only] => Some(only.clone()),
        _ => None,
    }
}

/// The branch a "branch vs base" diff compares with: `origin`'s default branch, else `main` or
/// `master`, a remote one before a local one.
pub async fn base(dir: &Path) -> Option<String> {
    if let Ok(out) = git(
        dir,
        ["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"],
    )
    .output()
    .await
    {
        let name = out.trim();
        if !name.is_empty() {
            return Some(name.to_owned());
        }
    }
    let wanted = ["origin/main", "main", "origin/master", "master"];
    let out = git(
        dir,
        [
            "for-each-ref",
            "--format=%(refname:short)",
            "refs/remotes/origin/main",
            "refs/heads/main",
            "refs/remotes/origin/master",
            "refs/heads/master",
        ],
    )
    .output()
    .await
    .ok()?;
    let found: Vec<&str> = out.lines().collect();
    wanted.into_iter().find(|w| found.contains(w)).map(str::to_owned)
}

/// Branches, filtered by `query`: the current one first, then the base, then local branches and
/// remote ones, each newest first. A remote branch with a local namesake is left out.
pub async fn refs(target: &Target, query: Option<&str>, limit: u32) -> Result<(Vec<GitRef>, bool), RpcError> {
    let format = format!("--format={}", parse::REF_FORMAT);
    let (out, base) = tokio::join!(
        git(
            &target.dir,
            [
                "for-each-ref",
                format.as_str(),
                "--sort=-committerdate",
                "refs/heads",
                "refs/remotes",
            ],
        )
        .output(),
        base(&target.dir),
    );
    let all = parse::refs(&out.map_err(git_error)?, &target.workspace());
    let (mut refs, truncated) = order(all, base.as_deref(), query, limit);
    // Counting walks history. Ask for the returned local branches with upstreams only.
    let locals: Vec<_> = refs
        .iter()
        .filter(|r| r.upstream.is_some())
        .map(|r| format!("refs/heads/{}", r.name))
        .collect();
    if !locals.is_empty() {
        let args = [
            "for-each-ref",
            "--format=%(refname)%00%(upstream)%00%(upstream:track,nobracket)",
            "--",
        ];
        if let Ok(out) = git(&target.dir, args.into_iter().map(String::from).chain(locals))
            .output()
            .await
        {
            parse::tracking(&mut refs, &out);
        }
    }
    Ok((refs, truncated))
}

/// The ordering and filtering of [`refs`], pure.
pub fn order(all: Vec<GitRef>, base: Option<&str>, query: Option<&str>, limit: u32) -> (Vec<GitRef>, bool) {
    let locals: std::collections::HashSet<String> = all
        .iter()
        .filter(|r| r.remote.is_none())
        .map(|r| r.name.clone())
        .collect();
    let base_local = base.map(|b| b.split_once('/').map_or(b, |(_, rest)| rest));
    let query = query.map(str::to_lowercase).filter(|q| !q.trim().is_empty());
    let mut kept: Vec<GitRef> = all
        .into_iter()
        .filter(|r| match &r.remote {
            Some(remote) => {
                let local = &r.name[remote.len() + 1..];
                !locals.contains(local)
            }
            None => true,
        })
        .filter(|r| {
            query
                .as_ref()
                .is_none_or(|q| r.name.to_lowercase().contains(q.trim()))
        })
        .collect();
    let rank = |r: &GitRef| {
        if r.current {
            0
        } else if Some(r.name.as_str()) == base || (r.remote.is_none() && Some(r.name.as_str()) == base_local)
        {
            1
        } else if r.remote.is_none() {
            2
        } else {
            3
        }
    };
    // Stable: newest first within each rank, as for-each-ref sorted them.
    kept.sort_by_key(rank);
    let limit = limit.clamp(1, MAX_REFS) as usize;
    let truncated = kept.len() > limit;
    kept.truncate(limit);
    (kept, truncated)
}

async fn tracked_changes(dir: &Path) -> Result<u32, RpcError> {
    let out = git(dir, ["status", "--porcelain=v2", "-z", "--untracked-files=no"])
        .output()
        .await
        .map_err(git_error)?;
    Ok(parse::status(&out).tracked_changes())
}

/// With `stay`, only the new ref changes. Switching from another base needs a clean checkout.
pub async fn create_branch(
    target: &Target,
    name: &str,
    from: Option<&str>,
    stay: bool,
) -> Result<(), RpcError> {
    let dir = &target.dir;
    check_branch(dir, name).await?;
    if git(
        dir,
        ["rev-parse", "--verify", "--quiet", &format!("refs/heads/{name}")],
    )
    .output()
    .await
    .is_ok()
    {
        return Err(conflict(format!("A branch named “{name}” already exists")));
    }
    let mut args = if stay {
        vec!["branch", "--", name]
    } else {
        vec!["switch", "-c", name]
    };
    if let Some(from) = from {
        if from.starts_with('-') {
            return Err(RpcError::bad_request(format!(
                "“{from}” is not a branch or commit"
            )));
        }
        if !stay && tracked_changes(dir).await? > 0 {
            return Err(conflict(DIRTY_SWITCH));
        }
        args.push(from);
    }
    git(dir, args)
        .deadline(run::WRITE)
        .output()
        .await
        .map(|_| ())
        .map_err(git_error)
}

/// Checks out `branch`. A remote branch checks out the local branch of the same name, made to
/// track it if there is none. Refuses with uncommitted changes to tracked files, and when another
/// worktree has the branch.
pub async fn switch(target: &Target, branch: &str) -> Result<(), RpcError> {
    let dir = &target.dir;
    check_branch(dir, branch).await?;
    let format = format!("--format={}", parse::REF_FORMAT);
    let every = git(
        dir,
        ["for-each-ref", format.as_str(), "refs/heads", "refs/remotes"],
    )
    .output()
    .await
    .map_err(git_error)?;
    let every = parse::refs(&every, &target.workspace());
    let Some(found) = every.iter().find(|r| r.name == branch) else {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!("No branch “{branch}”"),
        ));
    };
    let local = match &found.remote {
        Some(remote) => branch[remote.len() + 1..].to_owned(),
        None => branch.to_owned(),
    };
    let local_ref = every.iter().find(|r| r.remote.is_none() && r.name == local);
    if local_ref.is_some_and(|r| r.current) {
        return Ok(());
    }
    if let Some(path) = local_ref.and_then(|r| r.worktree.as_deref()) {
        return Err(conflict(format!(
            "“{local}” is checked out in another worktree, at {path}"
        )));
    }
    if tracked_changes(dir).await? > 0 {
        return Err(conflict(DIRTY_SWITCH));
    }
    let args: Vec<&str> = if local_ref.is_some() {
        vec!["switch", "--no-guess", &local]
    } else {
        vec!["switch", "--no-guess", "--track", "-c", &local, branch]
    };
    match git(dir, args).deadline(run::WRITE).output().await {
        Ok(_) => Ok(()),
        Err(GitError::Failed { stderr, .. }) if stderr.contains("would be overwritten") => {
            Err(conflict(DIRTY_SWITCH))
        }
        Err(error) => Err(git_error(error)),
    }
}

/// The empty tree's id in this repository's hash.
pub(super) async fn empty_tree(dir: &Path) -> Result<String, RpcError> {
    let out = git(dir, ["hash-object", "-t", "tree", "--stdin"])
        .output()
        .await
        .map_err(git_error)?;
    Ok(out.trim().to_owned())
}

pub(super) async fn rev(dir: &Path, spec: &str) -> Option<String> {
    git(
        dir,
        ["rev-parse", "--verify", "--quiet", "--end-of-options", spec],
    )
    .output()
    .await
    .ok()
    .map(|o| o.trim().to_owned())
    .filter(|o| !o.is_empty())
}

fn short(sha: &str) -> String {
    sha.chars().take(7).collect()
}

async fn comparison(dir: &Path, kind: &DiffKind) -> Result<(String, String, String, String), RpcError> {
    Ok(match kind {
        DiffKind::Uncommitted => {
            let head = match rev(dir, "HEAD^{commit}").await {
                Some(head) => head,
                None => empty_tree(dir).await?,
            };
            let now = super::checkpoint::capture(dir).await?;
            (head, now, "HEAD".to_owned(), "Working tree".to_owned())
        }
        DiffKind::Branch => {
            let base = base(dir).await.ok_or_else(|| {
                RpcError::new(
                    ErrorCode::NotFound,
                    "No base branch: no origin default, main or master",
                )
            })?;
            let head = rev(dir, "HEAD^{commit}")
                .await
                .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "No commits yet"))?;
            let fork = git(dir, ["merge-base", "--end-of-options", &base, &head])
                .output()
                .await
                .map_err(|_| conflict(format!("This branch shares no history with {base}")))?;
            let now = super::checkpoint::capture(dir).await?;
            (fork.trim().to_owned(), now, base, "Working tree".to_owned())
        }
        DiffKind::Commit { sha } => {
            if sha.len() < 4 || sha.len() > 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(RpcError::bad_request(format!("“{sha}” is not a commit id")));
            }
            let commit = rev(dir, &format!("{sha}^{{commit}}"))
                .await
                .ok_or_else(|| RpcError::new(ErrorCode::NotFound, format!("No commit {sha}")))?;
            let parent = match rev(dir, &format!("{commit}^1")).await {
                Some(parent) => parent,
                None => empty_tree(dir).await?,
            };
            let label = short(&parent);
            (parent, commit.clone(), label, short(&commit))
        }
        DiffKind::Turn { .. } => unreachable!("handled as one checkpoint set"),
    })
}

pub(crate) async fn diff<B: Backend>(
    orchestrator: &Orchestrator<B>,
    set: &super::group::Set,
    kind: DiffKind,
) -> Result<Diff, RpcError> {
    if set.members.len() > 1 && matches!(kind, DiffKind::Commit { .. }) {
        return Err(RpcError::bad_request("A commit belongs to one repository"));
    }
    let turn = if let DiffKind::Turn { run } = &kind {
        let (before, after) = super::checkpoint::turn(orchestrator, set, run).await?;
        Some((set.decode(&before)?, set.decode(&after.0)?, after.1))
    } else {
        None
    };
    let mut text = String::new();
    let (mut from_label, mut to_label) = (String::new(), String::new());
    for (i, target) in set.members.iter().enumerate() {
        let dir = &target.dir;
        let (from, to, left, right) = if let Some((before, after, ended)) = &turn {
            (
                before[i].clone(),
                after[i].clone(),
                "Start of turn".to_owned(),
                if *ended { "End of turn" } else { "Now" }.to_owned(),
            )
        } else {
            comparison(dir, &kind).await?
        };
        from_label = if i > 0 && left != from_label {
            "Base branches".into()
        } else {
            left
        };
        to_label = right;
        let folder = set.folder(target);
        let prefix = if folder.is_empty() {
            String::new()
        } else {
            format!("{folder}/")
        };
        let patch = git(
            dir,
            [
                "-c",
                "diff.suppressBlankEmpty=false",
                "diff",
                "--find-renames",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--submodule=short",
                &format!("--src-prefix=a/{prefix}"),
                &format!("--dst-prefix=b/{prefix}"),
                from.as_str(),
                to.as_str(),
                "--",
            ],
        )
        .cap(DIFF_MAX_BYTES - text.len())
        .output()
        .await
        .map_err(|e| match e {
            GitError::TooLarge(_) => conflict("This diff is over 64 MB; FTLL doesn't show diffs that large"),
            other => git_error(other),
        })?;
        if prefix.is_empty() {
            text = patch;
        } else {
            // Git prefixes diff headers, but leaves rename and copy paths bare.
            for line in patch.split_inclusive('\n') {
                if let Some(key) = ["rename from ", "rename to ", "copy from ", "copy to "]
                    .into_iter()
                    .find(|k| line.starts_with(k))
                {
                    text.push_str(key);
                    let path = &line[key.len()..];
                    if let Some(quoted) = path.strip_prefix('"') {
                        text.push('"');
                        text.push_str(&prefix);
                        text.push_str(quoted);
                    } else {
                        text.push_str(&prefix);
                        text.push_str(path);
                    }
                } else {
                    text.push_str(line);
                }
                if text.len() > DIFF_MAX_BYTES {
                    return Err(conflict("This diff is over 64 MB"));
                }
            }
        }
    }
    let mut files = parse::diff(&text);
    let mut blob = None;
    if text.len() > DIFF_INLINE_BYTES {
        let config = orchestrator.git.config();
        match config.blobs {
            Some(dir) => {
                blob = Some(write_blob(&orchestrator.git, &dir, text.as_bytes()).await?);
                for file in &mut files {
                    file.patch = None;
                }
            }
            None => inline_within(&mut files, DIFF_INLINE_BYTES),
        }
    }
    Ok(Diff {
        kind,
        from: from_label,
        to: to_label,
        files,
        blob,
    })
}

/// Keeps patches inline in order until `budget` bytes, and drops the rest.
pub fn inline_within(files: &mut [ftll_protocol::git::DiffFile], budget: usize) {
    let mut used = 0;
    for file in files {
        let len = file.patch.as_ref().map_or(0, String::len);
        if used + len > budget {
            file.patch = None;
        } else {
            used += len;
        }
    }
}

/// Stores `bytes` as a blob, named by its SHA-256, and returns its id.
async fn write_blob(git_state: &super::Git, dir: &Path, bytes: &[u8]) -> Result<BlobId, RpcError> {
    let internal = |e: std::io::Error| RpcError::new(ErrorCode::Internal, e.to_string());
    let hex: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    let id = BlobId::parse(&hex).ok_or_else(|| RpcError::new(ErrorCode::Internal, "bad digest"))?;
    tokio::fs::create_dir_all(dir).await.map_err(internal)?;
    let path = dir.join(&hex);
    if tokio::fs::try_exists(&path).await.unwrap_or(false) {
        return Ok(id);
    }
    let temp = dir.join(format!(".diff-{}", uuid::Uuid::new_v4().simple()));
    tokio::fs::write(&temp, bytes).await.map_err(internal)?;
    tokio::fs::rename(&temp, &path).await.map_err(internal)?;
    for old in git_state.wrote_blob(path) {
        let _ = tokio::fs::remove_file(old).await;
    }
    Ok(id)
}

/// The branch's own commits (since it left the base), newest first; the newest commits on HEAD
/// when it has none of its own.
pub async fn commits(target: &Target, limit: u32) -> Result<Vec<Commit>, RpcError> {
    let dir = &target.dir;
    let Some(head) = rev(dir, "HEAD^{commit}").await else {
        return Ok(Vec::new());
    };
    let mut range = head.clone();
    if let Some(base) = base(dir).await
        && let Ok(fork) = git(dir, ["merge-base", "--end-of-options", &base, &head])
            .output()
            .await
    {
        let fork = fork.trim();
        if fork != head {
            range = format!("{fork}..{head}");
        }
    }
    let max = format!("--max-count={}", limit.clamp(1, MAX_COMMITS));
    let format = format!("--format={}", parse::LOG_FORMAT);
    let out = git(
        dir,
        [
            "log",
            "--no-notes",
            "--no-show-signature",
            max.as_str(),
            format.as_str(),
            range.as_str(),
            "--",
        ],
    )
    .cap(4 * 1024 * 1024)
    .output()
    .await
    .map_err(git_error)?;
    Ok(parse::log(&out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(name: &str, remote: Option<&str>, current: bool) -> GitRef {
        GitRef {
            name: name.into(),
            remote: remote.map(Into::into),
            current,
            worktree: None,
            tracking: None,
            upstream: None,
            at: 0,
        }
    }

    #[test]
    fn refs_put_current_then_base_then_locals_then_remotes() {
        let all = vec![
            r("feat/new", None, false),
            r("origin/feat/new", Some("origin"), false),
            r("origin/only-remote", Some("origin"), false),
            r("main", None, false),
            r("fix", None, true),
            r("origin/main", Some("origin"), false),
        ];
        let (refs, truncated) = order(all, Some("origin/main"), None, 50);
        let names: Vec<_> = refs.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["fix", "main", "feat/new", "origin/only-remote"]);
        assert!(!truncated);
    }

    #[test]
    fn refs_filter_case_insensitively_and_say_when_cut() {
        let all = (0..5).map(|n| r(&format!("Feat/{n}"), None, false)).collect();
        let (refs, truncated) = order(all, None, Some(" feat/"), 3);
        assert_eq!(refs.len(), 3);
        assert!(truncated);
    }

    #[test]
    fn a_push_goes_to_the_upstreams_remote_else_origin_else_the_only_one() {
        let names = |list: &[&str]| list.iter().map(|r| (*r).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            push_remote(Some("fork/feat/x"), &names(&["origin", "fork"])).as_deref(),
            Some("fork")
        );
        assert_eq!(
            push_remote(None, &names(&["up", "origin"])).as_deref(),
            Some("origin")
        );
        assert_eq!(push_remote(None, &names(&["up"])).as_deref(), Some("up"));
        assert_eq!(push_remote(None, &names(&["a", "b"])), None);
        assert_eq!(push_remote(None, &[]), None);
    }

    #[test]
    fn inline_patches_stop_at_the_budget() {
        use ftll_protocol::git::{DiffFile, FileChange};
        let file = |n: usize| DiffFile {
            path: n.to_string(),
            old_path: None,
            change: FileChange::Modified,
            binary: false,
            additions: 0,
            deletions: 0,
            patch: Some("x".repeat(n)),
        };
        let mut files = vec![file(4), file(10), file(3)];
        inline_within(&mut files, 8);
        let kept: Vec<_> = files.iter().map(|f| f.patch.is_some()).collect();
        assert_eq!(kept, [true, false, true]);
    }
}
