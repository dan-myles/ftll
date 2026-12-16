//! A consistent copy of a commander's databases, taken with SQLite's online backup API while the
//! commander may be running and writing: never a file copy of a live database.
//!
//! Each database is copied in one backup step, under one read transaction of its own, so each copy
//! is a moment of that database. Across databases the order makes the whole consistent: the
//! commander's database first, then each satellite log's mirror. A mirror is only ever ahead of
//! what the commander's database says of it (its `relayed` cursor, the threads its hub tables
//! name), never behind, and [`crate::Core::open`] already finishes that case after a crash: it
//! relays what was mirrored but not yet relayed. A mirror made after the commander's copy isn't
//! in that copy's `mirrors` table, so it is left out, as a machine that registered a moment later.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ftll_protocol::LogId;
use rusqlite::{Connection, OpenFlags, backup::StepResult};

use crate::core::{DATABASE, MIRRORS};

/// What the app chose for who can reach the commander; small, and carried along.
pub const REACH: &str = crate::reach::FILE;

/// How long a copy waits for a database another connection holds exclusively.
const BUSY: Duration = Duration::from_secs(30);
/// How often a busy copy tries again, until [`BUSY`] runs out.
const RETRY: Duration = Duration::from_millis(50);

/// What [`databases`] copied, relative to the folder it copied into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The commander's log, from the copy.
    pub log: LogId,
    /// Every file copied, `commander.sqlite` first.
    pub files: Vec<PathBuf>,
    /// Their sizes, summed.
    pub bytes: u64,
}

fn no_commander(dir: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!("there is no construct in {}", dir.display()),
    )
}

/// Copies the commander's databases in `dir` into `into` (made if missing): `commander.sqlite`,
/// every mirror it lists under `mirrors/`, and `reach.json`. Blocking.
pub fn databases(dir: &Path, into: &Path) -> io::Result<Snapshot> {
    with_progress(dir, into, |_| {})
}

