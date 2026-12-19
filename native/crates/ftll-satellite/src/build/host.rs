//! This machine as a build host: one bare mirror per project, a work tree per slot, and each
//! build's run with its log and artifacts.
//!
//! On disk, under `<data>/builds`:
//! - `projects/<project>/repo.git`: the mirror. Each synced commit keeps a ref
//!   (`refs/ftll/synced/<commit>`), the newest 32 of them, which are the commits `have` reports so
//!   the next bundle leaves them out.
//! - `projects/<project>/slot-<n>`: a work tree of the mirror. Syncing checks the commit out,
//!   cleans untracked files but not ignored ones (`git clean -ffd`, no `-x`), so build outputs
//!   (`target/`, `DerivedData`, `node_modules`) stay as the cache; then applies the dirty diff and
//!   unpacks the untracked files.
//! - `runs/<build>/`: `start.json` (what the commander sent), `log` (the command's stdout and
//!   stderr, with FTLL's own lines), and `result.json` once it has ended, written atomically. A
//!   start for a build that has a folder here is answered from it, so a resent start runs once; a
//!   folder with no result and no live run is a build this machine's FTLL stopped during, and
//!   reads as failed with that said.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ftll_link::{Link, LinkError};
use ftll_protocol::build::{
    HostStatus, MAX_ARTIFACT, MAX_ARTIFACT_FILES, MAX_ARTIFACTS_TOTAL, Start, relative,
};
use ftll_protocol::fleet::Artifact;
use ftll_protocol::lane::{BlobId, LaneKind};
use ftll_protocol::{ErrorCode, ProjectId, RpcError};
use tokio::sync::watch;

use super::{pack, tree};
use crate::git::run::git;

/// How long a stop waits after SIGTERM before SIGKILL.
const STOP_GRACE: Duration = Duration::from_secs(10);
/// How often a watcher looks for new log bytes while the command runs.
const TAIL_EVERY: Duration = Duration::from_millis(150);
/// Synced commits a mirror keeps refs for.
const KEEP_SYNCED: usize = 32;
/// The most entries an artifact search looks at.
const MAX_WALK: usize = 500_000;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn io_reset(error: std::io::Error) -> LinkError {
    LinkError::lane_reset(error.to_string())
}

fn slow(command: crate::git::run::Git<'_>) -> crate::git::run::Git<'_> {
    command.deadline(Duration::from_secs(600))
}

fn check_id(build: &str) -> Result<(), RpcError> {
    let ok = !build.is_empty()
        && build.len() <= 64
        && build
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    ok.then_some(())
        .ok_or_else(|| RpcError::new(ErrorCode::BadRequest, format!("{build} isn't a build id")))
}

/// A project's folder name: its id when that is plain, else a hash of it.
fn folder_of(project: &ProjectId) -> String {
    let id = project.as_str();
    if !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        id.to_owned()
    } else {
        use sha2::{Digest, Sha256};
        Sha256::digest(id.as_bytes())
            .iter()
            .take(16)
            .map(|b| format!("{b:02x}"))
            .collect()
    }
}

/// One build running here.
struct Live {
    /// Ends when the build does, with its result.
    done: watch::Sender<Option<HostStatus>>,
    /// Asked to stop.
    stop: watch::Sender<bool>,
}

