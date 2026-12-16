//! Repositories, not folders (G1, docs/REPOS.md §2.3): this machine's copies of the repositories
//! FTLL manages, under `<data>/repos/<host>/<owner>/<repo>`. They come from the commander's
//! mirror as bundles and go back the same way; this machine never fetches from or pushes to the
//! host itself, so it needs no credential for it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ftll_protocol::build::BlobRef;
use ftll_protocol::lane::BlobId;
use ftll_protocol::repos::{Command, MAX_HEADS, Reply, RepoKey};
use ftll_protocol::{ErrorCode, RpcError};

/// The longest one git command may take.
const DEADLINE: Duration = Duration::from_secs(10 * 60);

fn failed(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::Internal, message)
}

/// This machine's copies.
pub struct Repos {
    dir: PathBuf,
    blobs: PathBuf,
    /// One step at a time per repository.
    locks: Mutex<HashMap<RepoKey, Arc<tokio::sync::Mutex<()>>>>,
}

impl Repos {
    /// Copies under `dir`, with blobs in `blobs` (the machine's blob store).
    pub fn new(dir: PathBuf, blobs: PathBuf) -> Repos {
        Repos {
            dir,
            blobs,
            locks: Mutex::default(),
        }
    }

    /// Where `key`'s copy is.
    pub fn path(&self, key: &RepoKey) -> PathBuf {
        let (host, owner, repo) = key.parts();
        self.dir.join(host.replace(':', "_")).join(owner).join(repo)
    }

    fn lock(&self, key: &RepoKey) -> Arc<tokio::sync::Mutex<()>> {
        self.locks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(key.clone())
            .or_default()
            .clone()
    }

    /// Answers one of the commander's steps.
    pub async fn command<B: ftll_backend::Backend>(
        &self,
        orchestrator: &crate::orchestrator::Orchestrator<B>,
        command: Command,
    ) -> Result<Reply, RpcError> {
        match command {
            Command::Autopilot { .. } => {
                Err(RpcError::bad_request("An Autopilot step needs the owning thread"))
            }
            Command::PrepareClone {
                request,
                url,
                destination,
                project,
            } => {
                let job = orchestrator
                    .prepare_clone(&request, url, destination, project)
                    .await?;
                Ok(Reply::Clone { job })
            }
            Command::FinishClone { job, source } => {
                let source = match source {
                    Ok(source) => {
                        let path = match source.bundle {
                            Some(bundle) => self.blob(&bundle.blob).await.map(Some).map_err(|e| e.message),
                            None => Ok(None),
                        };
                        path.map(|path| crate::clone::Source {
                            path,
                            branch: source.default_branch,
                        })
                    }
                    Err(why) => Err(why),
                };
                let job = orchestrator.finish_clone(job, source).await?;
                Ok(Reply::Clone { job })
            }
            Command::Heads { repo } => {
                let _turn = self.lock(&repo).lock_owned().await;
                Ok(Reply::Heads {
                    heads: self.heads(self.checkout(orchestrator, &repo).await?).await?,
                })
            }
            Command::Receive {
                repo,
                url,
                bundle,
                default_branch,
            } => {
                let _turn = self.lock(&repo).lock_owned().await;
                let target = self.checkout(orchestrator, &repo).await?;
                let path = self.receive(target, &repo, &url, bundle, default_branch).await?;
                Ok(Reply::Checkout {
                    path: path.to_string_lossy().into_owned(),
                })
            }
            Command::Send { repo, branch, not } => {
                let _turn = self.lock(&repo).lock_owned().await;
                let path = self.checkout(orchestrator, &repo).await?;
                let (commit, bundle) = self.send(path, &repo, &branch, &not).await?;
                Ok(Reply::Bundle { commit, bundle })
            }
        }
    }

