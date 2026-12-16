//! Check the live WAL through a read-only connection. A normal store open can
//! create or migrate the database. All stores on the machine share one deadline.
use std::path::Path;
use std::time::Instant;

use ftll_protocol::machine::{Finding, FindingArea};
use rusqlite::{Connection, ErrorCode, OpenFlags};

use super::{PATIENCE, fail, note, ok};

pub(super) fn check(dir: &Path) -> Vec<Finding> {
    let deadline = Instant::now() + PATIENCE;
    let commander = dir.join(ftll_commander::config::FOLDER);
    let mut findings = Vec::new();
    let mut inspect = |path: &Path| {
        if Instant::now() >= deadline || findings.len() >= 256 {
            findings.push(note(
                "The store check reached its limit before checking every database.".into(),
            ));
            return false;
        }
        match path.try_exists() {
            Ok(false) => (),
            Err(error) => findings.push(note(format!("Couldn't reach {}. {error}", path.display()))),
            Ok(true) => findings.push(database(path, deadline)),
        }
        true
    };
    let primary = [
        commander.join(ftll_commander::core::DATABASE),
        dir.join(ftll_satellite::layout::SATELLITE)
            .join(ftll_satellite::config::DATABASE),
        dir.join(ftll_satellite::config::DATABASE),
    ];
    if primary.iter().all(|path| inspect(path))
        && let Err(error) = mirrors(&commander, deadline, inspect)
    {
        findings.push(note(format!("Couldn't check all mirror databases. {error}")));
    }
    for finding in &mut findings {
        finding.area = Some(FindingArea::Store);
    }
    findings
}

fn mirrors(dir: &Path, deadline: Instant, mut inspect: impl FnMut(&Path) -> bool) -> std::io::Result<()> {
    let mirrors = dir.join(ftll_commander::core::MIRRORS);
    if mirrors.try_exists()? {
        for entry in std::fs::read_dir(mirrors)? {
            if Instant::now() >= deadline {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            let entry = entry?;
            if entry.path().extension().is_some_and(|ext| ext == "sqlite")
                && entry.file_type()?.is_file()
                && !inspect(&entry.path())
            {
                break;
            }
        }
    }
    Ok(())
}

fn database(path: &Path, deadline: Instant) -> Finding {
    let check = || -> rusqlite::Result<bool> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(deadline.saturating_duration_since(Instant::now()))?;
        db.progress_handler(1000, Some(move || Instant::now() >= deadline));
        let snapshot = db.unchecked_transaction()?;
        // SQLite accepts an empty database or a log with a missing projection.
        let log: bool = snapshot.query_row(
            "SELECT length(value) > 0 FROM meta WHERE key = 'log'",
            [],
            |row| row.get(0),
        )?;
        let tables: u32 = snapshot.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type = 'table'
             AND name IN ('events','projects','threads','runs','items','receipts')",
            [],
            |row| row.get(0),
        )?;
        let result: String = snapshot.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
        Ok(log && tables == 6 && result == "ok")
    };
    let name = path.display();
    let outcome = check();
    if Instant::now() >= deadline
        || matches!(
            outcome
                .as_ref()
                .err()
                .and_then(rusqlite::Error::sqlite_error_code),
            Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked | ErrorCode::OperationInterrupted)
        )
    {
        return note(format!("The check of {name} didn't finish. Run checks again."));
    }
    match outcome {
        Ok(true) => ok(format!("Store integrity passed for {name}.")),
        Ok(false) => fail(format!("The store at {name} failed its integrity check.")),
        Err(error) => fail(format!("Couldn't verify the store at {name}. {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftll_protocol::setup::Verdict;
    use std::fs;

    #[test]
    fn a_live_log_passes_but_corruption_and_a_missing_table_stay_untouched() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        assert!(check(dir).is_empty());
        assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
        let commander = dir.join(ftll_commander::config::FOLDER);
        let _running = ftll_commander::Core::open(&commander).unwrap();
        let log = commander.join(ftll_commander::core::DATABASE);
        let mirrors = commander.join(ftll_commander::core::MIRRORS);
        let damaged = mirrors.join("damaged.sqlite");
        let missing = mirrors.join("missing.sqlite");
        let db = Connection::open(&log).unwrap();
        db.execute("VACUUM INTO ?1", [missing.to_str().unwrap()]).unwrap();
        let mut corrupt = fs::read(&missing).unwrap();
        Connection::open(&missing)
            .unwrap()
            .execute("DROP TABLE events", [])
            .unwrap();
        let incomplete = fs::read(&missing).unwrap();
        corrupt[0] = 0;
        fs::write(&damaged, &corrupt).unwrap();

        let findings = check(dir);
        let verdict = |path: &Path| {
            findings
                .iter()
                .find(|f| f.sentence.contains(path.to_str().unwrap()))
                .unwrap()
                .verdict
        };
        assert!(findings.iter().all(|f| f.area == Some(FindingArea::Store)));
        assert_eq!(verdict(&log), Verdict::Ok);
        assert_eq!(verdict(&damaged), Verdict::Fail);
        assert_eq!(verdict(&missing), Verdict::Fail);
        assert_eq!(fs::read(damaged).unwrap(), corrupt);
        assert_eq!(fs::read(missing).unwrap(), incomplete);
        assert_eq!(database(&log, Instant::now()).verdict, Verdict::Note);
    }
}
