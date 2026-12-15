//! Auto-updates (U7): the commander follows its channel on GitHub Releases (`ftll_release`), and
//! the fleet follows the commander.
//!
//! - **Check.** Every [`ftll_protocol::update::CHECK_EVERY_SECS`] (and on `update.check`) the
//!   commander asks for the newest release on `updates.channel`. One newer than its own build is
//!   downloaded into `updates/` in its data folder and verified (signed checksums, then the
//!   unpacked `ftll --version`) before anything else happens.
//! - **Apply.** With `updates.auto` on (or after `update.now`), once the window allows
//!   (`updates.window`: `idle`, or `night` for 3:00 local), and once no turn runs anywhere in the
//!   fleet, the host's [`Apply`] puts the release in place and restarts this process. A commander
//!   without one (a test, an embedder) checks and downloads but says it can't apply.
//! - **Follow.** Whatever `updates.auto` says (it governs only when the commander itself
//!   updates), each machine announcing an older version than the commander's own is told to
//!   take exactly the commander's version (`update.release`), from the same releases, once none
//!   of its own turns run. A machine never gets a version its commander doesn't run, and a
//!   commander that isn't on a published release (a build from a checkout) asks nothing.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use ftll_protocol::machine::MachineStatus;
use ftll_protocol::placement::Delivery;
use ftll_protocol::update::{self as wire, Available, Checked, Command, MachineVersion, Phase, Status};
use ftll_protocol::{
    Command as MachineCommand, ErrorCode, MachineId, Reply, RequestId, RpcError, ThreadStatus,
};
use ftll_release::{Channel, Release, Source, Version, install};

use crate::Commander;
use crate::server::router::forward;

/// Under the commander's data folder: downloaded releases, and [`STATE`].
pub const FOLDER: &str = "updates";
/// The last check, kept across restarts.
const STATE: &str = "state.json";
/// How long a service's updater gets to restart this commander after the hand-over. Still running
/// after it, the update failed: the page says so instead of "Updating" for good.
const HANDOVER: Duration = Duration::from_secs(180);
/// How long after a failed `update.release` a machine is asked again.
const RETRY_MACHINE: Duration = Duration::from_secs(10 * 60);

/// The host's way to put a release in place of this commander and restart it.
pub trait Apply: Send + Sync + 'static {
    /// What a release replaces for this commander, or why it can't update itself.
    fn target(&self) -> Result<install::Target, String>;
    /// Puts `new` (the unpacked, verified binary or app of `version`) in place and restarts this
    /// process. Blocking. Returns only if it failed; the old build is back by then.
    fn apply(&self, new: &Path, version: &Version) -> Result<(), String>;
}

/// The loop's timing, overridable for tests.
#[derive(Debug, Clone, Copy)]
struct Timing {
    first: Duration,
    every: Duration,
    tick: Duration,
}

fn timing() -> Timing {
    let secs = |name: &str, default: u64| {
        Duration::from_millis(
            std::env::var(name)
                .ok()
                .and_then(|value| value.parse::<f64>().ok())
                .map_or(default * 1000, |secs| (secs * 1000.0) as u64),
        )
    };
    Timing {
        first: secs("FTLL_UPDATE_FIRST_SECS", 120),
        every: secs("FTLL_UPDATE_EVERY_SECS", wire::CHECK_EVERY_SECS),
        tick: secs("FTLL_UPDATE_TICK_SECS", 30),
    }
}

/// The update's live state beside the core.
#[derive(Default)]
pub struct Live {
    state: Mutex<State>,
    wake: tokio::sync::Notify,
    apply: OnceLock<Arc<dyn Apply>>,
    /// One check at a time.
    checking: tokio::sync::Mutex<()>,
    /// Whether the commander's own version is a published release, once GitHub said either way.
    published: Mutex<Option<bool>>,
    /// Another source than [`Source::github`] and another tick, for an embedder or a test.
    configured: OnceLock<(Source, Duration)>,
    /// Another [`HANDOVER`], for a test.
    handover: OnceLock<Duration>,
}

#[derive(Default)]
struct State {
    checked: Option<Checked>,
    available: Option<Release>,
    /// The verified binary or app of `available`, ready to put in place.
    staged: Option<(Version, PathBuf)>,
    phase: Phase,
    /// `update.now`: apply as soon as no turn runs.
    forced: bool,
    /// The version whose apply failed: not tried again until a check finds it anew.
    failed: Option<Version>,
    machines: HashMap<MachineId, Follow>,
    last_check: Option<Instant>,
}

/// One machine taking the commander's version.
struct Follow {
    version: Version,
    at: Instant,
    error: Option<String>,
}

