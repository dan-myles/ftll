//! Carrying a repository between the commander's mirror and its machines (docs/REPOS.md §2.3,
//! §2.4): bundles over the blob lane, so a satellite never talks to the host or holds a
//! credential.

use std::sync::Arc;

use ftll_protocol::build::BlobRef;
use ftll_protocol::lane::MAX_BLOB;
use ftll_protocol::placement::Delivery;
use ftll_protocol::repos::{Command, FetchRef, MAX_HEADS, Reply, RepoKey};
use ftll_protocol::{
    Command as MachineCommand, ErrorCode, MachineId, Reply as MachineReply, RequestId, RpcError,
};

use super::mirror::git;
use crate::Commander;
use crate::server::router::forward;

fn failed(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::Internal, message)
}

fn unreachable_host(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::Unreachable, message)
}

/// Sends `command` to `machine` now; its repos reply.
pub(super) async fn ask(
    commander: &Arc<Commander>,
    machine: &MachineId,
    command: Command,
) -> Result<Reply, RpcError> {
    let id = RequestId(format!("repos-{}", crate::build::random_suffix()));
    match forward(
        commander,
        machine,
        id,
        MachineCommand::Repos(command),
        Delivery::Now,
    )
    .await?
    {
        MachineReply::Repos(reply) => Ok(reply),
        _ => Err(failed(
            "the machine answered a repository step with something else",
        )),
    }
}

/// Makes sure `machine` has an up-to-date copy of `key` (upstream `url`), cloning it there from
/// the commander's mirror the first time. Returns where the copy is on that machine.
pub async fn ensure(
    commander: &Arc<Commander>,
    machine: &MachineId,
    key: &RepoKey,
    url: &str,
) -> Result<String, RpcError> {
    let _held = ready(commander, key, url).await?;
    copy(commander, machine, key, url, None).await
}

/// Keep the mirror steady from the fetch through the bundle.
async fn ready(
    commander: &Commander,
    key: &RepoKey,
    url: &str,
) -> Result<tokio::sync::OwnedMutexGuard<super::mirror::State>, RpcError> {
    let mirrors = &commander.repos().mirrors;
    // A host that can't be reached leaves the mirror as it was: serve what it has, if anything.
    if let Err(why) = mirrors.fetch(key, url).await
        && !tokio::fs::try_exists(mirrors.path(key).join("HEAD"))
            .await
            .unwrap_or(false)
    {
        return Err(unreachable_host(format!("Couldn't fetch {key}: {why}")));
    }
    Ok(mirrors.state(key).lock_owned().await)
}

/// A reserved folder starts empty, even if this machine used to have a copy.
pub(super) async fn initial(
    commander: &Arc<Commander>,
    machine: &MachineId,
    key: &RepoKey,
    url: &str,
) -> Result<ftll_protocol::repos::CloneSource, RpcError> {
    // This fetch can satisfy another caller. Cancelling one checkout must not
    // interrupt Git while it writes the shared mirror.
    let _held = {
        let (owner, key, url) = (commander.clone(), key.clone(), url.to_owned());
        tokio::spawn(async move { ready(&owner, &key, &url).await })
            .await
            .map_err(failed_from)??
    };
    let bundle = send_bundle(commander, machine, key, &[], None).await?;
    Ok(ftll_protocol::repos::CloneSource {
        bundle,
        default_branch: commander.repos().mirrors.default_branch(key).await,
    })
}

/// Fetch for an existing checkout. A pull must report an unreachable upstream, even if the
/// mirror can still supply an older copy. Send the tip too, since a ref can move to an object
/// the satellite already has and therefore won't receive in a bundle.
pub(crate) async fn fetch(
    commander: &Arc<Commander>,
    machine: &MachineId,
    project: ftll_protocol::ProjectId,
    reference: FetchRef,
    refresh: bool,
) -> Result<String, RpcError> {
    let (key, url) = super::checkout(commander, machine, project).await?;
    let (name, pull) = match reference {
        FetchRef::Default => ("HEAD".to_owned(), None),
        FetchRef::Branch(branch) if ftll_protocol::repos::branch_ok(&branch) => {
            (format!("refs/heads/{branch}"), None)
        }
        FetchRef::Pull(number) if number > 0 && key.parts().0 == "github.com" => {
            (format!("refs/remotes/origin/pr/{number}"), Some(number))
        }
        _ => return Err(RpcError::new(ErrorCode::BadRequest, "Invalid upstream ref")),
    };
    let mirrors = &commander.repos().mirrors;
    if refresh || pull.is_some() {
        mirrors.refresh(&key, &url).await
    } else {
        mirrors.fetch(&key, &url).await
    }
    .map_err(unreachable_host)?;
    let _held = mirrors.state(&key).lock_owned().await;
    let path = mirrors.path(&key);
    let tip = git(&path, &["rev-parse", "--verify", &name])
        .await
        .map_err(|_| RpcError::new(ErrorCode::NotFound, format!("No {name} on {key}")))?;
    let extra = pull.map(|number| format!("refs/ftll/pr/{number}"));
    if let Some(reference) = &extra {
        // Only the explicitly requested PR can travel in this bundle.
        git(&path, &["update-ref", reference, tip.trim()])
            .await
            .map_err(failed)?;
    }
    copy(commander, machine, &key, &url, extra.as_deref()).await?;
    Ok(tip.trim().to_owned())
}