pub struct Host {
    dir: PathBuf,
    blobs: PathBuf,
    live: Mutex<HashMap<String, Arc<Live>>>,
    /// One sync at a time per project: they share its mirror.
    mirrors: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl Host {
    /// Includes a build from its claim until its result is on disk.
    pub(crate) fn running(&self) -> usize {
        lock(&self.live).len()
    }

    pub fn new(dir: PathBuf, blobs: PathBuf) -> Self {
        Self {
            dir,
            blobs,
            live: Mutex::default(),
            mirrors: Mutex::default(),
        }
    }

    fn run_dir(&self, build: &str) -> PathBuf {
        self.dir.join("runs").join(build)
    }

    fn project_dir(&self, project: &ProjectId) -> PathBuf {
        self.dir.join("projects").join(folder_of(project))
    }

    fn mirror_lock(&self, project: &ProjectId) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.mirrors).entry(folder_of(project)).or_default().clone()
    }

    /// Whether the mirror of `project` has `commit`, and the newest commits it synced.
    pub async fn have(&self, project: &ProjectId, commit: &str) -> Result<(bool, Vec<String>), RpcError> {
        let mirror = self.project_dir(project).join("repo.git");
        if !tokio::fs::try_exists(mirror.join("HEAD")).await.unwrap_or(false) {
            return Ok((false, Vec::new()));
        }
        let has = git(&mirror, ["cat-file", "-e", &format!("{commit}^{{commit}}")])
            .output()
            .await
            .is_ok();
        let heads = git(
            &mirror,
            [
                "for-each-ref",
                "--sort=-committerdate",
                "--count=16",
                "--format=%(objectname)",
                "refs/ftll/synced",
            ],
        )
        .output()
        .await
        .map_err(RpcError::internal)?;
        Ok((has, heads.lines().map(str::to_owned).collect()))
    }

    /// Starts `start`, or answers for the run of it this machine has.
    pub async fn start(self: &Arc<Self>, start: Start) -> Result<HostStatus, RpcError> {
        self.start_on(start, None).await
    }

    pub(super) async fn start_on(
        self: &Arc<Self>,
        start: Start,
        link: Option<Link>,
    ) -> Result<HostStatus, RpcError> {
        check_id(&start.build)?;
        start
            .spec
            .check()
            .map_err(|why| RpcError::new(ErrorCode::BadRequest, why))?;
        let run = self.run_dir(&start.build);
        // The map claims a build among requests now; its folder, across restarts.
        let claimed = {
            let mut live = lock(&self.live);
            !live.contains_key(&start.build)
                && live
                    .insert(
                        start.build.clone(),
                        Arc::new(Live {
                            done: watch::channel(None).0,
                            stop: watch::channel(false).0,
                        }),
                    )
                    .is_none()
        };
        if !claimed {
            return self.status(&start.build).await;
        }
        let made = async {
            tokio::fs::create_dir_all(self.dir.join("runs")).await?;
            tokio::fs::create_dir(&run).await?;
            tokio::fs::write(run.join("start.json"), serde_json::to_vec(&start)?).await?;
            tokio::fs::File::create(run.join("log")).await?;
            Ok::<_, std::io::Error>(())
        }
        .await;
        if let Err(error) = made {
            lock(&self.live).remove(&start.build);
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                return self.status(&start.build).await;
            }
            return Err(RpcError::internal(error));
        }
        let host = self.clone();
        let build = start.build.clone();
        let id = build.clone();
        tokio::spawn(async move {
            let result = host.execute(&start, link.as_ref()).await;
            let path = host.run_dir(&build);
            let bytes = serde_json::to_vec(&result).unwrap_or_default();
            let written = tokio::task::spawn_blocking(move || {
                let temp = path.join("result.json.tmp");
                std::fs::write(&temp, bytes)?;
                std::fs::rename(&temp, path.join("result.json"))
            })
            .await;
            if !matches!(written, Ok(Ok(()))) {
                tracing::error!(%build, "could not record a build's result");
            }
            if let Some(live) = lock(&host.live).remove(&build) {
                live.done.send_replace(Some(result));
            }
        });
        self.status(&id).await
    }

    /// Where `build` is.
    pub async fn status(&self, build: &str) -> Result<HostStatus, RpcError> {
        check_id(build)?;
        let run = self.run_dir(build);
        let log_len = tokio::fs::metadata(run.join("log"))
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        if let Some(live) = lock(&self.live).get(build).cloned() {
            if let Some(done) = live.done.borrow().clone() {
                return Ok(done);
            }
            return Ok(HostStatus {
                build: build.to_owned(),
                running: true,
                exit_code: None,
                error: None,
                cancelled: *live.stop.borrow(),
                log_len,
                artifacts: Vec::new(),
            });
        }
        match tokio::fs::read(run.join("result.json")).await {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(RpcError::internal),
            Err(_) if tokio::fs::try_exists(&run).await.unwrap_or(false) => Ok(HostStatus {
                build: build.to_owned(),
                running: false,
                exit_code: None,
                error: Some("This machine's FTLL stopped during the build.".into()),
                cancelled: false,
                log_len,
                artifacts: Vec::new(),
            }),
            Err(_) => Err(RpcError::new(
                ErrorCode::NotFound,
                format!("No build {build} on this machine."),
            )),
        }
    }

    /// Where `build` is once it has ended, waiting for it if it runs here now.
    pub async fn wait(&self, build: &str) -> Result<HostStatus, RpcError> {
        let done = lock(&self.live).get(build).map(|live| live.done.subscribe());
        if let Some(mut done) = done {
            let _ = done.wait_for(Option::is_some).await;
        }
        self.status(build).await
    }

    /// Asks `build` to stop.
    pub async fn stop(&self, build: &str) -> Result<HostStatus, RpcError> {
        if let Some(live) = lock(&self.live).get(build).cloned() {
            live.stop.send_replace(true);
        }
        self.status(build).await
    }

    /// Opens a lane on `link` carrying `build`'s log from `after` until it has ended.
    pub async fn watch(
        self: &Arc<Self>,
        link: &Link,
        build: &str,
        after: u64,
    ) -> Result<ftll_protocol::lane::LaneTicket, RpcError> {
        // Its status says whether it is known at all.
        self.status(build).await?;
        let (ticket, pending) = link.open_lane(LaneKind::Tail, None).map_err(RpcError::internal)?;
        let host = self.clone();
        let build = build.to_owned();
        tokio::spawn(async move {
            let Ok(lane) = pending.accepted().await else {
                return;
            };
            if let Err(error) = host.tail(lane, &build, after).await {
                tracing::debug!(%build, %error, "a build log's lane ended early");
            }
        });
        Ok(ticket)
    }

    async fn tail(&self, mut lane: ftll_link::Lane, build: &str, mut at: u64) -> Result<(), LinkError> {
        use tokio::io::{AsyncReadExt, AsyncSeekExt};
        let path = self.run_dir(build).join("log");
        let done = lock(&self.live).get(build).map(|live| live.done.subscribe());
        let mut buffer = vec![0u8; ftll_protocol::lane::DATA_CHUNK];
        loop {
            // Whether it had ended before this read: then what the read finds is all there is.
            let ended = done.as_ref().is_none_or(|done| done.borrow().is_some());
            let mut file = tokio::fs::File::open(&path).await.map_err(io_reset)?;
            file.seek(std::io::SeekFrom::Start(at)).await.map_err(io_reset)?;
            loop {
                let read = file.read(&mut buffer).await.map_err(io_reset)?;
                if read == 0 {
                    break;
                }
                lane.send(&buffer[..read]).await?;
                at += read as u64;
            }
            if ended {
                return lane.finish();
            }
            if let Some(mut done) = done.clone() {
                let _ = tokio::time::timeout(TAIL_EVERY, done.changed()).await;
            }
        }
    }

    /// Syncs and runs `start`, returning how it ended.
    async fn execute(&self, start: &Start, link: Option<&Link>) -> HostStatus {
        let run = self.run_dir(&start.build);
        let log = run.join("log");
        let note = |text: String| {
            let log = log.clone();
            async move {
                use tokio::io::AsyncWriteExt;
                if let Ok(mut file) = tokio::fs::OpenOptions::new().append(true).open(&log).await {
                    let _ = file.write_all(format!("[ftll] {text}\n").as_bytes()).await;
                    // A tokio file writes in the background until flushed.
                    let _ = file.flush().await;
                }
            }
        };
        let ended =
            |exit_code: Option<i32>, error: Option<String>, cancelled: bool, artifacts: Vec<Artifact>| {
                let log = log.clone();
                let build = start.build.clone();
                async move {
                    HostStatus {
                        build,
                        running: false,
                        exit_code,
                        error,
                        cancelled,
                        log_len: tokio::fs::metadata(&log).await.map(|m| m.len()).unwrap_or(0),
                        artifacts,
                    }
                }
            };
        let stop = lock(&self.live)
            .get(&start.build)
            .map(|live| live.stop.subscribe());
        let Some(mut stop) = stop else {
            return ended(
                None,
                Some("The build was lost before it started.".into()),
                false,
                Vec::new(),
            )
            .await;
        };
        let short = &start.commit[..start.commit.len().min(12)];
        note(format!("syncing {short} into slot {}", start.slot)).await;
        let began = Instant::now();
        let slot = match self.sync(start).await {
            Ok(slot) => slot,
            Err(error) => {
                note(format!("sync failed: {}", error.message)).await;
                return ended(
                    None,
                    Some(format!("The code couldn't be synced: {}", error.message)),
                    false,
                    Vec::new(),
                )
                .await;
            }
        };
        note(format!("synced in {:.1}s", began.elapsed().as_secs_f64())).await;
        if *stop.borrow() {
            note("cancelled before it ran".into()).await;
            return ended(None, None, true, Vec::new()).await;
        }
        let cwd = match &start.spec.dir {
            Some(dir) => slot.join(dir),
            None => slot.clone(),
        };
        note(format!("$ {}", start.spec.command)).await;
        let began = Instant::now();
        let outcome = if start.spec.has_secrets() {
            super::secret::build(start, &cwd, &log, link, stop).await
        } else {
            run_command(start, &cwd, &log, &mut stop).await
        };
        let (exit_code, error, cancelled) = match outcome {
            Ok(Exit::Code(code)) => {
                note(format!(
                    "exited with {code} in {:.1}s",
                    began.elapsed().as_secs_f64()
                ))
                .await;
                (Some(code), None, false)
            }
            Ok(Exit::Signal) => {
                note("ended by a signal".into()).await;
                (None, Some("The command was ended by a signal.".into()), false)
            }
            Ok(Exit::Stopped) => {
                note("cancelled".into()).await;
                (None, None, true)
            }
            Ok(Exit::TimedOut) => {
                let why = format!(
                    "The build ran past its timeout of {} seconds.",
                    start.spec.timeout_secs
                );
                note(why.clone()).await;
                (None, Some(why), false)
            }
            Err(error) => {
                note(format!("couldn't run: {error}")).await;
                (None, Some(format!("The command couldn't start: {error}")), false)
            }
        };
        let artifacts = if cancelled || start.spec.artifacts.is_empty() {
            Vec::new()
        } else {
            let (slot, globs, blobs) = (slot.clone(), start.spec.artifacts.clone(), self.blobs.clone());
            match tokio::task::spawn_blocking(move || collect(&slot, &globs, &blobs)).await {
                Ok(Ok((artifacts, notes))) => {
                    for line in notes {
                        note(line).await;
                    }
                    artifacts
                }
                Ok(Err(error)) => {
                    note(format!("artifacts: {error}")).await;
                    Vec::new()
                }
                Err(error) => {
                    note(format!("artifacts: {error}")).await;
                    Vec::new()
                }
            }
        };
        if !artifacts.is_empty() {
            note(match artifacts.len() {
                1 => "kept 1 artifact".to_owned(),
                n => format!("kept {n} artifacts"),
            })
            .await;
        }
        ended(exit_code, error, cancelled, artifacts).await
    }

    /// The slot's work tree at the build's tree.
    async fn sync(&self, start: &Start) -> Result<PathBuf, RpcError> {
        let project = self.project_dir(&start.project);
        let mirror = project.join("repo.git");
        let slot = project.join(format!("slot-{}", start.slot));
        let guard = self.mirror_lock(&start.project);
        let _held = guard.lock().await;
        if !tokio::fs::try_exists(mirror.join("HEAD")).await.unwrap_or(false) {
            tokio::fs::create_dir_all(&mirror)
                .await
                .map_err(RpcError::internal)?;
            git(&mirror, ["init", "--bare", "--quiet"])
                .output()
                .await
                .map_err(RpcError::internal)?;
        }
        let synced = format!("refs/ftll/synced/{}", start.commit);
        if let Some(bundle) = &start.bundle {
            let file = self.blobs.join(bundle.as_str());
            let refspec = format!("+refs/ftll/build/{}:{synced}", start.build);
            slow(git(
                &mirror,
                ["fetch", "--quiet", "--no-tags", &file.to_string_lossy(), &refspec],
            ))
            .output()
            .await
            .map_err(|error| RpcError::internal(format!("the bundle didn't apply: {error}")))?;
        }
        if git(
            &mirror,
            ["cat-file", "-e", &format!("{}^{{commit}}", start.commit)],
        )
        .output()
        .await
        .is_err()
        {
            return Err(RpcError::internal(format!(
                "this machine doesn't have commit {}",
                start.commit
            )));
        }
        git(&mirror, ["update-ref", &synced, &start.commit])
            .output()
            .await
            .map_err(RpcError::internal)?;
        // Only the newest synced commits keep refs.
        if let Ok(old) = git(
            &mirror,
            [
                "for-each-ref",
                "--sort=-committerdate",
                "--format=%(refname)",
                "refs/ftll/synced",
            ],
        )
        .output()
        .await
        {
            for name in old.lines().skip(KEEP_SYNCED) {
                let _ = git(&mirror, ["update-ref", "-d", name]).output().await;
            }
        }
        let fresh = !tokio::fs::try_exists(slot.join(".git")).await.unwrap_or(false);
        if fresh {
            let _ = tokio::fs::remove_dir_all(&slot).await;
            let _ = git(&mirror, ["worktree", "prune"]).output().await;
            slow(git(
                &mirror,
                [
                    "worktree",
                    "add",
                    "--force",
                    "--detach",
                    &slot.to_string_lossy(),
                    &start.commit,
                ],
            ))
            .output()
            .await
            .map_err(RpcError::internal)?;
        } else {
            slow(git(
                &slot,
                ["checkout", "--force", "--quiet", "--detach", &start.commit],
            ))
            .output()
            .await
            .map_err(RpcError::internal)?;
            slow(git(&slot, ["clean", "-ffdq"]))
                .output()
                .await
                .map_err(RpcError::internal)?;
        }
        if let Some(diff) = &start.diff {
            let file = self.blobs.join(diff.as_str());
            slow(git(
                &slot,
                [
                    "apply",
                    "--binary",
                    "--whitespace=nowarn",
                    &file.to_string_lossy(),
                ],
            ))
            .output()
            .await
            .map_err(|error| RpcError::internal(format!("the uncommitted changes didn't apply: {error}")))?;
        }
        if let Some(untracked) = &start.untracked {
            let (file, root) = (self.blobs.join(untracked.as_str()), slot.clone());
            tokio::task::spawn_blocking(move || {
                let mut reader = std::io::BufReader::new(std::fs::File::open(file)?);
                pack::unpack(&root, &mut reader)
            })
            .await
            .map_err(RpcError::internal)?
            .map_err(|error| RpcError::internal(format!("the untracked files didn't unpack: {error}")))?;
        }
        Ok(slot)
    }

    /// The blobs a start names that this machine lacks.
    pub fn missing(&self, blobs: &[&BlobId]) -> Vec<BlobId> {
        blobs
            .iter()
            .filter(|blob| !self.blobs.join(blob.as_str()).is_file())
            .map(|blob| (*blob).clone())
            .collect()
    }
}

