//! Cloning a repository as a new project, as a job on this machine.
//!
//! `clone.start` checks the URL and the folder, records the job (`clone_jobs`) and answers at
//! once; `git clone --progress` runs in the background, in a process group of its own, with no
//! prompts. Its progress (stage, percent, git's last line) is kept in memory and read with
//! `clone.list`. When it succeeds the folder becomes a project, as `project.add` makes one; when it
//! fails or is cancelled the folder it made is removed. Each job's start and end are in the
//! database, so a satellite that restarts mid-clone ends that job as failed and removes its
//! folder rather than leaving half a checkout. The job id comes from the request id, so a resent
//! `clone.start` answers the same job.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ftll_backend::Backend;
use ftll_protocol::repo::{
    self, CloneJob, CloneStage, CloneState, HostRepo, MAX_CLONES, MAX_DETAIL, MAX_REPOS,
};
use ftll_protocol::{ErrorCode, Event, RequestId, RpcError};
use rusqlite::{OptionalExtension, params};
use tokio::io::AsyncReadExt;
use tokio::sync::watch;

use crate::orchestrator::{Orchestrator, internal, not_found};
use crate::store::{Batch, now};

/// The folder clones go in when the request names none: `~/Developer`.
pub const DEFAULT_PARENT: &str = "Developer";
/// How long `gh repo list` may take.
const REPOS_DEADLINE: Duration = Duration::from_secs(20);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a job holds while it runs.
struct Running {
    job: CloneJob,
    /// Set to ask the job to stop.
    cancel: watch::Sender<bool>,
    /// Becomes `true` once the job has ended and cleaned up.
    ended: watch::Receiver<bool>,
}

/// This machine's clones.
#[derive(Default)]
pub struct Clones {
    jobs: Mutex<HashMap<String, Running>>,
    config: Mutex<Config>,
    stopping: AtomicBool,
}

#[derive(Debug, Clone, Default)]
pub struct Config {
    /// Where a clone goes when the request names no folder. `None`: `~/Developer`.
    pub parent: Option<PathBuf>,
    /// The `git` to run (tests point it elsewhere).
    pub git: Option<PathBuf>,
    /// The `gh` to ask for repositories.
    pub gh: Option<PathBuf>,
}

impl Clones {
    pub fn configure(&self, config: Config) {
        *lock(&self.config) = config;
    }

    /// Signal all workers now. A daemon restarting on this store waits for
    /// their process groups to stop before it recovers interrupted jobs.
    pub fn stop(&self) -> impl Future<Output = ()> + use<> {
        let mut ended = Vec::new();
        {
            let jobs = lock(&self.jobs);
            self.stopping.store(true, Ordering::Release);
            for running in jobs.values() {
                let _ = running.cancel.send(true);
                ended.push(running.ended.clone());
            }
        }
        async move {
            for mut worker in ended {
                let _ = worker.wait_for(|done| *done).await;
            }
        }
    }

    fn config(&self) -> Config {
        lock(&self.config).clone()
    }

    fn update(&self, id: &str, f: impl FnOnce(&mut CloneJob)) {
        if let Some(running) = lock(&self.jobs).get_mut(id) {
            f(&mut running.job);
        }
    }
}

fn job_id(request: &RequestId) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    request.as_str().hash(&mut h);
    format!("clone-{:016x}", h.finish())
}

