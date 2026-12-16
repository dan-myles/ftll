//! Export, import and backup of the commander (unit P3, `docs/COMMANDER.md` §7.2).
//!
//! - [`snapshot`]: a consistent copy of the commander's databases, taken with SQLite's online
//!   backup API while it runs.
//! - [`bundle`]: `ftll export` and `ftll import`: the whole commander in one checksummed file,
//!   its secrets sealed with a passphrase.
//! - **Moving.** An export marked as a move leaves [`MOVED`] in the source's folder, and a
//!   commander there refuses to start until `--override` ([`check_start`]): two commanders never
//!   run one fleet. The bundle carries the commander's identity (certificate and iroh key), so
//!   machines and apps paired with it trust the new one; those that reach it over iroh find it by
//!   its key, and the rest are pointed at its new address (`ftll join`, or Connect in the app).
//! - **Backups.** Every night at [`NIGHTLY_AT`] (`backups.nightly`), and on "Back up now"
//!   (`backup.now`), the databases are copied into `backups/<name>/` in the data folder, blobs
//!   hard-linked beside them (they never change in place), and the oldest beyond `backups.keep`
//!   are removed. No secret is in a backup that isn't already sealed in the database; the key and
//!   identity stay where they are.
//! - **Restore** (`ftll backup restore NAME`, the commander stopped) keeps the current state as a
//!   `before-restore` backup, then swaps the backup's databases in under a journal
//!   ([`PENDING`]): a restore cut short is finished the next time anything takes the folder's
//!   lock, so the folder is never half one and half the other.

mod archive;
pub mod bundle;
pub mod snapshot;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use ftll_protocol::backup::{self as wire, Backup, Command, Reason, Reply, Status};
use ftll_protocol::{ErrorCode, Millis, RequestId, RpcError};
use serde::{Deserialize, Serialize};

use crate::Commander;
use crate::core::{DATABASE, MIRRORS};
use snapshot::sync_dir;

/// Under the commander's data folder.
pub const FOLDER: &str = "backups";
/// Each backup's own description, in its folder.
pub const INFO: &str = "backup.json";
/// Left in a commander's folder by an export marked as a move.
pub const MOVED: &str = "moved.json";
/// A restore under way: the journal [`finish_pending`] completes.
pub const PENDING: &str = "restore.pending";
/// When the nightly backup is taken, in the commander's time zone.
pub const NIGHTLY_AT: &str = "03:00";
/// How long after start the nightly backup first looks whether it is due, so short-lived
/// commanders (tests, a quick restart) don't copy themselves on every start.
const FIRST_LOOK: Duration = Duration::from_secs(10 * 60);
/// The longest the nightly loop sleeps between looks: a sleeping laptop wakes up late.
const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);
/// `backup.now` requests remembered, so a resent one answers again instead of taking another.
const REMEMBERED: usize = 32;

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

// Moving

/// Where a commander went: [`MOVED`]'s contents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    pub at: Millis,
    /// The bundle it was exported to.
    pub to: String,
}

/// The move marker in `dir`, if a move left one. Blocking.
pub fn moved(dir: &Path) -> io::Result<Option<Moved>> {
    match std::fs::read(dir.join(MOVED)) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes).unwrap_or(Moved {
            at: 0,
            to: "another machine".into(),
        }))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Leaves the move marker in `dir`. Blocking.
pub(crate) fn mark_moved(dir: &Path, to: &str) -> io::Result<()> {
    let marker = Moved {
        at: ftll_store::now(),
        to: to.to_owned(),
    };
    let temp = dir.join(format!("{MOVED}.tmp"));
    snapshot::write_synced(&temp, &serde_json::to_vec_pretty(&marker)?)?;
    std::fs::rename(&temp, dir.join(MOVED))?;
    sync_dir(dir)
}

