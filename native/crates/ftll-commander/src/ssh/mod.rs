//! SSH bootstrap (P2): adding a machine over SSH (`machine.ssh_add`, `ftll machines add --ssh`,
//! the Machines screen's "Add over SSH").
//!
//! An add is a job the Machines screen follows in [`Fleet::ssh`](ftll_protocol::machine::Fleet),
//! one per target at a time; a second add joins only with the same copy and service options.
//!
//! 1. **Reach.** One `ssh` session runs a small `sh` script that says the machine's system, host
//!    name, the name its FTLL already goes by, and the checksum and version of the `ftll` in its
//!    data folder's `bin/` ([`remote`]).
//! 2. **Copy.** When that checksum isn't the one of the build for its system here (this
//!    commander's own binary, or `bin/ftll-<os>-<arch>` in the commander's folder for another
//!    system), the build goes over on stdin, is checked there, and is renamed into place. A newer
//!    `ftll` there is left alone and the add fails: this commander would misread it.
//! 3. **Link**, by default: `ssh … ftll satellite --stdio`, kept open and opened again when it
//!    drops ([`link`]). **Install**, with `install`: the commander pairs a satellite device, runs
//!    `ftll join` and `ftll service install` there, and the satellite dials back on its own,
//!    surviving the SSH session.
//! 4. **Online.** Done once the machine registers as the name it was added as.
//!
//! The system `ssh` does the work with the user's config, agent and known hosts, in batch mode: it
//! never asks for a password or a host key, and FTLL keeps no SSH key or password. `FTLL_SSH`
//! names another program (the tests' stand-in runs the remote command on this machine).

pub mod link;
pub mod remote;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ftll_protocol::link::Role;
use ftll_protocol::machine::{
    MAX_SSH_DIR, MAX_SSH_JOBS, SshAdd, SshFailure, SshJob, SshLine, SshProblem, SshStep, StepState, Transfer,
};
use ftll_protocol::{ErrorCode, MachineId, RpcError};

use self::link::{Ended, Kept, Links};
use self::remote::{Platform, Remote, failure};
use crate::Commander;
use crate::auth::Identity;

/// How long a machine has to register once linked or installed: it starts its agent first.
const ONLINE: Duration = Duration::from_secs(120);
/// How long a pairing link made for `--install` lasts: the install uses it at once.
const PAIRING_TTL_SECS: u32 = 300;
/// The longest machine name an add gives, in bytes.
const MAX_NAME: usize = 64;