impl Live {
    fn source(&self) -> Source {
        match self.configured.get() {
            Some((source, _)) => source.clone(),
            None => Source::github(),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// This build's version.
pub fn current() -> Version {
    Version::parse(ftll_link::build::version()).expect("the workspace version is semver")
}

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

/// `updates.channel`, `updates.auto` and `updates.window`.
async fn policy(commander: &Commander) -> (Channel, bool, String) {
    commander
        .read(|core| {
            let values = crate::settings::store::load(core.conn()).ok()?;
            let text = |key: &str| values.resolve(key, None, None).value.as_str().map(str::to_owned);
            let channel = text("updates.channel")
                .and_then(|name| Channel::parse(&name))
                .unwrap_or_default();
            let auto = values
                .resolve("updates.auto", None, None)
                .value
                .as_bool()
                .unwrap_or(true);
            let window = text("updates.window").unwrap_or_else(|| "idle".into());
            Some((channel, auto, window))
        })
        .await
        .unwrap_or((Channel::Stable, true, "idle".into()))
}

async fn folder(commander: &Commander) -> PathBuf {
    commander.read(|core| core.dir().join(FOLDER)).await
}

impl Commander {
    /// Gives this commander its host's way to put a release in place. Once.
    pub fn set_updater(&self, apply: Arc<dyn Apply>) {
        let _ = self.releases().apply.set(apply);
    }

    /// Takes releases from `source` instead of GitHub (or [`ftll_release::SOURCE_ENV`]'s), and
    /// looks whether one is due every `tick`. Once, before the first check.
    pub fn set_update_source(&self, source: Source, tick: Duration) {
        let _ = self.releases().configured.set((source, tick));
        self.releases().wake.notify_one();
    }

    /// Gives a service's updater `limit` to restart this commander instead of [`HANDOVER`]. For
    /// tests.
    pub fn set_update_handover(&self, limit: Duration) {
        let _ = self.releases().handover.set(limit);
    }
}

/// Reads the last check a previous run kept.
async fn restore(commander: &Commander) {
    let path = folder(commander).await.join(STATE);
    if let Ok(bytes) = tokio::fs::read(path).await
        && let Ok(checked) = serde_json::from_slice::<Checked>(&bytes)
    {
        commander.releases().state().checked = Some(checked);
    }
}

fn keep_checked(dir: &Path, checked: &Checked) {
    let _ = std::fs::create_dir_all(dir);
    if let Ok(bytes) = serde_json::to_vec(checked) {
        let staged = dir.join(format!("{STATE}.tmp"));
        if std::fs::write(&staged, bytes).is_ok() {
            let _ = std::fs::rename(staged, dir.join(STATE));
        }
    }
}

/// Looks for a newer release on the channel and downloads and verifies it.
pub async fn check(commander: &Arc<Commander>) {
    let live = commander.releases();
    let _one = live.checking.lock().await;
    let (channel, _, _) = policy(commander).await;
    live.state().phase = Phase::Checking;
    let source = live.source();
    let found = source.latest(channel).await;
    let dir = folder(commander).await;
    let at = ftll_store::now();
    let current = current();
    let newer = match found {
        Err(error) => {
            tracing::warn!(%error, "looking for a release");
            let checked = Checked {
                at,
                error: Some(error.to_string()),
            };
            keep_checked(&dir, &checked);
            let mut state = live.state();
            state.checked = Some(checked);
            state.last_check = Some(Instant::now());
            state.phase = Phase::Failed {
                error: error.to_string(),
            };
            return;
        }
        Ok(found) => found.filter(|release| release.version > current),
    };
    let checked = Checked { at, error: None };
    keep_checked(&dir, &checked);
    {
        let mut state = live.state();
        state.checked = Some(checked);
        state.last_check = Some(Instant::now());
        state.available = newer.clone();
        if newer.is_none() {
            state.staged = None;
            state.phase = Phase::Idle;
        }
    }
    let Some(release) = newer else {
        let _ = tokio::fs::remove_dir_all(dir.join("staged")).await;
        return;
    };
    {
        let mut state = live.state();
        // Found anew: a failed apply may be tried again.
        state.failed = None;
        if state
            .staged
            .as_ref()
            .is_some_and(|(version, _)| *version == release.version)
        {
            state.phase = Phase::Ready {
                version: release.version.to_string(),
            };
            return;
        }
    }
    let target = match live.apply.get().map(|apply| apply.target()) {
        Some(Ok(target)) => target,
        // Nothing to download for: the status says why.
        Some(Err(_)) | None => {
            live.state().phase = Phase::Idle;
            return;
        }
    };
    live.state().phase = Phase::Downloading {
        version: release.version.to_string(),
    };
    let stage = dir.join("staged").join(&release.tag);
    let _ = tokio::fs::remove_dir_all(dir.join("staged")).await;
    match install::stage(&source, &release, &target, &stage).await {
        Ok(new) => {
            tracing::info!(version = %release.version, "downloaded and verified a release");
            let mut state = live.state();
            state.staged = Some((release.version.clone(), new));
            state.phase = Phase::Ready {
                version: release.version.to_string(),
            };
        }
        Err(error) => {
            tracing::warn!(%error, version = %release.version, "a release didn't verify or download");
            let mut state = live.state();
            state.staged = None;
            state.phase = Phase::Failed {
                error: error.to_string(),
            };
        }
    }
}

/// Threads running now, on `machine` or anywhere.
async fn running(commander: &Commander, machine: Option<&MachineId>) -> u32 {
    let machine = machine.cloned();
    commander
        .read(move |core| {
            core.shell_snapshot()
                .map(|shell| {
                    shell
                        .threads
                        .iter()
                        .filter(|thread| thread.status == ThreadStatus::Running)
                        .filter(|thread| machine.is_none() || thread.machine == machine)
                        .count() as u32
                })
                .unwrap_or(0)
        })
        .await
}

fn in_window(window: &str) -> bool {
    window != "night" || jiff::Zoned::now().hour() == 3
}

/// Applies the staged release if it is due and nothing runs.
async fn maybe_apply(commander: &Arc<Commander>) {
    let live = commander.releases();
    let (_, auto, window) = policy(commander).await;
    let (version, new) = {
        let state = live.state();
        let Some((version, new)) = state.staged.clone() else {
            return;
        };
        if state.failed.as_ref() == Some(&version) {
            return;
        }
        if !state.forced && !(auto && in_window(&window)) {
            return;
        }
        (version, new)
    };
    let Some(apply) = live.apply.get().cloned() else {
        return;
    };
    let busy = running(commander, None).await;
    if busy > 0 {
        live.state().phase = Phase::Waiting {
            version: version.to_string(),
            running: busy,
        };
        return;
    }
    live.state().phase = Phase::Applying {
        version: version.to_string(),
    };
    tracing::info!(%version, "applying a release; this commander restarts");
    let applied = {
        let version = version.clone();
        tokio::task::spawn_blocking(move || apply.apply(&new, &version)).await
    };
    let error = match applied {
        // Handed over (a service's updater restarts this process): never apply twice. If this
        // process is still here when the updater should long have restarted it, the update
        // failed (the updater put the old build back, or never ran): say so.
        Ok(Ok(())) => {
            live.state().staged = None;
            let limit = live.handover.get().copied().unwrap_or(HANDOVER);
            let (weak, dir) = (Arc::downgrade(commander), folder(commander).await);
            tokio::spawn(async move {
                tokio::time::sleep(limit).await;
                let Some(commander) = weak.upgrade() else { return };
                let mut state = commander.releases().state();
                if matches!(state.phase, Phase::Applying { .. }) {
                    // Where the CLI's updater writes, in the commander's data folder.
                    let log = dir.with_file_name("update.log");
                    tracing::error!(%version, "the updater didn't restart this commander");
                    state.forced = false;
                    state.failed = Some(version);
                    state.phase = Phase::Failed {
                        error: format!(
                            "the updater didn't restart FTLL within {} minutes, so this one still runs; see {}",
                            limit.as_secs().div_ceil(60),
                            log.display()
                        ),
                    };
                }
            });
            return;
        }
        Ok(Err(error)) => error,
        Err(error) => error.to_string(),
    };
    tracing::error!(%error, %version, "applying a release failed");
    let mut state = live.state();
    state.forced = false;
    state.failed = Some(version);
    state.phase = Phase::Failed { error };
}

/// Asks each machine on an older version to take the commander's.
async fn follow(commander: &Arc<Commander>) {
    let live = commander.releases();
    let current = current();
    let tag = ftll_release::tag_of(&current);
    let source = live.source();
    let known = *live.published.lock().unwrap_or_else(PoisonError::into_inner);
    let published = match known {
        Some(published) => published,
        None => match source.release(&tag).await {
            Ok(_) => true,
            Err(ftll_release::Error::NoRelease(_)) => false,
            // Unreachable now: ask again on the next tick.
            Err(_) => return,
        },
    };
    *live.published.lock().unwrap_or_else(PoisonError::into_inner) = Some(published);
    if !published {
        return;
    }
    let home = commander.home().cloned();
    let machines = commander.read(|core| core.machines()).await;
    for machine in machines {
        if Some(&machine.id) == home.as_ref() || machine.status != MachineStatus::Online {
            continue;
        }
        let Some(theirs) = ftll_release::version_of(&machine.software) else {
            continue;
        };
        if theirs >= current {
            live.state().machines.remove(&machine.id);
            continue;
        }
        {
            let state = live.state();
            if let Some(follow) = state.machines.get(&machine.id)
                && follow.version == current
                && follow.at.elapsed() < RETRY_MACHINE
            {
                continue;
            }
        }
        if running(commander, Some(&machine.id)).await > 0 {
            continue;
        }
        live.state().machines.insert(
            machine.id.clone(),
            Follow {
                version: current.clone(),
                at: Instant::now(),
                error: None,
            },
        );
        let (commander, tag, api) = (commander.clone(), tag.clone(), source.api().to_owned());
        tokio::spawn(async move {
            tracing::info!(machine = %machine.id, %tag, "a machine takes the commander's release");
            let id = RequestId(format!("update-release-{}-{tag}", machine.id));
            let outcome = forward(
                &commander,
                &machine.id,
                id,
                MachineCommand::Update(Command::Release { tag, source: api }),
                Delivery::Now,
            )
            .await;
            if let Err(error) = outcome {
                tracing::warn!(machine = %machine.id, %error, "a machine didn't take the release");
                if let Some(follow) = commander.releases().state().machines.get_mut(&machine.id) {
                    follow.error = Some(error.message);
                }
            }
        });
    }
}

/// The update loop, while the commander runs.
pub async fn run(commander: Weak<Commander>) {
    let timing = timing();
    if let Some(strong) = commander.upgrade() {
        restore(&strong).await;
        let live = strong.releases();
        let _ = tokio::time::timeout(timing.first, live.wake.notified()).await;
    }
    loop {
        let Some(strong) = commander.upgrade() else { return };
        let due = strong
            .releases()
            .state()
            .last_check
            .is_none_or(|at| at.elapsed() >= timing.every);
        if due {
            check(&strong).await;
        }
        maybe_apply(&strong).await;
        follow(&strong).await;
        let tick = strong
            .releases()
            .configured
            .get()
            .map_or(timing.tick, |(_, tick)| *tick);
        let wake = async {
            strong.releases().wake.notified().await;
        };
        let _ = tokio::time::timeout(tick, wake).await;
    }
}

/// What a client sees.
pub async fn status(commander: &Arc<Commander>) -> Status {
    let (channel, auto, window) = policy(commander).await;
    let machines = commander.read(|core| core.machines()).await;
    let live = commander.releases();
    let unsupported = match live.apply.get().map(|apply| apply.target()) {
        None => Some("this commander can't put a release in place itself".to_owned()),
        Some(Err(reason)) => Some(reason),
        Some(Ok(_)) => None,
    };
    let state = live.state();
    let machines = machines
        .into_iter()
        .map(|machine| {
            let version = ftll_release::version_of(&machine.software);
            let follow = state.machines.get(&machine.id);
            MachineVersion {
                name: machine.display_name().to_owned(),
                online: machine.status == MachineStatus::Online,
                updating: follow.is_some_and(|f| f.error.is_none() && version.as_ref() != Some(&f.version)),
                error: follow.and_then(|f| f.error.clone()),
                version: version.map(|v| v.to_string()),
                machine: machine.id,
            }
        })
        .collect();
    Status {
        channel: channel.name().to_owned(),
        auto,
        window,
        current: current().to_string(),
        available: state.available.as_ref().map(|release| Available {
            version: release.version.to_string(),
            tag: release.tag.clone(),
            notes: release.notes.clone(),
            published: release.published.clone(),
        }),
        checked: state.checked.clone(),
        phase: state.phase.clone(),
        machines,
        unsupported,
    }
}

/// `update.status`, `update.check` and `update.now` from an app.
pub async fn command(commander: &Arc<Commander>, command: Command) -> Result<Reply, RpcError> {
    match command {
        Command::Check => check(commander).await,
        Command::Now => {
            let staged = commander.releases().state().staged.is_some();
            if !staged {
                check(commander).await;
            }
            let live = commander.releases();
            if let Some(reason) = live.apply.get().map_or(
                Some("this commander can't put a release in place itself".to_owned()),
                |apply| apply.target().err(),
            ) {
                return Err(RpcError::new(ErrorCode::Unsupported, reason));
            }
            {
                let mut state = live.state();
                state.forced = true;
                state.failed = None;
            }
            live.wake.notify_one();
        }
        Command::Status => {}
        _ => return Err(internal("not an auto-update command")),
    }
    Ok(Reply::Release(wire::Reply::Status {
        status: status(commander).await,
    }))
}