/// Whether the commander in `dir` may start. One that was moved away refuses, unless
/// `override_moved`, which takes the marker away: this folder is the commander again. Blocking.
pub fn check_start(dir: &Path, override_moved: bool) -> io::Result<()> {
    let Some(marker) = moved(dir)? else {
        return Ok(());
    };
    if override_moved {
        tracing::warn!(to = %marker.to, "starting a construct that was moved away (--override); make sure the other one is stopped");
        std::fs::remove_file(dir.join(MOVED))?;
        return sync_dir(dir);
    }
    Err(io::Error::other(format!(
        "this construct was moved (exported to {}). It won't start here, so two constructs never run one fleet. \
         Run the imported one on the new machine, or start this one with --override if the move was undone",
        marker.to
    )))
}

// Backups

/// Each backup's description, as [`INFO`].
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Info {
    at: Millis,
    reason: String,
    log: String,
    bytes: u64,
    ftll: String,
}

/// The backup folder of the commander in `dir`.
pub fn folder(dir: &Path) -> PathBuf {
    dir.join(FOLDER)
}

/// A backup's folder name: its time in UTC and why, unique in `backups`.
fn name_for(backups: &Path, at: Millis, reason: Reason) -> String {
    let stamp = jiff::Timestamp::from_millisecond(at)
        .map(|t| t.strftime("%Y%m%d-%H%M%S").to_string())
        .unwrap_or_else(|_| at.to_string());
    let base = format!("{stamp}-{}", reason.name());
    let mut name = base.clone();
    let mut n = 2;
    while backups.join(&name).exists() {
        name = format!("{base}-{n}");
        n += 1;
    }
    name
}

/// Whether `name` could be a backup's folder: no path in it.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name.len() <= 128
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The backups of the commander in `dir`, newest first. Blocking.
pub fn list(dir: &Path) -> io::Result<Vec<Backup>> {
    let mut backups = Vec::new();
    let read = match std::fs::read_dir(folder(dir)) {
        Ok(read) => read,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(backups),
        Err(error) => return Err(error),
    };
    for item in read {
        let item = item?;
        let name = item.file_name().to_string_lossy().into_owned();
        if !plain(&name) {
            continue;
        }
        let Ok(bytes) = std::fs::read(item.path().join(INFO)) else {
            continue;
        };
        let Ok(info) = serde_json::from_slice::<Info>(&bytes) else {
            continue;
        };
        backups.push(Backup {
            name,
            at: info.at,
            reason: Reason::parse(&info.reason).unwrap_or(Reason::Manual),
            bytes: info.bytes,
        });
    }
    backups.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.name.cmp(&a.name)));
    Ok(backups)
}

/// Links every blob in `from` into `to` (copying where a link can't be made). Blocking.
fn link_blobs(from: &Path, to: &Path) -> io::Result<()> {
    let read = match std::fs::read_dir(from) {
        Ok(read) => read,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    std::fs::create_dir_all(to)?;
    for item in read {
        let item = item?;
        let name = item.file_name();
        let named = name.to_string_lossy();
        if !item.file_type()?.is_file() || ftll_protocol::lane::BlobId::parse(&named).is_none() {
            continue;
        }
        let target = to.join(&name);
        if target.exists() {
            continue;
        }
        if std::fs::hard_link(item.path(), &target).is_err() {
            std::fs::copy(item.path(), &target)?;
        }
    }
    Ok(())
}

/// Takes a backup of the commander in `dir` (running or not) and keeps the newest `keep`.
/// Blocking.
pub fn take(dir: &Path, reason: Reason, keep: u32) -> io::Result<Backup> {
    take_reporting(dir, reason, keep, |_| {})
}

fn take_reporting(
    dir: &Path,
    reason: Reason,
    keep: u32,
    report: impl FnMut(wire::Progress),
) -> io::Result<Backup> {
    let backups = folder(dir);
    std::fs::create_dir_all(&backups)?;
    // A backup cut short by a crash; backups in one commander are taken one at a time.
    for item in std::fs::read_dir(&backups)?.flatten() {
        if item.file_name().to_string_lossy().starts_with(".tmp-") {
            let _ = std::fs::remove_dir_all(item.path());
        }
    }
    let at = ftll_store::now();
    let name = name_for(&backups, at, reason);
    let staging = backups.join(format!(".tmp-{name}"));
    let taken = (|| -> io::Result<u64> {
        let snapshot = snapshot::with_progress(dir, &staging, report)?;
        link_blobs(
            &dir.join(crate::blobs::FOLDER),
            &staging.join(crate::blobs::FOLDER),
        )?;
        let info = Info {
            at,
            reason: reason.name().into(),
            log: snapshot.log.as_str().into(),
            bytes: snapshot.bytes,
            ftll: env!("CARGO_PKG_VERSION").into(),
        };
        snapshot::write_synced(&staging.join(INFO), &serde_json::to_vec_pretty(&info)?)?;
        sync_dir(&staging)?;
        std::fs::rename(&staging, backups.join(&name))?;
        sync_dir(&backups)?;
        Ok(snapshot.bytes)
    })();
    let bytes = match taken {
        Ok(bytes) => bytes,
        Err(error) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(error);
        }
    };
    rotate(dir, keep)?;
    Ok(Backup {
        name,
        at,
        reason,
        bytes,
    })
}