    /// A user may have chosen a destination outside the managed tree. Use its registered
    /// path after a restart too, and never send a different origin's commits to the host.
    pub(crate) async fn checkout<B: ftll_backend::Backend>(
        &self,
        orchestrator: &crate::orchestrator::Orchestrator<B>,
        key: &RepoKey,
    ) -> Result<PathBuf, RpcError> {
        let projects = orchestrator
            .read(|store| store.projects())
            .await
            .map_err(|e| failed(e.to_string()))?;
        let mut matches = projects
            .into_iter()
            .filter(|p| p.repo.as_ref() == Some(key) && !p.sidebar.scratch);
        let Some(project) = matches.next() else {
            return Ok(self.path(key));
        };
        if matches.any(|p| p.path != project.path) {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                format!("More than one folder is registered for {key} on this machine"),
            ));
        }
        let path = PathBuf::from(project.path);
        if !tokio::fs::try_exists(path.join(".git"))
            .await
            .map_err(|e| failed(e.to_string()))?
        {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                "This checkout is no longer a repository",
            ));
        }
        let origin = git(&path, &["config", "--get", "remote.origin.url"])
            .await
            .map_err(failed)?;
        if RepoKey::remote(origin.trim()).as_ref() != Some(key) {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                "This checkout's origin changed",
            ));
        }
        Ok(path)
    }

    /// The commits at this copy's branch, remote-branch and tag tips; none without a copy.
    async fn heads(&self, path: PathBuf) -> Result<Vec<String>, RpcError> {
        if !tokio::fs::try_exists(path.join(".git"))
            .await
            .map_err(|e| failed(e.to_string()))?
        {
            return Ok(Vec::new());
        }
        let out = git(
            &path,
            &[
                "for-each-ref",
                "--format=%(objectname)",
                "refs/heads",
                "refs/remotes/origin",
                "refs/tags",
            ],
        )
        .await
        .map_err(failed)?;
        let mut heads: Vec<String> = out.lines().map(str::to_owned).collect();
        heads.sort();
        heads.dedup();
        heads.truncate(MAX_HEADS);
        Ok(heads)
    }

    async fn receive(
        &self,
        target: PathBuf,
        key: &RepoKey,
        url: &str,
        bundle: Option<BlobRef>,
        default_branch: Option<String>,
    ) -> Result<PathBuf, RpcError> {
        if tokio::fs::try_exists(target.join(".git"))
            .await
            .map_err(|e| failed(e.to_string()))?
        {
            self.apply_bundle(&target, key, url, bundle, default_branch, false)
                .await?;
            return Ok(target);
        }
        // A failed or interrupted first fetch must not leave an empty checkout that a retry
        // mistakes for a finished one. Stage beside the destination for an atomic rename.
        let parent = target.parent().expect("a repository has an owner").to_owned();
        let stage = tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&parent)?;
            tempfile::tempdir_in(parent)
        })
        .await
        .map_err(|e| failed(e.to_string()))?
        .map_err(|e| failed(e.to_string()))?;
        let result = self
            .apply_bundle(stage.path(), key, url, bundle, default_branch, true)
            .await;
        if let Err(error) = result {
            let _ = tokio::task::spawn_blocking(move || drop(stage)).await;
            return Err(error);
        }
        tokio::fs::rename(stage.path(), &target)
            .await
            .map_err(|e| failed(e.to_string()))?;
        let _ = stage.keep();
        Ok(target)
    }

    async fn apply_bundle(
        &self,
        path: &Path,
        key: &RepoKey,
        url: &str,
        bundle: Option<BlobRef>,
        default_branch: Option<String>,
        new: bool,
    ) -> Result<(), RpcError> {
        if new {
            git(path, &["init", "--quiet"]).await.map_err(failed)?;
            // `origin` names the upstream, so tools read true; FTLL fetches and pushes for it.
            git(path, &["remote", "add", "origin", url])
                .await
                .map_err(failed)?;
        } else {
            let existing = git(path, &["config", "--get", "remote.origin.url"])
                .await
                .map_err(failed)?;
            if existing.trim() != url && RepoKey::remote(existing.trim()).as_ref() != Some(key) {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    "This checkout's origin changed",
                ));
            }
        }
        if let Some(BlobRef { blob, .. }) = &bundle {
            let file = self.blob(blob).await?;
            git(
                path,
                &[
                    "fetch",
                    "--quiet",
                    &file.to_string_lossy(),
                    "+refs/heads/*:refs/remotes/origin/*",
                    "+refs/tags/*:refs/tags/*",
                    "+refs/ftll/pr/*:refs/ftll/pr/*",
                    "+refs/ftll/candidates/*:refs/ftll/candidates/*",
                ],
            )
            .await
            .map_err(|why| failed(format!("Couldn't take the repository's bundle: {why}")))?;
        } else if new {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                "A new copy needs a bundle to start from",
            ));
        }
        if let Some(branch) = default_branch.filter(|b| check_branch(b).is_ok()) {
            let remote = format!("refs/remotes/origin/{branch}");
            if git(path, &["rev-parse", "--verify", "--quiet", &remote])
                .await
                .is_ok()
            {
                git(path, &["symbolic-ref", "refs/remotes/origin/HEAD", &remote])
                    .await
                    .map_err(failed)?;
                if new {
                    git(path, &["checkout", "--quiet", "-B", &branch, "--track", &remote])
                        .await
                        .map_err(failed)?;
                }
            }
        }
        Ok(())
    }

    async fn send(
        &self,
        path: PathBuf,
        key: &RepoKey,
        branch: &str,
        not: &[String],
    ) -> Result<(String, Option<BlobRef>), RpcError> {
        check_branch(branch).map_err(RpcError::bad_request)?;
        if !tokio::fs::try_exists(path.join(".git"))
            .await
            .map_err(|e| failed(e.to_string()))?
        {
            return Err(RpcError::new(
                ErrorCode::NotFound,
                format!("This machine has no copy of {key}"),
            ));
        }
        let local = format!("refs/heads/{branch}");
        let commit = git(&path, &["rev-parse", "--verify", "--quiet", &local])
            .await
            .map_err(|_| RpcError::new(ErrorCode::NotFound, format!("No branch {branch} here")))?
            .trim()
            .to_owned();
        let hex = |s: &str| (7..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit());
        let mut revs = format!("{local}\n");
        // Only commits this copy knows can be left out; ask about them all at once.
        let wanted: Vec<&String> = not.iter().filter(|c| hex(c)).take(MAX_HEADS).collect();
        if !wanted.is_empty() {
            let listed: String = wanted.iter().map(|c| format!("{c}^{{commit}}\n")).collect();
            let known = git_input(&path, &["cat-file", "--batch-check=%(objectname)"], &listed)
                .await
                .map_err(failed)?;
            for line in known.lines().filter(|l| !l.ends_with("missing") && l.len() >= 40) {
                revs.push_str(&format!("^{line}\n"));
            }
        }
        let staged = self.staged().await?;
        let target = staged.to_string_lossy().into_owned();
        match git_input(&path, &["bundle", "create", "--quiet", &target, "--stdin"], &revs).await {
            Ok(_) => {
                let blobs = self.blobs.clone();
                let stored = tokio::task::spawn_blocking(move || store(&blobs, &staged))
                    .await
                    .map_err(|e| failed(e.to_string()))?
                    .map_err(|e| failed(e.to_string()))?;
                Ok((commit, Some(stored)))
            }
            // The mirror has every commit of the branch already.
            Err(why) if why.contains("empty bundle") => {
                let _ = tokio::fs::remove_file(&staged).await;
                Ok((commit, None))
            }
            Err(why) => {
                let _ = tokio::fs::remove_file(&staged).await;
                Err(failed(format!("Couldn't bundle {branch}: {why}")))
            }
        }
    }

    async fn blob(&self, blob: &BlobId) -> Result<PathBuf, RpcError> {
        let file = self.blobs.join(blob.as_str());
        if tokio::fs::metadata(&file).await.is_ok_and(|m| m.is_file()) {
            Ok(file)
        } else {
            Err(RpcError::new(
                ErrorCode::Conflict,
                "the repository's bundle hasn't arrived",
            ))
        }
    }

    async fn staged(&self) -> Result<PathBuf, RpcError> {
        let dir = self.blobs.join("tmp");
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|e| failed(e.to_string()))?;
        Ok(dir.join(format!("repos-{}", uuid::Uuid::new_v4().simple())))
    }
}