pub(super) enum Exit {
    Code(i32),
    Signal,
    Stopped,
    TimedOut,
}

/// Runs the build's command in `cwd`, its output appended to `log`, until it ends, its timeout
/// passes or `stop` says so; the whole process group goes then.
async fn run_command(
    start: &Start,
    cwd: &Path,
    log: &Path,
    stop: &mut watch::Receiver<bool>,
) -> std::io::Result<Exit> {
    if !cwd.is_dir() {
        return Err(std::io::Error::other(format!(
            "{} isn't a folder in the checkout",
            start.spec.dir.as_deref().unwrap_or(".")
        )));
    }
    let out = std::fs::OpenOptions::new().append(true).open(log)?;
    let err = out.try_clone()?;
    #[cfg(unix)]
    let mut command = {
        let mut command = tokio::process::Command::new("sh");
        command.arg("-c").arg(&start.spec.command).process_group(0);
        command
    };
    #[cfg(windows)]
    let mut command = {
        let mut command = tokio::process::Command::new("cmd");
        command.arg("/C").arg(&start.spec.command);
        command
    };
    command
        .current_dir(cwd)
        .envs(start.spec.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .env("FTLL_BUILD", &start.build)
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err)
        .kill_on_drop(true);
    let mut child = command.spawn()?;
    let group = child.id();
    let deadline = tokio::time::sleep(Duration::from_secs(start.spec.timeout_secs));
    tokio::pin!(deadline);
    let why = loop {
        tokio::select! {
            status = child.wait() => {
                let status = status?;
                return Ok(match status.code() {
                    Some(code) => Exit::Code(code),
                    None => Exit::Signal,
                });
            }
            _ = &mut deadline => break Exit::TimedOut,
            changed = stop.changed() => {
                if changed.is_err() || *stop.borrow() {
                    break Exit::Stopped;
                }
            }
        }
    };
    end_group(group, &mut child).await;
    Ok(why)
}