/// Removes the oldest backups beyond `keep`. Blocking.
fn rotate(dir: &Path, keep: u32) -> io::Result<()> {
    let keep = usize::try_from(keep.max(1)).unwrap_or(usize::MAX);
    for old in list(dir)?.into_iter().skip(keep) {
        tracing::info!(backup = %old.name, "removed an old backup");
        std::fs::remove_dir_all(folder(dir).join(&old.name))?;
    }
    Ok(())
}

// Restoring

/// A restore's journal: the folder its files are staged in.
#[derive(Debug, Serialize, Deserialize)]
struct Pending {
    stage: String,
}

fn remove_if_there(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn database_files(dir: &Path, name: &str) -> [PathBuf; 4] {
    [
        dir.join(format!("{name}-wal")),
        dir.join(format!("{name}-shm")),
        dir.join(format!("{name}-journal")),
        dir.join(name),
    ]
}

/// Finishes a restore a crash cut short in `dir`, if there is one. Each step can run again, so
/// a crash in here is finished the same way. Blocking; under the folder's lock.
pub fn finish_pending(dir: &Path) -> io::Result<()> {
    let journal = dir.join(PENDING);
    let pending: Pending = match std::fs::read(&journal) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|error| io::Error::other(format!("{PENDING}: {error}")))?
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if !plain(pending.stage.trim_start_matches('.')) {
        return Err(io::Error::other(format!("{PENDING} names a folder it may not")));
    }
    let stage = folder(dir).join(&pending.stage);
    // The database: the live one and its logs go first, so no stale log is replayed into the
    // restored file.
    if stage.join(DATABASE).is_file() {
        for file in database_files(dir, DATABASE) {
            remove_if_there(&file)?;
        }
        std::fs::rename(stage.join(DATABASE), dir.join(DATABASE))?;
    }
    if stage.join(MIRRORS).is_dir() {
        let old = folder(dir).join(format!("{}.old-mirrors", pending.stage));
        if dir.join(MIRRORS).exists() {
            if old.exists() {
                std::fs::remove_dir_all(&old)?;
            }
            std::fs::rename(dir.join(MIRRORS), &old)?;
        }
        std::fs::rename(stage.join(MIRRORS), dir.join(MIRRORS))?;
        if old.exists() {
            std::fs::remove_dir_all(&old)?;
        }
    }
    if stage.join(snapshot::REACH).is_file() {
        std::fs::rename(stage.join(snapshot::REACH), dir.join(snapshot::REACH))?;
    }
    sync_dir(dir)?;
    if stage.exists() {
        std::fs::remove_dir_all(&stage)?;
    }
    std::fs::remove_file(&journal)?;
    sync_dir(dir)?;
    tracing::info!("finished restoring a backup");
    Ok(())
}

