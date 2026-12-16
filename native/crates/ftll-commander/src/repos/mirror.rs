//! The commander's mirrors: one bare repository per [`RepoKey`], the only copy that talks to the
//! host (docs/REPOS.md §2.2). Fetches are on demand and coalesced per repository: one at a time,
//! a fetch that finished after a caller asked (or within [`FRESH`]) answers it, and at most
//! [`MAX_FETCHES`] run across repositories. A failed fetch backs off and the mirror keeps serving
//! what it has.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ftll_protocol::repos::RepoKey;
use tokio::sync::Semaphore;

/// A fetch this recent answers a caller without asking the host again.
pub const FRESH: Duration = Duration::from_secs(30);
/// Fetches running at once across repositories: GitHub asks for serial requests.
pub const MAX_FETCHES: usize = 2;
/// The longest one git command may take.
const GIT_DEADLINE: Duration = Duration::from_secs(10 * 60);
/// The first wait after a failed fetch, doubling to [`BACKOFF_MAX`].
const BACKOFF: Duration = Duration::from_secs(60);
const BACKOFF_MAX: Duration = Duration::from_secs(30 * 60);
const PULLS: &str = "+refs/pull/*/head:refs/remotes/origin/pr/*";
/// Where the mirrors live, under the commander's data folder.
pub const FOLDER: &str = "repos";

/// How a fetch was answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fetched {
    /// This call asked the host.
    Fetched,
    /// A fetch that finished after this call asked, or within [`FRESH`], answered it.
    Joined,
}

#[derive(Default)]
pub(crate) struct State {
    /// When the last fetch that worked finished.
    fetched_at: Option<Instant>,
    /// The last failure: when to try again, how long the next wait is, and why.
    failed: Option<(Instant, Duration, String)>,
}

// A fetch is a hint. Only tips read after the last API snapshot can invalidate it.
// Limit the index on large forges. The regular observations cover the rest.
#[derive(Clone, Default)]
pub(super) struct Heads(Arc<Mutex<HashMap<RepoKey, Tips>>>);

struct Tips {
    at: i64,
    pulls: HashMap<u64, String>,
}

impl Heads {
    pub(super) fn moved(&self, key: &RepoKey, number: u64, previous: &str, since: i64) -> bool {
        lock(&self.0)
            .get(key)
            .is_some_and(|tips| tips.at > since && tips.pulls.get(&number).is_some_and(|tip| tip != previous))
    }

    pub(super) async fn record(&self, key: &RepoKey, path: &Path, at: i64) {
        let Ok(list) = git(
            path,
            &[
                "for-each-ref",
                "--count=8192",
                "--sort=-version:refname",
                "--format=%(refname:strip=4) %(objectname)",
                "refs/remotes/origin/pr",
            ],
        )
        .await
        else {
            return;
        };
        let pulls = list
            .lines()
            .filter_map(|line| {
                let (number, tip) = line.split_once(' ')?;
                Some((number.parse().ok()?, tip.to_owned()))
            })
            .collect();
        let mut all = lock(&self.0);
        all.retain(|_, tips| tips.at > at - 30 * 60_000);
        all.insert(key.clone(), Tips { at, pulls });
    }
}