/// Carry the exact local commit for checks, without moving a branch or publishing it.
pub(crate) async fn candidate(
    commander: &Arc<Commander>,
    machine: &MachineId,
    key: &RepoKey,
    url: &str,
    oid: &str,
) -> Result<(), RpcError> {
    let mirrors = &commander.repos().mirrors;
    let _held = mirrors.state(key).lock_owned().await;
    let path = mirrors.path(key);
    let reference = format!("refs/ftll/candidates/{oid}");
    git(&path, &["update-ref", &reference, oid])
        .await
        .map_err(failed)?;
    let result = copy(commander, machine, key, url, Some(&reference)).await;
    git(&path, &["update-ref", "-d", &reference, oid])
        .await
        .map_err(failed)?;
    result.map(drop)
}

async fn copy(
    commander: &Arc<Commander>,
    machine: &MachineId,
    key: &RepoKey,
    url: &str,
    extra: Option<&str>,
) -> Result<String, RpcError> {
    let mirrors = &commander.repos().mirrors;
    let Reply::Heads { mut heads } = ask(commander, machine, Command::Heads { repo: key.clone() }).await?
    else {
        return Err(failed("the machine answered its heads with something else"));
    };
    heads.truncate(MAX_HEADS);
    heads.retain(|oid| matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit()));
    let bundle = send_bundle(commander, machine, key, &heads, extra).await?;
    let default_branch = mirrors.default_branch(key).await;
    let receive = Command::Receive {
        repo: key.clone(),
        url: url.to_owned(),
        bundle,
        default_branch,
    };
    match ask(commander, machine, receive).await? {
        Reply::Checkout { path } => Ok(path),
        _ => Err(failed("the machine answered the copy with something else")),
    }
}

async fn send_bundle(
    commander: &Arc<Commander>,
    machine: &MachineId,
    key: &RepoKey,
    heads: &[String],
    extra: Option<&str>,
) -> Result<Option<BlobRef>, RpcError> {
    let mirrors = &commander.repos().mirrors;
    let blobs = commander.builds().blobs.clone();
    let file = {
        let blobs = blobs.clone();
        tokio::task::spawn_blocking(move || blobs.staged_file("repos-bundle"))
            .await
            .map_err(failed_from)?
            .map_err(failed_from)?
    };
    let made = mirrors.bundle_for(key, heads, &file, extra).await;
    let bundle = match made {
        Ok(true) => {
            let (blob, size) = {
                let (blobs, file) = (blobs.clone(), file.clone());
                tokio::task::spawn_blocking(move || blobs.store_file(&file))
                    .await
                    .map_err(failed_from)?
                    .map_err(failed_from)?
            };
            if size > MAX_BLOB {
                return Err(RpcError::new(
                    ErrorCode::BadRequest,
                    format!("{key} comes to {} MB, more than one transfer carries", size >> 20),
                ));
            }
            let link = commander
                .linked(machine)
                .map(|linked| linked.link)
                .ok_or_else(|| unreachable_host(format!("{machine} is offline")))?;
            blobs.push_to(&link, &blob, size).await?;
            Some(BlobRef { blob, size })
        }
        Ok(false) => {
            let _ = tokio::fs::remove_file(&file).await;
            None
        }
        Err(why) => {
            let _ = tokio::fs::remove_file(&file).await;
            return Err(failed(format!("Couldn't bundle {key}: {why}")));
        }
    };
    Ok(bundle)
}

/// Pushes `branch` of `machine`'s copy of `key` upstream through the commander: into the mirror
/// under `refs/ftll/machines/<machine>/heads/<branch>`, then to `url` with the commander's own
/// credentials, leased against what the mirror last saw of the branch. Returns the commit pushed.
pub async fn push(
    commander: &Arc<Commander>,
    machine: &MachineId,
    key: &RepoKey,
    url: &str,
    branch: &str,
) -> Result<String, RpcError> {
    push_head(
        commander,
        machine,
        key,
        url,
        branch,
        None,
        std::future::ready(Ok(())),
    )
    .await
}