/// What a restore did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    pub restored: Backup,
    /// The state before, kept as a backup so the restore can be undone.
    pub before: Backup,
}

/// Restores the backup `name` into the commander in `dir`, which must be stopped (this takes its
/// folder's lock). The state before is kept as a `before-restore` backup first. `at_swap` runs
/// once the journal is written, before the swap (tests stop the process there). Blocking.
pub fn restore(dir: &Path, name: &str, at_swap: impl FnOnce()) -> io::Result<Restored> {
    if !plain(name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("no backup named {name:?}"),
        ));
    }
    let _lock = restore_lock(dir)?;
    let restored = list(dir)?
        .into_iter()
        .find(|backup| backup.name == name)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("no backup named {name}; `ftll backup list` shows them"),
            )
        })?;
    let source = folder(dir).join(name);
    restore_from(dir, &source, restored, at_swap)
}

fn restore_lock(dir: &Path) -> io::Result<crate::CommanderLock> {
    crate::lock(dir).map_err(|_| {
        io::Error::other(
            "a restore needs the construct stopped: quit FTLL, or stop its service, and restore again",
        )
    })
}

/// Restore an exported backup only on the Construct that owns its databases and keys.
pub fn restore_archive(dir: &Path, file: &Path) -> io::Result<Restored> {
    let _lock = restore_lock(dir)?;
    let source = tempfile::tempdir_in(dir)?;
    let restored = archive::extract(dir, file, source.path())?;
    restore_from(dir, source.path(), restored, || {})
}

fn restore_from(dir: &Path, source: &Path, restored: Backup, at_swap: impl FnOnce()) -> io::Result<Restored> {
    // Nothing rotated away now, so the backup being restored stays; the next backup rotates.
    let before = take(dir, Reason::BeforeRestore, u32::MAX)?;
    let stage_name = format!(".restore-{}", ftll_store::now());
    let stage = folder(dir).join(&stage_name);
    let _ = std::fs::remove_dir_all(&stage);
    std::fs::create_dir_all(&stage)?;
    snapshot::online_copy(&source.join(DATABASE), &stage.join(DATABASE))?;
    if let Ok(read) = std::fs::read_dir(source.join(MIRRORS)) {
        std::fs::create_dir_all(stage.join(MIRRORS))?;
        for item in read {
            let item = item?;
            snapshot::online_copy(&item.path(), &stage.join(MIRRORS).join(item.file_name()))?;
        }
    } else {
        std::fs::create_dir_all(stage.join(MIRRORS))?;
    }
    if source.join(snapshot::REACH).is_file() {
        std::fs::copy(source.join(snapshot::REACH), stage.join(snapshot::REACH))?;
    }
    // Blobs the backup has and the live folder lost.
    link_blobs(
        &source.join(crate::blobs::FOLDER),
        &dir.join(crate::blobs::FOLDER),
    )?;
    sync_dir(&stage)?;
    let journal = dir.join(format!("{PENDING}.tmp"));
    snapshot::write_synced(&journal, &serde_json::to_vec(&Pending { stage: stage_name })?)?;
    std::fs::rename(&journal, dir.join(PENDING))?;
    sync_dir(dir)?;
    at_swap();
    finish_pending(dir)?;
    Ok(Restored { restored, before })
}

// The running commander

/// Backups' live state beside the core.
pub struct Live {
    /// Coalesce backup requests, but never count an export as a new backup.
    taking: tokio::sync::Mutex<()>,
    /// Rotation cannot remove a backup while an admin is exporting it.
    rotation: Arc<tokio::sync::Mutex<()>>,
    state: Arc<Mutex<State>>,
    pub(crate) exports: crate::blobs::Blobs,
}

#[derive(Default)]
struct State {
    running: bool,
    progress: Option<wire::Progress>,
    error: Option<String>,
    /// Recent `backup.now` requests.
    answered: std::collections::VecDeque<RequestId>,
    exported: std::collections::VecDeque<(RequestId, wire::Archive)>,
}