/// The adds running and lately finished, and the machines linked over SSH.
pub struct Ssh {
    jobs: Mutex<Vec<SshJob>>,
    links: Links,
    /// The commander's folder: `ssh.json`, and builds for other systems under `bin/`.
    dir: PathBuf,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Ssh {
    pub fn new(dir: &Path) -> Self {
        Self {
            jobs: Mutex::default(),
            links: Links::default(),
            dir: dir.to_owned(),
        }
    }

    /// The adds as a fleet snapshot shows them.
    pub fn jobs(&self) -> Vec<SshJob> {
        lock(&self.jobs).clone()
    }

    /// The machines linked over SSH now.
    pub fn links(&self) -> &Links {
        &self.links
    }

    fn change(&self, commander: &Commander, target: &str, f: impl FnOnce(&mut SshJob)) {
        if let Some(job) = lock(&self.jobs).iter_mut().rev().find(|job| job.target == target) {
            f(job);
        }
        commander.fleet().touch();
    }
}

/// Links again every machine `ssh.json` keeps, as the commander opens.
pub fn start(commander: &Arc<Commander>) {
    let commander = Arc::downgrade(commander);
    tokio::spawn(async move {
        let Some(dir) = commander.upgrade().map(|c| c.ssh().dir.clone()) else {
            return;
        };
        let kept = tokio::task::spawn_blocking(move || link::read(&dir))
            .await
            .unwrap_or_default();
        let Some(commander) = commander.upgrade() else {
            return;
        };
        for kept in kept {
            tracing::info!(machine = %kept.machine, target = %kept.target, "linking over SSH again");
            drop(commander.ssh().links.start(&commander, kept));
        }
    });
}

/// The name an add gives the machine: letters, digits, `.`, `_` and `-`, as host names are.
fn check_name(name: &str) -> Result<(), String> {
    let fine = !name.is_empty()
        && name.len() <= MAX_NAME
        && !name.starts_with(['-', '.'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if fine {
        Ok(())
    } else {
        Err(format!(
            "{name:?} can't name a machine: use up to {MAX_NAME} letters, digits, dots, dashes and underscores."
        ))
    }
}

/// Starts adding `add`'s machine, or joins the add of the same target already running.
pub async fn add(commander: &Arc<Commander>, add: SshAdd) -> Result<(), RpcError> {
    let bad = |message: String| RpcError::new(ErrorCode::BadRequest, message);
    let (target, port) = ftll_protocol::machine::ssh_target(&add.target).map_err(bad)?;
    let name = add.name.as_deref().map(str::trim).filter(|name| !name.is_empty());
    if let Some(name) = name {
        check_name(name).map_err(bad)?;
    }
    let dir = add.dir.as_deref().map(str::trim).filter(|dir| !dir.is_empty());
    if let Some(dir) = dir
        && (dir.len() > MAX_SSH_DIR || dir.chars().any(char::is_control))
    {
        return Err(bad(format!(
            "A data folder is at most {MAX_SSH_DIR} characters, on one line."
        )));
    }
    let shown = add.target.trim().to_owned();
    {
        // Checked and claimed under one lock: two adds of one target never both run.
        let mut jobs = lock(&commander.ssh().jobs);
        if let Some(job) = jobs.iter().find(|job| job.target == shown && !job.done) {
            if job.install != add.install || job.no_copy != add.no_copy {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    format!(
                        "{shown} is already being added with different SSH options. Wait for it to finish."
                    ),
                ));
            }
            return Ok(());
        }
        jobs.retain(|job| job.target != shown);
        jobs.push(SshJob {
            target: shown.clone(),
            install: add.install,
            no_copy: add.no_copy,
            steps: Vec::new(),
            machine: None,
            done: false,
            failure: None,
            started: ftll_store::now(),
        });
        // The oldest finished ones go first; running ones stay.
        while jobs.len() > MAX_SSH_JOBS {
            match jobs.iter().position(|job| job.done) {
                Some(at) => drop(jobs.remove(at)),
                None => break,
            }
        }
    }
    commander.fleet().touch();
    let job = Job {
        commander: commander.clone(),
        shown,
    };
    let plan = Plan {
        remote: Remote::new(target, port, dir.map(str::to_owned)),
        install: add.install,
        no_copy: add.no_copy,
        name: name.map(str::to_owned),
    };
    tokio::spawn(async move {
        let outcome = run(&job, &plan).await;
        job.finish(outcome);
    });
    Ok(())
}

/// Stops linking `machine` over SSH.
pub async fn remove(commander: &Arc<Commander>, machine: &MachineId) -> Result<(), RpcError> {
    let ssh = commander.ssh();
    match ssh.links.forget(&ssh.dir, machine).await {
        Ok(true) => {
            commander.fleet().touch();
            Ok(())
        }
        Ok(false) => Err(RpcError::new(
            ErrorCode::NotFound,
            format!(
                "{machine} isn't linked over SSH. A machine that paired is removed by revoking its device."
            ),
        )),
        Err(error) => Err(RpcError::new(ErrorCode::Internal, error.to_string())),
    }
}

/// What an add does.
struct Plan {
    remote: Remote,
    install: bool,
    no_copy: bool,
    name: Option<String>,
}

/// One add's job in the fleet: its steps as they go.
struct Job {
    commander: Arc<Commander>,
    shown: String,
}

impl Job {
    fn change(&self, f: impl FnOnce(&mut SshJob)) {
        self.commander.ssh().change(&self.commander, &self.shown, f);
    }

    /// Starts `step`, saying `text`.
    fn step(&self, step: SshStep, text: impl Into<String>) {
        let text = text.into();
        self.change(|job| {
            job.steps.push(SshLine {
                step,
                state: StepState::Running,
                text,
                transfer: None,
            })
        });
    }