/// A branch name git takes, with no way out of `refs/heads/`.
fn check_branch(branch: &str) -> Result<(), String> {
    if ftll_protocol::repos::branch_ok(branch) {
        Ok(())
    } else {
        Err(format!("{branch} isn't a branch name FTLL pushes"))
    }
}

/// Hashes `file` into the blob store `blobs` (moving it), returning its id and size. Blocking.
fn store(blobs: &Path, file: &Path) -> std::io::Result<BlobRef> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut reader = std::fs::File::open(file)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut size = 0u64;
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        size += read as u64;
        hasher.update(&buffer[..read]);
    }
    let hex: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let blob = BlobId::parse(&hex).expect("a sha-256 digest");
    let target = blobs.join(blob.as_str());
    if target.exists() {
        std::fs::remove_file(file)?;
    } else {
        std::fs::rename(file, target)?;
    }
    Ok(BlobRef { blob, size })
}

pub(crate) async fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    git_input(dir, args, "").await
}

/// Runs `git args` in `dir` with `input` on its stdin, no prompt, under a deadline.
async fn git_input(dir: &Path, args: &[&str], input: &str) -> Result<String, String> {
    use tokio::io::AsyncWriteExt;
    let mut child = tokio::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("couldn't run git: {e}"))?;
    let mut stdin = child.stdin.take().expect("piped");
    let input = input.to_owned();
    let writer = tokio::spawn(async move {
        let _ = stdin.write_all(input.as_bytes()).await;
    });
    let out = tokio::time::timeout(DEADLINE, child.wait_with_output())
        .await
        .map_err(|_| format!("git {} took too long", args[0]))?
        .map_err(|e| format!("couldn't run git: {e}"))?;
    let _ = writer.await;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let line = err
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim();
        Err(format!("git {} failed: {line}", args[0]))
    }
}