/// Every mirror on this commander.
pub struct Mirrors {
    dir: PathBuf,
    pub(super) heads: Heads,
    repos: Mutex<HashMap<RepoKey, Arc<tokio::sync::Mutex<State>>>>,
    placements: Mutex<HashMap<RepoKey, Arc<tokio::sync::Mutex<()>>>>,
    slots: Semaphore,
    /// Fetches sent to a host, for tests and the doctor.
    asked: AtomicU64,
    /// For tests: the `upload-pack` a mirror runs on its upstream, to count what the host sees.
    upload_pack: Mutex<Option<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Mirrors {
    pub fn new(data: &Path) -> Mirrors {
        Mirrors {
            dir: data.join(FOLDER),
            heads: Heads::default(),
            repos: Mutex::default(),
            placements: Mutex::default(),
            slots: Semaphore::new(MAX_FETCHES),
            asked: AtomicU64::new(0),
            upload_pack: Mutex::default(),
        }
    }

    /// Where `key`'s mirror is: `<data>/repos/<host>/<owner>/<repo>.git`.
    pub fn path(&self, key: &RepoKey) -> PathBuf {
        let (host, owner, repo) = key.parts();
        // A port stays in the key (`host:2222`); a colon is a poor folder name on some systems.
        self.dir
            .join(host.replace(':', "_"))
            .join(owner)
            .join(format!("{repo}.git"))
    }

    /// Fetches the host asked for since this commander started.
    pub fn asked(&self) -> u64 {
        self.asked.load(Ordering::SeqCst)
    }

    #[doc(hidden)]
    /// For tests: run `program` as the upstream's `git-upload-pack`, to count fetches.
    pub fn set_upload_pack(&self, program: Option<String>) {
        *lock(&self.upload_pack) = program;
    }

    pub(super) fn placement(&self, key: &RepoKey) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.placements).entry(key.clone()).or_default().clone()
    }

    pub(crate) fn state(&self, key: &RepoKey) -> Arc<tokio::sync::Mutex<State>> {
        lock(&self.repos).entry(key.clone()).or_default().clone()
    }

    /// The caller already has a checkout. Don't block it on a host that is down.
    pub(super) async fn refresh_existing(&self, key: &RepoKey, url: &str) {
        if tokio::fs::try_exists(self.path(key).join("HEAD"))
            .await
            .unwrap_or(false)
        {
            let _ = self.fetch(key, url).await;
        }
    }

    /// Brings `key`'s mirror up to date with `url`, creating it the first time; coalesced as the
    /// module says. An error says why the host couldn't be reached; the mirror keeps what it had.
    pub async fn fetch(&self, key: &RepoKey, url: &str) -> Result<Fetched, String> {
        self.fetch_inner(key, url, false).await
    }

    /// As [`Mirrors::fetch`], but a fetch that finished before this call doesn't answer it: the
    /// user pressed Refresh. Still one at a time, so a burst of presses is one fetch.
    pub async fn refresh(&self, key: &RepoKey, url: &str) -> Result<Fetched, String> {
        self.fetch_inner(key, url, true).await
    }

    async fn fetch_inner(&self, key: &RepoKey, url: &str, now: bool) -> Result<Fetched, String> {
        let asked = Instant::now();
        let state = self.state(key);
        // One fetch per repository at a time: a caller that waits here is answered by the one
        // that ran meanwhile.
        let mut state = state.lock().await;
        if let Some(at) = state.fetched_at
            && (at >= asked || (!now && at.elapsed() < FRESH))
        {
            return Ok(Fetched::Joined);
        }
        if let Some((until, _, why)) = &state.failed
            && Instant::now() < *until
            && !now
        {
            return Err(why.clone());
        }
        let _slot = self
            .slots
            .acquire()
            .await
            .map_err(|_| "the construct is stopping".to_owned())?;
        self.asked.fetch_add(1, Ordering::SeqCst);
        let upload_pack = lock(&self.upload_pack).clone();
        let started = ftll_store::now();
        match update(
            &self.path(key),
            url,
            upload_pack.as_deref(),
            key.parts().0 == "github.com",
        )
        .await
        {
            Ok(()) => {
                if key.parts().0 == "github.com" {
                    self.heads.record(key, &self.path(key), started).await;
                }
                state.fetched_at = Some(Instant::now());
                state.failed = None;
                Ok(Fetched::Fetched)
            }
            Err(why) => {
                let wait = state
                    .failed
                    .as_ref()
                    .map_or(BACKOFF, |(_, last, _)| (*last * 2).min(BACKOFF_MAX));
                tracing::warn!(repo = %key, %why, "a mirror's fetch failed");
                state.failed = Some((Instant::now() + wait, wait, why.clone()));
                Err(why)
            }
        }
    }

    /// `key`'s branches and tags in its mirror, as `(ref, commit)`.
    pub async fn refs(&self, key: &RepoKey) -> Result<Vec<(String, String)>, String> {
        let out = git(
            &self.path(key),
            &[
                "for-each-ref",
                "--format=%(refname) %(objectname)",
                "refs/heads",
                "refs/tags",
            ],
        )
        .await?;
        Ok(out
            .lines()
            .filter_map(|line| line.split_once(' '))
            .map(|(name, oid)| (name.to_owned(), oid.to_owned()))
            .collect())
    }
}