    /// The running step is done, and now says `text`.
    fn done(&self, text: impl Into<String>) {
        let text = text.into();
        self.change(|job| {
            if let Some(line) = job.steps.last_mut() {
                line.state = StepState::Done;
                line.text = text;
                line.transfer = None;
            }
        });
    }

    fn machine(&self, machine: &MachineId) {
        let machine = machine.clone();
        self.change(|job| job.machine = Some(machine));
    }

    fn finish(&self, outcome: Result<(), SshFailure>) {
        match &outcome {
            Ok(()) => tracing::info!(target = %self.shown, "added a machine over SSH"),
            Err(failure) => {
                tracing::info!(target = %self.shown, problem = ?failure.problem, message = %failure.message, "adding a machine over SSH failed")
            }
        }
        self.change(|job| {
            job.done = true;
            if let Err(failure) = outcome {
                if let Some(line) = job
                    .steps
                    .last_mut()
                    .filter(|line| line.state == StepState::Running)
                {
                    line.state = StepState::Failed;
                }
                job.failure = Some(failure);
            }
        });
    }
}

/// The `ftll` build for `platform` here, and where to put one when there is none.
fn binary(dir: &Path, platform: Platform) -> Result<PathBuf, SshFailure> {
    if platform == Platform::here() {
        return std::env::current_exe().map_err(|error| {
            failure(
                SshProblem::NoBinary,
                format!("Couldn't find this construct's own ftll: {error}"),
                "Start the construct from its ftll binary, then try again.",
                None,
            )
        });
    }
    let path = dir
        .join("bin")
        .join(format!("ftll-{}-{}", platform.os, platform.arch));
    if path.is_file() {
        return Ok(path);
    }
    Err(remote::and_run(
        failure(
            SshProblem::NoBinary,
            format!("There's no ftll build for {platform} here to copy."),
            format!(
                "Build one, put it at {}, then add the machine again:",
                path.display()
            ),
            None,
        ),
        [format!(
            "cargo build --release -p ftll-cli --target {}",
            platform.triple()
        )],
    ))
}

/// The checksum and size of `path`, read off the async workers.
async fn checksum(path: PathBuf) -> Result<(String, u64), SshFailure> {
    tokio::task::spawn_blocking(move || {
        use sha2::Digest;
        let mut file = std::fs::File::open(&path)?;
        let mut hasher = sha2::Sha256::new();
        let size = std::io::copy(&mut file, &mut hasher)?;
        let hex: String = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok::<_, std::io::Error>((hex, size))
    })
    .await
    .map_err(std::io::Error::other)
    .and_then(|read| read)
    .map_err(|error| {
        failure(
            SshProblem::NoBinary,
            format!("Couldn't read the ftll build to copy: {error}"),
            "Check that it is there and readable.",
            None,
        )
    })
}

/// Waits for `machine` to come online, up to `limit`, or for `ended` to say its session ended.
async fn online(
    commander: &Commander,
    machine: &MachineId,
    mut ended: Option<tokio::sync::watch::Receiver<Ended>>,
    limit: Duration,
) -> Result<(), Option<Ended>> {
    let mut changes = commander.link_changes();
    let deadline = tokio::time::Instant::now() + limit;
    loop {
        if commander.is_online(machine) {
            return Ok(());
        }
        let session_ended = async {
            match ended.as_mut() {
                Some(ended) => {
                    let _ = ended.wait_for(|ended| *ended != Ended::No).await;
                    Some(ended.borrow().clone())
                }
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            changed = changes.changed() => if changed.is_err() { return Err(None) },
            ended = session_ended => {
                // Online in the same breath counts.
                return if commander.is_online(machine) { Ok(()) } else { Err(ended) };
            }
            () = tokio::time::sleep_until(deadline) => return Err(None),
        }
    }
}

/// The add itself; the machine is online when it returns `Ok`.
async fn run(job: &Job, plan: &Plan) -> Result<(), SshFailure> {
    let commander = &job.commander;
    let ssh = commander.ssh();
    let remote = &plan.remote;
    let target = &remote.target;

    job.step(SshStep::Reach, format!("Reaching {target}"));
    let probe = remote.probe().await?;
    let platform = probe.platform()?;
    let host = if probe.host.is_empty() {
        target.clone()
    } else {
        probe.host.clone()
    };
    job.done(format!("Reached {host}, which runs {platform}"));

    let name = plan
        .name
        .clone()
        .or_else(|| probe.machine.clone())
        .or_else(|| probe.short_host())
        .ok_or_else(|| {
            failure(
                SshProblem::Other,
                format!("{target} has no host name to join as."),
                "Give it a name, then add it again.",
                None,
            )
        })?;
    check_name(&name).map_err(|error| {
        failure(
            SshProblem::Other,
            error,
            "Give it a name, then add it again.",
            None,
        )
    })?;
    let machine = MachineId(name.clone());
    // Another machine of the fleet, linked now and not by this commander over SSH, keeps its name.
    if commander.home() == Some(&machine) || (commander.is_online(&machine) && !ssh.links.has(&machine)) {
        return Err(failure(
            SshProblem::NameTaken,
            format!("A machine called {name} is already in this fleet."),
            "Give this one another name, then add it again.",
            None,
        ));
    }
    job.machine(&machine);

    job.step(SshStep::Copy, format!("Checking the ftll on {name}"));
    let build = {
        let dir = ssh.dir.clone();
        tokio::task::spawn_blocking(move || binary(&dir, platform))
            .await
            .map_err(|error| failure(SshProblem::Other, error.to_string(), "Try again.", None))??
    };
    let (sum, size) = checksum(build.clone()).await?;
    let ours = crate::server::SOFTWARE;
    if probe.sha256.as_deref() == Some(sum.as_str()) {
        job.change(|job| {
            if let Some(line) = job.steps.last_mut() {
                line.step = SshStep::Verified;
                line.state = StepState::Done;
                line.text = format!("{name} has this construct's {ours} already");
            }
        });
    } else {
        if let Some(theirs) = probe.version.as_deref()
            && remote::version_of(theirs) > remote::version_of(ours)
        {
            return Err(failure(
                SshProblem::RemoteNewer,
                format!("{name} has {theirs}, which is newer than this construct's {ours}."),
                "Update FTLL on this machine first, then add it again.",
                None,
            ));
        }
        if plan.no_copy {
            return Err(failure(
                SshProblem::NoBinary,
                format!("{name} needs this construct's {ours}. Copying FTLL is off."),
                "Install the matching build there or allow FTLL to copy it, then try again.",
                None,
            ));
        }
        let megabytes = size.div_ceil(1024 * 1024);
        job.change(|job| {
            if let Some(line) = job.steps.last_mut() {
                line.text = format!("Copying {ours} for {platform} to {name} ({megabytes} MB)");
            }
        });
        // Every 2 %: enough for the bar to move, few enough not to flood fleet subscribers.
        let mut shown = 0u64;
        let mut sent = |bytes: u64| {
            if bytes - shown >= size / 50 || bytes == size {
                shown = bytes;
                job.change(|job| {
                    if let Some(line) = job.steps.last_mut() {
                        line.transfer = Some(Transfer {
                            sent: bytes,
                            total: size,
                        });
                    }
                });
            }
        };
        remote.push(&build, &sum, size, &mut sent).await?;
        job.done(format!("Copied {ours} for {platform} to {name} ({megabytes} MB)"));
    }

    let kept = Kept {
        machine: machine.clone(),
        target: target.clone(),
        port: remote.port,
        dir: remote.dir.clone(),
    };
    let ended = if plan.install {
        // Its session would hold the data folder the service needs.
        if ssh.links.forget(&ssh.dir, &machine).await.unwrap_or(false) {
            let _ = online_gone(commander, &machine).await;
        }
        job.step(
            SshStep::Install,
            format!("Pairing {name} and installing its service"),
        );
        let pairing = commander
            .trust()
            .pair(
                &Identity::Owner { role: Role::Client },
                Role::Satellite,
                Vec::new(),
                Some(PAIRING_TTL_SECS),
                None,
            )
            .map_err(|error| {
                failure(
                    SshProblem::Other,
                    format!("Couldn't make a pairing link: {}", error.message),
                    "Try again.",
                    None,
                )
            })?;
        let label = remote.label();
        remote.install(&pairing.link, &name, &label).await?;
        job.done(format!("Installed {label} on {name}; it dials back on its own"));
        None
    } else {
        job.step(SshStep::Link, format!("Opening the link to {name} over SSH"));
        // A session already open for it is replaced: the new one is what this add waits for.
        if ssh.links.stop(&machine) {
            let _ = online_gone(commander, &machine).await;
        }
        let ended = ssh.links.start(commander, kept.clone());
        job.done(format!("Started ftll satellite on {name} over SSH"));
        Some(ended)
    };

    job.step(SshStep::Online, format!("Waiting for {name} to join"));
    match online(commander, &machine, ended, ONLINE).await {
        Ok(()) => {}
        Err(ended) => {
            if !plan.install {
                ssh.links.stop(&machine);
            }
            let said = match &ended {
                Some(Ended::Yes { said, why }) => Some(if said.is_empty() {
                    why.clone()
                } else {
                    said.clone()
                }),
                _ => None,
            };
            if let Some(failure) = said.as_deref().and_then(|said| remote::classify(target, said)) {
                return Err(failure);
            }
            let (fix, run) = match (&ended, said.as_deref()) {
                (_, Some(said)) if said.contains("another ftll satellite is using") => (
                    "FTLL already runs there for that folder, as a service; add it with Install instead, or stop that service there.".to_owned(),
                    Vec::new(),
                ),
                (_, _) if plan.install => (
                    format!(
                        "Check that {name} can reach this construct (Machines, who can reach it). Its service log there says more:"
                    ),
                    vec![format!("ftll service logs --label {}", remote.label())],
                ),
                (Some(_), _) => ("See what it said below.".to_owned(), Vec::new()),
                (None, _) => (format!("Check that {name} can start ftll, then try again."), Vec::new()),
            };
            return Err(remote::and_run(
                failure(
                    SshProblem::NeverOnline,
                    format!("{name} didn't join within {} s.", ONLINE.as_secs()),
                    fix,
                    said,
                ),
                run,
            ));
        }
    }
    if !plan.install {
        // Kept once it works, so a link that never came up isn't opened again at every start.
        ssh.links.remember(&ssh.dir, kept).await.map_err(|error| {
            failure(
                SshProblem::Other,
                format!(
                    "{name} joined, but the construct couldn't keep its link for the next start: {error}"
                ),
                "Check the construct's folder is writable, then add it again.",
                None,
            )
        })?;
    }
    job.done(format!("{name} joined the fleet"));
    Ok(())
}

/// Waits a little for `machine` to go offline after its session was stopped.
async fn online_gone(commander: &Commander, machine: &MachineId) -> bool {
    let mut changes = commander.link_changes();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while commander.is_online(machine) {
        tokio::select! {
            changed = changes.changed() => if changed.is_err() { return false },
            () = tokio::time::sleep_until(deadline) => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn simultaneous_adds_must_agree_on_copy_and_service() {
        let dir = tempfile::tempdir().unwrap();
        let commander = Commander::open(dir.path(), "hq").await.unwrap();
        let original: SshAdd = serde_json::from_str(r#"{"target":"forge"}"#).unwrap();
        lock(&commander.ssh().jobs).push(SshJob {
            target: original.target.clone(),
            install: false,
            no_copy: false,
            steps: Vec::new(),
            machine: None,
            done: false,
            failure: None,
            started: ftll_store::now(),
        });
        add(&commander, original.clone()).await.unwrap();
        for change in [
            SshAdd {
                no_copy: true,
                ..original.clone()
            },
            SshAdd {
                install: true,
                ..original
            },
        ] {
            assert_eq!(
                add(&commander, change).await.unwrap_err().code,
                ErrorCode::Conflict
            );
        }
        assert_eq!(commander.ssh().jobs().len(), 1);
    }

    #[test]
    fn names_are_host_names() {
        for good in ["forge", "studio-2", "box_1.lan"] {
            assert!(check_name(good).is_ok(), "{good}");
        }
        for bad in ["", "-x", ".x", "a b", "a/b", "é", &"x".repeat(65)] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }
}