/// Serialize the mirror update with fetches and other pushes. Pin both sides of the push:
/// the satellite's reviewed commit and the host's last known tip.
pub(super) async fn push_head(
    commander: &Arc<Commander>,
    machine: &MachineId,
    key: &RepoKey,
    url: &str,
    branch: &str,
    reviewed: Option<(&str, &str)>,
    before_push: impl Future<Output = Result<(), RpcError>>,
) -> Result<String, RpcError> {
    if !ftll_protocol::repos::branch_ok(branch) {
        return Err(RpcError::new(ErrorCode::BadRequest, "Invalid branch name"));
    }
    let mirrors = &commander.repos().mirrors;
    mirrors
        .fetch(key, url)
        .await
        .map_err(|why| unreachable_host(format!("Couldn't fetch {key} before pushing: {why}")))?;
    let _held = mirrors.state(key).lock_owned().await;
    let mut not: Vec<String> = mirrors
        .refs(key)
        .await
        .map_err(failed)?
        .into_iter()
        .map(|(_, commit)| commit)
        .collect();
    not.sort();
    not.dedup();
    not.truncate(MAX_HEADS);
    let source = reviewed.map_or(branch, |(source, _)| source);
    let send = Command::Send {
        repo: key.clone(),
        branch: source.to_owned(),
        not,
    };
    let Reply::Bundle { commit, bundle } = ask(commander, machine, send).await? else {
        return Err(failed("the machine answered its bundle with something else"));
    };
    if reviewed.is_some_and(|(_, expected)| expected != commit)
        || !matches!(commit.len(), 40 | 64)
        || !commit.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "The branch changed before the push. Review it again.",
        ));
    }
    let path = mirrors.path(key);
    let ours = format!("refs/ftll/machines/{machine}/heads/{branch}");
    match bundle {
        Some(BlobRef { blob, size }) => {
            let link = commander
                .linked(machine)
                .map(|linked| linked.link)
                .ok_or_else(|| unreachable_host(format!("{machine} is offline")))?;
            let blobs = commander.builds().blobs.clone();
            blobs.fetch_from(&link, &blob, size).await?;
            let file = blobs.path(&blob).to_string_lossy().into_owned();
            git(
                &path,
                &["fetch", "--quiet", &file, &format!("+refs/heads/{source}:{ours}")],
            )
            .await
            .map_err(failed)?;
        }
        // The mirror has the commit already: point the machine's ref at it.
        None => {
            git(&path, &["update-ref", &ours, &commit])
                .await
                .map_err(failed)?;
        }
    }
    // Leased against what the mirror last fetched of the branch: someone else's push since
    // refuses this one rather than being overwritten.
    let upstream = format!("refs/heads/{branch}");
    let expected = git(&path, &["rev-parse", "--verify", "--quiet", &upstream])
        .await
        .map(|out| out.trim().to_owned())
        .unwrap_or_default();
    let received = git(&path, &["rev-parse", "--verify", &ours])
        .await
        .map_err(failed)?;
    if received.trim() != commit {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "The branch changed while preparing the bundle.",
        ));
    }
    // A fresh fetch may already include someone else's work. A lease alone would let a
    // divergent local branch replace it.
    if !expected.is_empty()
        && git(&path, &["merge-base", "--is-ancestor", &expected, &commit])
            .await
            .is_err()
    {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "The remote branch moved. Pull or rebase before pushing.",
        ));
    }
    // First publication rechecks the repository ID and visibility here. A
    // large bundle may have taken time to cross the link.
    before_push.await?;
    push_pinned(&path, key, url, branch, &expected, &commit).await?;
    Ok(commit)
}

/// The caller holds the mirror lock and has checked ancestry, or a one-use
/// authorization to rebase a private branch. Never substitute a newer lease.
pub(crate) async fn push_pinned(
    path: &std::path::Path,
    key: &RepoKey,
    url: &str,
    branch: &str,
    expected: &str,
    commit: &str,
) -> Result<(), RpcError> {
    let upstream = format!("refs/heads/{branch}");
    let lease = format!("--force-with-lease={upstream}:{expected}");
    git(
        path,
        &[
            "push",
            "--quiet",
            &lease,
            "--",
            url,
            &format!("{commit}:{upstream}"),
        ],
    )
    .await
    .map_err(|why| {
        RpcError::new(
            ErrorCode::Conflict,
            format!("Couldn't push {branch} to {key}: {why}"),
        )
    })?;
    // The mirror now has the branch as pushed, until its next fetch says otherwise.
    git(path, &["update-ref", &upstream, commit])
        .await
        .map_err(failed)?;
    Ok(())
}

fn failed_from(error: impl std::fmt::Display) -> RpcError {
    failed(error.to_string())
}