/// The `meta` key set once [`migrate`] has looked at this machine's projects.
const MIGRATED: &str = "repos.migrated";

/// Once per machine, as it first runs with repos (G1): records what each project from before is,
/// as git goes. A repository gets its remote and name; a folder that isn't one is marked so, and
/// takes no new thread until it is made one. Scratch projects are the Commander's and are left
/// alone. Later projects are looked at as they are added.
pub async fn migrate<B: ftll_backend::Backend>(orchestrator: &Arc<crate::orchestrator::Orchestrator<B>>) {
    let done = orchestrator
        .read(|store| {
            store
                .conn()
                .query_row("SELECT value FROM meta WHERE key = ?1", [MIGRATED], |row| {
                    row.get::<_, String>(0)
                })
                .is_ok()
        })
        .await;
    if done {
        return;
    }
    let projects = match orchestrator.read(|store| store.projects()).await {
        Ok(projects) => projects,
        Err(error) => {
            tracing::warn!(%error, "couldn't read the projects to look at them as repositories");
            return;
        }
    };
    for project in projects.iter().filter(|p| !p.sidebar.scratch && p.git.is_none()) {
        if let Err(error) = orchestrator.reinspect(&project.id).await {
            tracing::warn!(project = %project.id, %error, "couldn't look at a project as a repository");
        }
    }
    let marked = orchestrator
        .with(|inner, _| {
            inner.store.conn().execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, '1')",
                [MIGRATED],
            )
        })
        .await;
    if let Err(error) = marked {
        tracing::warn!(%error, "couldn't note that the projects were looked at");
    }
}