fn bounded(text: &str) -> String {
    match text.char_indices().nth(MAX_DETAIL) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// Reads one line of git's progress (`Receiving objects:  45% (9/20)`).
pub fn progress(line: &str) -> Option<(CloneStage, Option<u8>)> {
    let line = line.trim().strip_prefix("remote: ").unwrap_or(line.trim());
    let stage = [
        ("Counting objects", CloneStage::Counting),
        ("Enumerating objects", CloneStage::Counting),
        ("Compressing objects", CloneStage::Compressing),
        ("Receiving objects", CloneStage::Receiving),
        ("Resolving deltas", CloneStage::Resolving),
        ("Updating files", CloneStage::Checkout),
    ]
    .iter()
    .find(|(prefix, _)| line.starts_with(prefix))?
    .1;
    let percent = line
        .split_once(':')
        .and_then(|(_, rest)| rest.trim().split('%').next()?.trim().parse::<u8>().ok())
        .map(|p| p.min(100));
    Some((stage, percent))
}

fn save(conn: &rusqlite::Connection, job: &CloneJob) -> rusqlite::Result<()> {
    let json = serde_json::to_string(job).unwrap_or_default();
    conn.execute(
        "INSERT INTO clone_jobs (id, json, ended) VALUES (?1, ?2, ?3)
         ON CONFLICT (id) DO UPDATE SET json = excluded.json, ended = excluded.ended",
        params![job.id, json, i64::from(job.state.ended())],
    )?;
    Ok(())
}

/// Records how a job ended, unless something recorded its end first (a restart's recovery, say):
/// the first end stands.
fn save_end(conn: &rusqlite::Connection, job: &CloneJob) -> rusqlite::Result<()> {
    let json = serde_json::to_string(job).unwrap_or_default();
    conn.execute(
        "UPDATE clone_jobs SET json = ?2, ended = 1 WHERE id = ?1 AND ended = 0",
        params![job.id, json],
    )?;
    Ok(())
}

/// Stops a `git clone` a stopped satellite left running (it runs in a process group of its own,
/// so it outlives the satellite), if `pid` is still a git process, and waits for it to go.
async fn stop_stale(pid: u32) {
    let name = |pid: u32| async move {
        let ps = tokio::process::Command::new("ps")
            .args(["-o", "comm=", "-p", &pid.to_string()])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .output();
        match tokio::time::timeout(Duration::from_secs(5), ps).await {
            Ok(Ok(out)) => String::from_utf8_lossy(&out.stdout).trim().to_owned(),
            _ => String::new(),
        }
    };
    // A pid reused by something else is left alone.
    if !name(pid).await.contains("git") {
        return;
    }
    use nix::sys::signal::{SIGKILL, killpg};
    let _ = killpg(nix::unistd::Pid::from_raw(pid as i32), SIGKILL);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while tokio::time::Instant::now() < deadline && !name(pid).await.is_empty() {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn load(conn: &rusqlite::Connection, id: &str) -> rusqlite::Result<Option<CloneJob>> {
    let json: Option<String> = conn
        .query_row("SELECT json FROM clone_jobs WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
}

/// The newest jobs that ended, at most this many, kept for `clone.list`.
const KEPT: i64 = 20;

fn ended_jobs(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<CloneJob>> {
    let mut statement =
        conn.prepare("SELECT json FROM clone_jobs WHERE ended = 1 ORDER BY rowid DESC LIMIT ?1")?;
    let rows = statement.query_map([KEPT], |row| row.get::<_, String>(0))?;
    Ok(rows
        .filter_map(Result::ok)
        .filter_map(|j| serde_json::from_str(&j).ok())
        .collect())
}

async fn remove_folder(path: &Path) {
    let path = path.to_owned();
    let _ = tokio::task::spawn_blocking(move || {
        if path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            let _ = std::fs::remove_dir_all(&path);
        }
    })
    .await;
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

impl<B: Backend> Orchestrator<B> {
    // New and publish (N1)
    /// Where a clone or a new project goes when the app names no folder.
    pub(crate) fn clone_parent(&self) -> Option<PathBuf> {
        self.clones
            .config()
            .parent
            .or_else(|| home().map(|h| h.join(DEFAULT_PARENT)))
    }

    /// Ends jobs a satellite that stopped left running, and removes their folders. Before the
    /// satellite serves anything.
    pub async fn recover_clones(&self) {
        let stale = self
            .with(|inner, _| -> rusqlite::Result<Vec<(CloneJob, Option<u32>)>> {
                let conn = inner.store.conn();
                let mut statement = conn.prepare("SELECT json, pid FROM clone_jobs WHERE ended = 0")?;
                let jobs = statement
                    .query_map([], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?))
                    })?
                    .filter_map(Result::ok)
                    .filter_map(|(j, pid)| {
                        let job: CloneJob = serde_json::from_str(&j).ok()?;
                        Some((job, pid.and_then(|p| u32::try_from(p).ok())))
                    })
                    .collect();
                Ok(jobs)
            })
            .await
            .unwrap_or_default();
        for (mut job, pid) in stale {
            // Ended first, so nothing of the old run records another end; then its git stopped,
            // so nothing writes into the folder once it is removed.
            job.state = CloneState::Failed;
            job.error = Some("FTLL stopped on this machine while this cloned".into());
            job.ended_at = Some(now());
            let path = PathBuf::from(&job.path);
            let _ = self
                .with(move |inner, _| save_end(inner.store.conn(), &job))
                .await;
            if let Some(pid) = pid {
                stop_stale(pid).await;
            }
            remove_folder(&path).await;
        }
    }

    /// `clone.start`.
    pub(crate) async fn clone_start(
        &self,
        request: &RequestId,
        url: String,
        parent: Option<String>,
    ) -> Result<CloneJob, RpcError> {
        let url = url.trim().to_owned();
        if !repo::clone_url_ok(&url) {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                "That isn't a repository address FTLL clones: use https://, ssh:// or git@host:owner/repo",
            ));
        }
        let name = repo::repo_name(&url)
            .ok_or_else(|| RpcError::new(ErrorCode::BadRequest, "No repository name"))?;
        let config = self.clones.config();
        let parent = match parent.filter(|p| !p.trim().is_empty()) {
            Some(parent) => {
                let parent = PathBuf::from(parent.trim());
                if !parent.is_absolute() {
                    return Err(RpcError::new(
                        ErrorCode::BadRequest,
                        "The folder must be an absolute path",
                    ));
                }
                parent
            }
            None => match config
                .parent
                .clone()
                .or_else(|| home().map(|h| h.join(DEFAULT_PARENT)))
            {
                Some(parent) => parent,
                None => {
                    return Err(RpcError::new(
                        ErrorCode::BadRequest,
                        "Name a folder to clone into",
                    ));
                }
            },
        };
        let id = job_id(request);
        // A resent request: the job it started, running or ended.
        if let Some(running) = lock(&self.clones.jobs).get(&id) {
            return Ok(running.job.clone());
        }
        let known = id.clone();
        if let Some(job) = self
            .with(move |inner, _| load(inner.store.conn(), &known))
            .await
            .map_err(failed)?
        {
            return Ok(job);
        }
        if lock(&self.clones.jobs).len() >= MAX_CLONES {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                format!("This machine runs at most {MAX_CLONES} clones at once"),
            ));
        }
        let made = parent.clone();
        tokio::task::spawn_blocking(move || std::fs::create_dir_all(&made))
            .await
            .map_err(failed)?
            .map_err(|e| {
                RpcError::new(
                    ErrorCode::BadRequest,
                    format!("Couldn't make {}: {e}", parent.display()),
                )
            })?;
        let parent = tokio::fs::canonicalize(&parent)
            .await
            .map_err(|e| RpcError::new(ErrorCode::BadRequest, format!("{}: {e}", parent.display())))?;
        let path = parent.join(&name);
        // Made here, empty, before git runs: the folder is this job's alone, so another clone
        // (or anything else) can't take it, and removing it after a failure removes only what
        // this job wrote.
        match tokio::fs::create_dir(&path).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    format!("{} already exists", path.display()),
                ));
            }
            Err(error) => {
                return Err(RpcError::new(
                    ErrorCode::BadRequest,
                    format!("Couldn't make {}: {error}", path.display()),
                ));
            }
        }
        let job = CloneJob {
            id: id.clone(),
            machine: None,
            url,
            path: path.to_string_lossy().into_owned(),
            state: CloneState::Running,
            stage: CloneStage::Connecting,
            percent: None,
            detail: None,
            project: None,
            error: None,
            started_at: now(),
            ended_at: None,
        };
        // Recorded before git runs: a restart finds it and removes what it wrote.
        let saved = job.clone();
        if let Err(error) = self.with(move |inner, _| save(inner.store.conn(), &saved)).await {
            remove_folder(&path).await;
            return Err(failed(error));
        }
        let (cancel, cancelled) = watch::channel(false);
        let (done, ended) = watch::channel(false);
        let full = {
            let mut jobs = lock(&self.clones.jobs);
            if self.clones.stopping.load(Ordering::Acquire) {
                return Err(failed("the satellite is stopping"));
            }
            if let Some(running) = jobs.get(&id) {
                return Ok(running.job.clone());
            }
            let full = jobs.len() >= MAX_CLONES;
            if !full {
                jobs.insert(
                    id.clone(),
                    Running {
                        job: job.clone(),
                        cancel,
                        ended,
                    },
                );
            }
            full
        };
        // Another clone took the last place since the check above.
        if full {
            remove_folder(&path).await;
            let mut ended = job;
            ended.state = CloneState::Failed;
            ended.error = Some(format!("This machine runs at most {MAX_CLONES} clones at once"));
            ended.ended_at = Some(now());
            let saved = ended.clone();
            let _ = self.with(move |inner, _| save(inner.store.conn(), &saved)).await;
            return Ok(ended);
        }
        let Some(me) = self.me.upgrade() else {
            return Err(failed("the satellite is stopping"));
        };
        let git = config.git.unwrap_or_else(|| PathBuf::from("git"));
        tokio::spawn(async move {
            me.run_clone(&id, git, cancelled).await;
            lock(&me.clones.jobs).remove(&id);
            let _ = done.send(true);
        });
        Ok(job)
    }

    async fn run_clone(&self, id: &str, git: PathBuf, mut cancelled: watch::Receiver<bool>) {
        if self.clones.stopping.load(Ordering::Acquire) {
            return;
        }
        let Some(job) = lock(&self.clones.jobs).get(id).map(|r| r.job.clone()) else {
            return;
        };
        let path = PathBuf::from(&job.path);
        let mut command = tokio::process::Command::new(&git);
        command
            .args(["clone", "--progress", "--", &job.url])
            .arg(&path)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .process_group(0);
        let outcome = match command.spawn() {
            Err(error) => Err(format!("Couldn't run git: {error}")),
            Ok(mut child) => {
                let pid = child.id();
                // Recorded, so a restart can stop a git this satellite leaves behind.
                if let Some(pid) = pid {
                    let id = id.to_owned();
                    let _ = self
                        .with(move |inner, _| {
                            inner.store.conn().execute(
                                "UPDATE clone_jobs SET pid = ?2 WHERE id = ?1",
                                params![id, i64::from(pid)],
                            )
                        })
                        .await;
                }
                let mut stderr = child.stderr.take().expect("piped");
                let mut buf = vec![0u8; 8192];
                let mut line = Vec::new();
                let mut last_error = String::new();
                let stopped = loop {
                    tokio::select! {
                        read = stderr.read(&mut buf) => match read {
                            Ok(0) | Err(_) => break false,
                            Ok(n) => {
                                for &b in &buf[..n] {
                                    if b == b'\r' || b == b'\n' {
                                        let text = String::from_utf8_lossy(&line).trim().to_owned();
                                        line.clear();
                                        if text.is_empty() {
                                            continue;
                                        }
                                        if text.starts_with("fatal:") || text.starts_with("error:") {
                                            last_error = text.clone();
                                        }
                                        let step = progress(&text);
                                        self.clones.update(id, |job| {
                                            if let Some((stage, percent)) = step {
                                                job.stage = stage;
                                                job.percent = percent;
                                            }
                                            job.detail = Some(bounded(&text));
                                        });
                                    } else if line.len() < 4096 {
                                        line.push(b);
                                    }
                                }
                            }
                        },
                        changed = cancelled.wait_for(|c| *c) => {
                            if changed.is_ok() {
                                break true;
                            }
                        }
                    }
                };
                // Git may close stderr before it exits. A stop must still
                // reach the process group while we wait for its status.
                let status = if stopped {
                    None
                } else {
                    tokio::select! {
                        status = child.wait() => Some(status),
                        _ = cancelled.wait_for(|stop| *stop) => None,
                    }
                };
                if let Some(status) = status {
                    match status {
                        Ok(status) if status.success() => Ok(()),
                        Ok(_) if !last_error.is_empty() => Err(last_error
                            .trim_start_matches("fatal: ")
                            .trim_start_matches("error: ")
                            .to_owned()),
                        Ok(status) => Err(format!("git clone failed ({status})")),
                        Err(error) => Err(error.to_string()),
                    }
                } else {
                    if let Some(pid) = pid {
                        use nix::sys::signal::{SIGKILL, killpg};
                        let _ = killpg(nix::unistd::Pid::from_raw(pid as i32), SIGKILL);
                    }
                    let _ = child.wait().await;
                    Err(String::new())
                }
            }
        };
        // Shutdown leaves the durable job for restart recovery. Only a
        // user cancellation records Cancelled and removes the folder here.
        if self.clones.stopping.load(Ordering::Acquire) {
            return;
        }
        let cancelled_now = *cancelled.borrow();
        let mut job = lock(&self.clones.jobs)
            .get(id)
            .map(|r| r.job.clone())
            .unwrap_or(job);
        match outcome {
            Ok(()) if !cancelled_now => match self.add_cloned(&path).await {
                Ok(project) => {
                    job.state = CloneState::Done;
                    job.project = Some(project);
                    job.stage = CloneStage::Checkout;
                    job.percent = Some(100);
                }
                Err(error) => {
                    job.state = CloneState::Failed;
                    job.error = Some(bounded(&error.message));
                }
            },
            _ if cancelled_now => {
                remove_folder(&path).await;
                job.state = CloneState::Cancelled;
            }
            Err(error) => {
                remove_folder(&path).await;
                job.state = CloneState::Failed;
                job.error = Some(bounded(&error));
            }
            Ok(()) => unreachable!("handled above"),
        }
        job.ended_at = Some(now());
        let saved = job.clone();
        if let Err(error) = self
            .with(move |inner, _| save_end(inner.store.conn(), &saved))
            .await
        {
            tracing::error!(%error, "couldn't record a clone's end");
        }
        tracing::info!(job = %id, state = ?job.state, "a clone ended");
    }

    /// A cloned folder as a project, as `project.add` makes one.
    pub(crate) async fn add_cloned(&self, path: &Path) -> Result<ftll_protocol::ProjectId, RpcError> {
        let path = crate::projects::resolve(&path.to_string_lossy())?;
        self.with(move |inner, live| {
            if let Some(existing) = inner.store.project_by_path(&path).map_err(internal)? {
                return Ok(existing.id);
            }
            let project = crate::projects::new_project(path, now());
            let id = project.id.clone();
            inner.commit(
                live,
                Batch {
                    events: vec![Event::ProjectAdded { project }],
                    ..Batch::default()
                },
            )?;
            Ok(id)
        })
        .await
    }

    /// `clone.list`: every job running, then the newest that ended.
    pub(crate) async fn clone_list(&self) -> Result<Vec<CloneJob>, RpcError> {
        let mut jobs: Vec<CloneJob> = lock(&self.clones.jobs).values().map(|r| r.job.clone()).collect();
        jobs.sort_by_key(|j| j.started_at);
        let ended = self
            .with(|inner, _| ended_jobs(inner.store.conn()))
            .await
            .map_err(failed)?;
        let running: Vec<String> = jobs.iter().map(|j| j.id.clone()).collect();
        jobs.extend(ended.into_iter().filter(|e| !running.contains(&e.id)));
        Ok(jobs)
    }

    /// `clone.cancel`: stops the job, waits for its folder to go, and answers how it ended.
    pub(crate) async fn clone_cancel(&self, job: String) -> Result<CloneJob, RpcError> {
        let ended = {
            let jobs = lock(&self.clones.jobs);
            jobs.get(&job).map(|running| {
                let _ = running.cancel.send(true);
                running.ended.clone()
            })
        };
        if let Some(mut ended) = ended {
            let _ = ended.wait_for(|e| *e).await;
        }
        let id = job.clone();
        self.with(move |inner, _| load(inner.store.conn(), &id))
            .await
            .map_err(failed)?
            .ok_or_else(|| not_found(format!("clone {job}")))
    }

    /// `clone.repos`: what this machine's `gh` sign-in can see.
    pub(crate) async fn clone_repos(&self, query: Option<String>) -> (Vec<HostRepo>, Option<String>) {
        let gh = self.clones.config().gh.unwrap_or_else(|| PathBuf::from("gh"));
        let limit = MAX_REPOS.to_string();
        let mut args = vec![
            "repo".to_owned(),
            "list".into(),
            "--json".into(),
            "nameWithOwner,description,url,isPrivate".into(),
            "--limit".into(),
            limit.clone(),
        ];
        let query = query.map(|q| q.trim().to_owned()).filter(|q| !q.is_empty());
        if let Some(query) = &query
            && query.len() <= 200
        {
            args = vec![
                "search".into(),
                "repos".into(),
                query.clone(),
                "--json".into(),
                "fullName,description,url,isPrivate".into(),
                "--limit".into(),
                limit,
            ];
        }
        let run = tokio::process::Command::new(&gh)
            .args(&args)
            .env("GH_PROMPT_DISABLED", "1")
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output();
        let out = match tokio::time::timeout(REPOS_DEADLINE, run).await {
            Err(_) => return (Vec::new(), Some("GitHub took too long to answer".into())),
            Ok(Err(_)) => {
                return (
                    Vec::new(),
                    Some("Install the GitHub CLI (gh) on this machine to pick a repository".into()),
                );
            }
            Ok(Ok(out)) => out,
        };
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let why = if stderr.contains("auth login") || stderr.contains("not logged") {
                "Run gh auth login on this machine to pick a repository".to_owned()
            } else {
                bounded(stderr.lines().next().unwrap_or("gh failed"))
            };
            return (Vec::new(), Some(why));
        }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Listed {
            #[serde(alias = "fullName")]
            name_with_owner: String,
            #[serde(default)]
            description: Option<String>,
            url: String,
            #[serde(default)]
            is_private: bool,
        }
        let listed: Vec<Listed> = serde_json::from_slice(&out.stdout).unwrap_or_default();
        let repos = listed
            .into_iter()
            .take(MAX_REPOS as usize)
            .map(|r| HostRepo {
                name: r.name_with_owner,
                description: bounded(r.description.as_deref().unwrap_or_default()),
                url: r.url,
                private: r.is_private,
                ..Default::default()
            })
            .collect();
        (repos, None)
    }
}

fn failed(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_lines_give_their_stage_and_percent() {
        assert_eq!(
            progress("Receiving objects:  45% (9/20), 1.2 MiB | 3 MiB/s"),
            Some((CloneStage::Receiving, Some(45)))
        );
        assert_eq!(
            progress("remote: Counting objects: 100% (5/5), done."),
            Some((CloneStage::Counting, Some(100)))
        );
        assert_eq!(
            progress("Resolving deltas:   0% (0/3)"),
            Some((CloneStage::Resolving, Some(0)))
        );
        assert_eq!(progress("Cloning into 'x'..."), None);
    }
}