/// SIGTERM to the group, SIGKILL after [`STOP_GRACE`].
pub(super) async fn end_group(group: Option<u32>, child: &mut tokio::process::Child) {
    #[cfg(unix)]
    if let Some(group) = group.and_then(|g| i32::try_from(g).ok()) {
        use nix::sys::signal::{SIGKILL, SIGTERM, killpg};
        use nix::unistd::Pid;
        let _ = killpg(Pid::from_raw(group), SIGTERM);
        if tokio::time::timeout(STOP_GRACE, child.wait()).await.is_err() {
            let _ = killpg(Pid::from_raw(group), SIGKILL);
        } else {
            // The leader is gone; anything it left in the group goes too.
            let _ = killpg(Pid::from_raw(group), SIGKILL);
        }
    }
    #[cfg(not(unix))]
    let _ = group;
    let _ = child.kill().await;
}

/// The files and folders in `slot` that `globs` match, stored as blobs in `blobs`, with notes
/// for what was left out.
fn collect(slot: &Path, globs: &[String], blobs: &Path) -> std::io::Result<(Vec<Artifact>, Vec<String>)> {
    let mut set = globset::GlobSetBuilder::new();
    for glob in globs {
        relative(glob).map_err(std::io::Error::other)?;
        let glob = globset::GlobBuilder::new(glob.trim_start_matches("./"))
            .literal_separator(true)
            .build()
            .map_err(std::io::Error::other)?;
        set.add(glob);
    }
    let set = set.build().map_err(std::io::Error::other)?;
    let mut found: Vec<(String, bool)> = Vec::new();
    let mut notes = Vec::new();
    let mut seen = 0usize;
    // Start each walk at the glob's literal folder, so `target/debug/x` doesn't walk all of `src`.
    let mut roots: Vec<String> = globs
        .iter()
        .map(|glob| {
            let parts: Vec<&str> = glob.trim_start_matches("./").split('/').collect();
            let literal: Vec<&str> = parts
                .iter()
                .take(parts.len().saturating_sub(1))
                .take_while(|p| !p.contains(['*', '?', '[', '{']))
                .copied()
                .collect();
            literal.join("/")
        })
        .collect();
    roots.sort();
    roots.dedup();
    for root in roots {
        let mut stack = vec![root];
        while let Some(at) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(if at.is_empty() {
                slot.to_path_buf()
            } else {
                slot.join(&at)
            }) else {
                continue;
            };
            for entry in entries.flatten() {
                seen += 1;
                if seen > MAX_WALK {
                    notes.push(format!("stopped looking for artifacts after {MAX_WALK} files"));
                    break;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let rel = if at.is_empty() {
                    name.clone()
                } else {
                    format!("{at}/{name}")
                };
                if at.is_empty() && name == ".git" {
                    continue;
                }
                let Ok(kind) = entry.file_type() else { continue };
                if kind.is_symlink() {
                    continue;
                }
                let matched = set.is_match(&rel);
                if kind.is_dir() {
                    if matched {
                        found.push((rel, true));
                    } else {
                        stack.push(rel);
                    }
                } else if kind.is_file() && matched {
                    found.push((rel, false));
                }
            }
        }
    }
    found.sort();
    found.dedup();
    if found.len() > MAX_ARTIFACT_FILES {
        notes.push(format!(
            "kept the first {MAX_ARTIFACT_FILES} of {} artifacts",
            found.len()
        ));
        found.truncate(MAX_ARTIFACT_FILES);
    }
    if found.is_empty() {
        notes.push(format!("no files matched {}", globs.join(", ")));
    }
    let mut artifacts = Vec::new();
    let mut total = 0u64;
    std::fs::create_dir_all(blobs.join("tmp"))?;
    for (path, dir) in found {
        let staged = tree::Staged::new(blobs, "artifact")?;
        if dir {
            let files = pack::walk(slot, &path)?;
            let mut out = std::io::BufWriter::new(std::fs::File::create(staged.path())?);
            // A folder is packed relative to its parent, so placing it recreates it by name.
            let parent = Path::new(&path)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default();
            let prefix = parent.to_string_lossy().into_owned();
            let inner: Vec<String> = files
                .iter()
                .map(|f| f.strip_prefix(&format!("{prefix}/")).unwrap_or(f).to_owned())
                .collect();
            if let Err(error) = pack::pack(&slot.join(&parent), &inner, &mut out, MAX_ARTIFACT) {
                notes.push(format!("left out {path}: {error}"));
                continue;
            }
            std::io::Write::flush(&mut out)?;
        } else {
            let size = std::fs::metadata(slot.join(&path))?.len();
            if size > MAX_ARTIFACT {
                notes.push(format!("left out {path}: larger than {} MB", MAX_ARTIFACT >> 20));
                continue;
            }
            std::fs::copy(slot.join(&path), staged.path())?;
        }
        let stored = tree::store(blobs, &staged)?;
        if total + stored.size > MAX_ARTIFACTS_TOTAL {
            notes.push(format!(
                "left out {path}: the artifacts would pass {} GB",
                MAX_ARTIFACTS_TOTAL >> 30
            ));
            continue;
        }
        total += stored.size;
        artifacts.push(Artifact {
            path,
            size: stored.size,
            blob: stored.blob,
            dir,
        });
    }
    Ok((artifacts, notes))
}