impl Live {
    pub(crate) fn new(dir: &Path) -> Self {
        Self {
            taking: Default::default(),
            rotation: Default::default(),
            state: Default::default(),
            exports: crate::blobs::Blobs::new(dir.join(archive::EXPORTS)),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// `backups.nightly` and `backups.keep`, as the commander's settings have them.
async fn policy(commander: &Commander) -> (bool, u32) {
    commander
        .read(|core| {
            let values = crate::settings::store::load(core.conn()).ok()?;
            let nightly = values
                .resolve("backups.nightly", None, None)
                .value
                .as_bool()
                .unwrap_or(true);
            let keep = values
                .resolve("backups.keep", None, None)
                .value
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(wire::KEEP)
                .clamp(1, wire::MAX_KEEP);
            Some((nightly, keep))
        })
        .await
        .unwrap_or((true, wire::KEEP))
}

async fn dir_of(commander: &Commander) -> PathBuf {
    commander.read(|core| core.dir().to_path_buf()).await
}

/// What a client sees.
pub async fn status(commander: &Commander) -> Result<Status, RpcError> {
    let dir = dir_of(commander).await;
    let (nightly, keep) = policy(commander).await;
    // Observe activity before listing. If the copy finishes during the read the
    // client will poll once more, instead of accepting an old list as final.
    let (running, progress, error) = {
        let state = commander.backups().state();
        (state.running, state.progress, state.error.clone())
    };
    let listed = dir.clone();
    let backups = tokio::task::spawn_blocking(move || list(&listed))
        .await
        .map_err(internal)?
        .map_err(internal)?;
    Ok(Status {
        folder: folder(&dir).display().to_string(),
        backups,
        keep,
        nightly,
        running,
        progress,
        error,
    })
}

/// Takes a backup now, or waits for the one being taken. Returns whether this call took it.
pub async fn now(commander: &Commander, reason: Reason) -> Result<bool, RpcError> {
    let live = commander.backups();
    let (guard, took) = match live.taking.try_lock() {
        Ok(guard) => (guard, true),
        // One is being taken: it is as new as the one asked for. Wait for it.
        Err(_) => (live.taking.lock().await, false),
    };
    if !took {
        drop(guard);
        return Ok(false);
    }
    let dir = dir_of(commander).await;
    let (_, keep) = policy(commander).await;
    let rotation = live.rotation.clone().lock_owned().await;
    live.state().running = true;
    let state = live.state.clone();
    let taken = tokio::task::spawn_blocking(move || {
        let _rotation = rotation;
        take_reporting(&dir, reason, keep, |progress| {
            state.lock().unwrap_or_else(PoisonError::into_inner).progress = Some(progress);
        })
    })
    .await
    .unwrap_or_else(|error| Err(io::Error::other(error)));
    let result = {
        let mut state = live.state();
        state.running = false;
        state.progress = None;
        match taken {
            Ok(backup) => {
                tracing::info!(backup = %backup.name, bytes = backup.bytes, "took a backup");
                state.error = None;
                Ok(true)
            }
            Err(error) => {
                // The raw error stays in the log; people read what to do about it.
                tracing::warn!(%error, "a backup failed");
                let said = plain_failure(&error);
                state.error = Some(said.clone());
                Err(internal(said))
            }
        }
    };
    drop(guard);
    result
}

/// Why a backup failed, in plain words with the fix, for the common causes; else as the OS said.
pub fn plain_failure(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
            "the disk is full. Free some space, then back up again".into()
        }
        io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
            "FTLL can't write to its backup folder. Check that the folder and its disk are writable, then back up again"
                .into()
        }
        _ if error.raw_os_error() == Some(28) => "the disk is full. Free some space, then back up again".into(),
        _ => error.to_string(),
    }
}