pub(super) fn with_progress(
    dir: &Path,
    into: &Path,
    mut report: impl FnMut(ftll_protocol::backup::Progress),
) -> io::Result<Snapshot> {
    use ftll_protocol::backup::Progress;

    let source = dir.join(DATABASE);
    if !source.is_file() {
        return Err(no_commander(dir));
    }
    std::fs::create_dir_all(into)?;
    let mut files = vec![PathBuf::from(DATABASE)];
    let mut bytes = online_copy(&source, &into.join(DATABASE))?;
    let (log, mirrors) = {
        let copy = Connection::open(into.join(DATABASE)).map_err(io::Error::other)?;
        // Each mirror is copied later and can already contain another batch.
        // The restored commander must inspect it for unrelayed events. Backups
        // can also run before the first migration that added this column.
        if copy
            .column_exists(None, "mirrors", "resume")
            .map_err(io::Error::other)?
        {
            copy.execute("UPDATE mirrors SET resume = NULL WHERE resume IS NOT NULL", [])
                .map_err(io::Error::other)?;
        }
        let log: String = copy
            .query_row("SELECT value FROM meta WHERE key = 'log'", [], |row| row.get(0))
            .map_err(|error| io::Error::other(format!("the construct's database has no log id: {error}")))?;
        let mut statement = copy
            .prepare("SELECT log, relayed FROM mirrors ORDER BY log")
            .map_err(io::Error::other)?;
        let mirrors = statement
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, u64>(1)?)))
            .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())
            .map_err(io::Error::other)?;
        (LogId(log), mirrors)
    };
    let mut copies = Vec::with_capacity(mirrors.len());
    for (mirror, relayed) in mirrors {
        let from = crate::mirror::path(&dir.join(MIRRORS), &LogId(mirror)).map_err(io::Error::other)?;
        // A missing empty mirror can be recreated. A relayed mirror must be copied.
        if relayed != 0 || from.try_exists()? {
            copies.push(from);
        }
    }
    let total = 1 + copies.len() as u64;
    report(Progress { completed: 1, total });
    if !copies.is_empty() {
        std::fs::create_dir_all(into.join(MIRRORS))?;
    }
    for from in copies {
        let relative = Path::new(MIRRORS).join(from.file_name().expect("a mirror file has a name"));
        bytes += online_copy(&from, &into.join(&relative))?;
        files.push(relative);
        report(Progress {
            completed: files.len() as u64,
            total,
        });
    }
    match std::fs::read(dir.join(REACH)) {
        Ok(reach) => {
            write_synced(&into.join(REACH), &reach)?;
            bytes += reach.len() as u64;
            files.push(PathBuf::from(REACH));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    Ok(Snapshot { log, files, bytes })
}

/// Copies the SQLite database `from` to `to` (replaced if there) with the online backup API, in
/// one step, and leaves the copy a single self-contained file. Returns its size. Blocking.
pub fn online_copy(from: &Path, to: &Path) -> io::Result<u64> {
    // Read-write without create: a reader of a WAL database needs its shared-memory file, and a
    // database that isn't there must not be made empty here.
    let source = Connection::open_with_flags(
        from,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| io::Error::other(format!("could not open {}: {error}", from.display())))?;
    source.busy_timeout(BUSY).map_err(io::Error::other)?;
    for stale in [
        to.to_path_buf(),
        with_suffix(to, "-wal"),
        with_suffix(to, "-journal"),
    ] {
        match std::fs::remove_file(&stale) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    let mut copy = Connection::open(to).map_err(io::Error::other)?;
    {
        let backup = rusqlite::backup::Backup::new(&source, &mut copy).map_err(io::Error::other)?;
        let mut waited = Duration::ZERO;
        loop {
            match backup.step(-1).map_err(io::Error::other)? {
                StepResult::Done => break,
                StepResult::More => continue,
                StepResult::Busy | StepResult::Locked if waited < BUSY => {
                    std::thread::sleep(RETRY);
                    waited += RETRY;
                }
                StepResult::Busy | StepResult::Locked => {
                    return Err(io::Error::other(format!(
                        "{} stayed locked for {}s; try again",
                        from.display(),
                        BUSY.as_secs()
                    )));
                }
                // `StepResult` is non-exhaustive.
                _ => continue,
            }
        }
    }
    // One file, no write-ahead log beside it: whatever opens it next sets its own mode.
    copy.pragma_update(None, "journal_mode", "DELETE")
        .map_err(io::Error::other)?;
    drop(copy);
    let file = std::fs::File::open(to)?;
    file.sync_all()?;
    Ok(file.metadata()?.len())
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Writes `bytes` to `path` and syncs them. Blocking.
pub fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Syncs the folder `dir`, so a rename into it survives a power cut. Blocking.
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::fs::File::open(dir)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftll_protocol::backup::Progress;

    #[test]
    fn progress_counts_finished_database_copies_and_skips_absent_empty_mirrors() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        drop(crate::Core::open(dir).unwrap());
        let db = Connection::open(dir.join(DATABASE)).unwrap();
        db.execute(
            "INSERT INTO mirrors (log, machine) VALUES ('present', 'one'), ('missing', 'two')",
            [],
        )
        .unwrap();
        let mirror = Path::new(MIRRORS).join("present.sqlite");
        Connection::open(dir.join(&mirror))
            .unwrap()
            .execute("CREATE TABLE example (value TEXT)", [])
            .unwrap();
        let dest = dir.join("snapshot");
        let mut steps = Vec::new();
        with_progress(dir, &dest, |step| {
            assert!(dest.join(DATABASE).is_file());
            assert_eq!(dest.join(&mirror).is_file(), step.completed == 2);
            steps.push(step);
        })
        .unwrap();
        assert_eq!(
            steps,
            [
                Progress {
                    completed: 1,
                    total: 2
                },
                Progress {
                    completed: 2,
                    total: 2
                }
            ]
        );
    }
}
