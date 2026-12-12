//! Local timing summaries from the satellite's existing projections. Return only fixed
//! operation names, counts and times. No transcript, arguments or paths leave the database.

use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    path::Path,
    time::{Duration, Instant},
};

const LIMIT: usize = 100_000;

#[derive(Debug, Serialize)]
pub struct Summary {
    pub spans: Vec<Span>,
    pub truncated: bool,
}

#[derive(Debug, Serialize)]
pub struct Span {
    pub name: &'static str,
    pub count: usize,
    pub p50_ms: i64,
    pub p90_ms: i64,
    pub max_ms: i64,
    pub failed: usize,
    pub interrupted: usize,
}

#[derive(Default)]
struct Times {
    ms: Vec<i64>,
    failed: usize,
    interrupted: usize,
}

/// Reads either a standalone satellite or the satellite under an `ftll up` directory.
/// The CLI calls this off the async runtime, as it does for other local checks.
pub fn summary(dir: &Path, since_ms: Option<i64>) -> Result<Option<Summary>, String> {
    let db = crate::config::DATABASE;
    let mut path = dir.join("satellite").join(db);
    if !path.try_exists().map_err(|e| e.to_string())? {
        path = dir.join(db);
        if !path.try_exists().map_err(|e| e.to_string())? {
            return Ok(None);
        }
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags).map_err(|e| e.to_string())?;
    conn.busy_timeout(Duration::from_millis(250))
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(3);
    conn.progress_handler(2000, Some(move || Instant::now() > deadline));
    collect(&conn, since_ms.unwrap_or_default())
        .map(Some)
        .map_err(|e| e.to_string())
}

fn collect(conn: &Connection, since: i64) -> rusqlite::Result<Summary> {
    let mut groups = BTreeMap::<_, Times>::new();
    let mut truncated = false;
    for (table, kind) in [("runs", "'run'"), ("items", "json_extract(json,'$.body.type')")] {
        let mut q = conn.prepare(&format!(
            "SELECT {kind}, status, json_extract(json,'$.started_at'), json_extract(json,'$.ended_at')
             FROM {table} ORDER BY rowid DESC LIMIT ?1"
        ))?;
        let mut rows = q.query([LIMIT + 1])?;
        let mut seen = 0;
        while let Some(row) = rows.next()? {
            if seen == LIMIT {
                truncated = true;
                break;
            }
            seen += 1;
            let (Some(start), Some(end)) = (row.get::<_, Option<i64>>(2)?, row.get::<_, Option<i64>>(3)?)
            else {
                continue;
            };
            if end < since || end < start {
                continue;
            }
            let name = match row.get_ref(0)?.as_str()? {
                "run" => "run",
                "command_execution" => "command",
                "tool" => "tool",
                "compaction" => "compaction",
                "subagent" => "subagent",
                "file_change" => "edit",
                _ => continue,
            };
            let status = row.get_ref(1)?.as_str()?;
            let times = groups.entry(name).or_default();
            times.ms.push(end.saturating_sub(start));
            times.failed += usize::from(status == "failed");
            times.interrupted += usize::from(status == "interrupted");
        }
    }
    let mut spans: Vec<_> = groups
        .into_iter()
        .map(|(name, mut times)| {
            times.ms.sort_unstable();
            let count = times.ms.len();
            let percentile = |p: usize| times.ms[(count * p).div_ceil(100) - 1];
            Span {
                name,
                count,
                p50_ms: percentile(50),
                p90_ms: percentile(90),
                max_ms: percentile(100),
                failed: times.failed,
                interrupted: times.interrupted,
            }
        })
        .collect();
    spans.sort_by_key(|s| std::cmp::Reverse(s.count));
    Ok(Summary { spans, truncated })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_trace_filters_by_finish_time_and_never_returns_content() {
        let dir = tempfile::tempdir().unwrap();
        assert!(summary(dir.path(), None).unwrap().is_none());
        let nested = dir.path().join("satellite");
        std::fs::create_dir(&nested).unwrap();
        let conn = Connection::open(nested.join(crate::config::DATABASE)).unwrap();
        conn.execute_batch(r#"CREATE TABLE runs(status TEXT,json TEXT);
          CREATE TABLE items(status TEXT,json TEXT);
          INSERT INTO runs VALUES ('running','{"started_at":0}'),('completed','{"started_at":1,"ended_at":2}'),
            ('failed','{"started_at":10,"ended_at":40}'),('interrupted','{"started_at":30,"ended_at":50}');
          INSERT INTO items VALUES ('completed','{"started_at":20,"ended_at":33,"body":{"type":"tool","name":"private"}}');"#).unwrap();
        let result = summary(dir.path(), Some(33)).unwrap().unwrap();
        let run = &result.spans[0];
        assert_eq!(
            (
                run.name,
                run.count,
                run.p50_ms,
                run.p90_ms,
                run.failed,
                run.interrupted
            ),
            ("run", 2, 20, 30, 1, 1)
        );
        assert_eq!(result.spans[1].max_ms, 13);
        assert!(!serde_json::to_string(&result).unwrap().contains("private"));
    }
}