/// Creates the mirror at `path` if it isn't there (a bare clone, so its HEAD names the upstream's
/// default branch), points it at `url`, and fetches.
async fn update(path: &Path, url: &str, upload_pack: Option<&str>, github: bool) -> Result<(), String> {
    if !tokio::fs::try_exists(path.join("HEAD"))
        .await
        .map_err(|error| error.to_string())?
    {
        let parent = path.parent().unwrap_or(path);
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("making the mirror's folder: {e}"))?;
        let mut args = vec!["clone", "--bare", "--quiet"];
        // Clone already maps branches. Add only PR heads here so the first
        // upload-pack includes them without also downloading test merges.
        let heads = format!("remote.origin.fetch={PULLS}");
        if github {
            args.extend(["--config", &heads]);
        }
        if let Some(program) = upload_pack {
            args.extend(["--upload-pack", program]);
        }
        let target = path.to_string_lossy().into_owned();
        args.extend([url, target.as_str()]);
        git(parent, &args).await?;
        git(
            path,
            &[
                "config",
                "--add",
                "remote.origin.fetch",
                "+refs/heads/*:refs/heads/*",
            ],
        )
        .await?;
        git(
            path,
            &[
                "config",
                "--add",
                "remote.origin.fetch",
                "+refs/tags/*:refs/tags/*",
            ],
        )
        .await?;
        // A mirror is read by bundles, never checked out; nothing should repack it mid-read.
        git(path, &["config", "gc.auto", "0"]).await?;
        if let Some(program) = upload_pack {
            git(path, &["config", "remote.origin.uploadpack", program]).await?;
        }
        return Ok(());
    }
    git(path, &["config", "remote.origin.url", url]).await?;
    if github {
        // Upgrade existing mirrors in the same fetch. Preserve branches and tags.
        git(
            path,
            &[
                "config",
                "--replace-all",
                "remote.origin.fetch",
                PULLS,
                r"^\+refs/pull/",
            ],
        )
        .await?;
    }
    match upload_pack {
        Some(program) => {
            git(path, &["config", "remote.origin.uploadpack", program]).await?;
        }
        None => {
            // Unset fails when it isn't set; that's fine.
            let _ = git(path, &["config", "--unset", "remote.origin.uploadpack"]).await;
        }
    };
    git(path, &["fetch", "--prune", "--quiet", "origin"]).await?;
    Ok(())
}

impl Mirrors {
    /// The upstream's default branch, as the mirror's HEAD names it.
    pub async fn default_branch(&self, key: &RepoKey) -> Option<String> {
        git(&self.path(key), &["symbolic-ref", "--short", "HEAD"])
            .await
            .ok()
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
    }

    /// A bundle at `file` of `key`'s branches and tags without what `have` (commits a machine
    /// holds) reaches. `false` when the machine lacks nothing.
    pub(super) async fn bundle_for(
        &self,
        key: &RepoKey,
        have: &[String],
        file: &Path,
        extra: Option<&str>,
    ) -> Result<bool, String> {
        let path = self.path(key);
        // Only commits the mirror knows can be left out; ask about them all at once.
        let known = if have.is_empty() {
            Vec::new()
        } else {
            let listed = have
                .iter()
                .map(|h| format!("{h}^{{commit}}\n"))
                .collect::<String>();
            let out = git_input(&path, &["cat-file", "--batch-check=%(objectname)"], &listed).await?;
            out.lines()
                .filter(|line| !line.ends_with("missing") && line.len() >= 40)
                .map(str::to_owned)
                .collect()
        };
        let mut revs = String::from("--branches\n--tags\n");
        if let Some(reference) = extra {
            revs.push_str(reference);
            revs.push('\n');
        }
        for commit in &known {
            revs.push_str(&format!("^{commit}\n"));
        }
        let target = file.to_string_lossy().into_owned();
        match git_input(&path, &["bundle", "create", "--quiet", &target, "--stdin"], &revs).await {
            Ok(_) => Ok(true),
            Err(why) if why.contains("empty bundle") => Ok(false),
            Err(why) => Err(why),
        }
    }
}

/// [`git`] with `input` on its stdin.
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
    let out = tokio::time::timeout(GIT_DEADLINE, child.wait_with_output())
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

/// Runs `git args` in `dir` with no prompt, under a deadline; its stdout, or why it failed.
pub(crate) async fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let run = tokio::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(GIT_DEADLINE, run)
        .await
        .map_err(|_| {
            format!(
                "git {} took longer than {} minutes",
                args[0],
                GIT_DEADLINE.as_secs() / 60
            )
        })?
        .map_err(|e| format!("couldn't run git: {e}"))?;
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