/// Answers one `backup.*` command from a client.
pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    command: Command,
) -> Result<ftll_protocol::Reply, RpcError> {
    if let Command::Export { name } = command {
        let dir = dir_of(commander).await;
        let rotation = commander.backups().rotation.clone().lock_owned().await;
        let live = commander.backups();
        let cached = live
            .state()
            .exported
            .iter()
            .find(|(request, archive)| request == &id && archive.name == name)
            .map(|(_, archive)| archive.clone());
        if let Some(archive) = cached {
            return Ok(ftll_protocol::Reply::Backup(Reply::Exported { archive }));
        }
        let state = live.state.clone();
        let archive = tokio::task::spawn_blocking(move || {
            let _rotation = rotation;
            let archive = archive::export(&dir, &name)?;
            let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
            state.exported.push_back((id, archive.clone()));
            while state.exported.len() > REMEMBERED {
                state.exported.pop_front();
            }
            Ok::<_, io::Error>(archive)
        })
        .await
        .map_err(internal)?
        .map_err(internal)?;
        return Ok(ftll_protocol::Reply::Backup(Reply::Exported { archive }));
    }
    if command == Command::Now {
        let resent = commander.backups().state().answered.contains(&id);
        if !resent {
            now(commander, Reason::Manual).await?;
            let mut state = commander.backups().state();
            state.answered.push_back(id);
            while state.answered.len() > REMEMBERED {
                state.answered.pop_front();
            }
        }
    }
    Ok(ftll_protocol::Reply::Backup(Reply::Status {
        status: status(commander).await?,
    }))
}

/// The latest nightly slot at or before `now` in `zone` (a tz name), if the zone is known.
pub fn nightly_slot(now: Millis, zone: &str) -> Option<Millis> {
    const DAY: Millis = 24 * 60 * 60 * 1000;
    let schedule = ftll_protocol::automation::Schedule::FixedTime {
        time: NIGHTLY_AT.into(),
        weekdays: Vec::new(),
        timezone: zone.to_owned(),
    };
    crate::scheduler::schedule::next_after(&schedule, now - DAY, now - DAY).filter(|at| *at <= now)
}

/// Whether a nightly backup is due at `now`: none since the latest slot.
pub fn nightly_due(now: Millis, zone: &str, backups: &[Backup]) -> bool {
    let Some(slot) = nightly_slot(now, zone) else {
        return false;
    };
    !backups
        .iter()
        .any(|backup| backup.reason == Reason::Nightly && backup.at >= slot)
}

/// The nightly backup, while the commander runs.
pub async fn run(commander: Weak<Commander>) {
    tokio::time::sleep(FIRST_LOOK).await;
    loop {
        let Some(strong) = commander.upgrade() else {
            return;
        };
        let (nightly, _) = policy(&strong).await;
        if nightly {
            let dir = dir_of(&strong).await;
            let backups = tokio::task::spawn_blocking(move || list(&dir))
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default();
            if nightly_due(ftll_store::now(), crate::scheduler::local_zone(), &backups) {
                let _ = now(&strong, Reason::Nightly).await;
            }
        }
        drop(strong);
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nightly_backup_is_due_once_per_slot() {
        // 2026-12-11 12:00 UTC: today's 03:00 slot has passed.
        let noon = jiff::Timestamp::from_second(1_796_990_400)
            .unwrap()
            .as_millisecond();
        let slot = nightly_slot(noon, "UTC").unwrap();
        assert_eq!(noon - slot, 9 * 60 * 60 * 1000);
        let backup = |at, reason| Backup {
            name: "b".into(),
            at,
            reason,
            bytes: 0,
        };
        assert!(nightly_due(noon, "UTC", &[]));
        // A manual backup isn't the nightly one.
        assert!(nightly_due(noon, "UTC", &[backup(noon - 1000, Reason::Manual)]));
        assert!(nightly_due(noon, "UTC", &[backup(slot - 1, Reason::Nightly)]));
        assert!(!nightly_due(noon, "UTC", &[backup(slot + 1, Reason::Nightly)]));
    }
}
