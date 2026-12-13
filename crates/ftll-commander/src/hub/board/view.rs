//! What clients see of a Board: one page at a time ([`page`]), on `subscribe_board`
//! ([`subscribe`]). A page is a handful of indexed queries whatever the Board's size: the tasks or
//! posts the view asks for, its total, the label facets, the counts by status, and the open task.

use std::sync::Arc;
use std::time::Duration;

use ftll_link::{IncomingRequest, Link, Payload};
use ftll_protocol::hub::board::{
    BoardPage, BoardView, LabelCount, MAX_PAGE, Post, PostKind, Sort, Tab, TaskDetail, TaskRef, TaskStatus,
};
use ftll_protocol::{ErrorCode, Notification, ProjectId, RequestId, RpcError, StreamItem, ThreadId};
use rusqlite::params;
use rusqlite::types::Value;
use tokio::task::AbortHandle;

use super::{load, seq_of, task};
use crate::core::Core;
use crate::server::Commander;

/// Label facets a page carries at most.
const FACETS: usize = 50;
/// Dependencies and dependents a task's detail names at most.
const RELATED: usize = 50;
/// How often a subscriber's page is read again with no signal, as a safety net.
const RECHECK: Duration = Duration::from_secs(30);

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

/// Tasks by status on `project`'s whole Board.
pub fn counts(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<Vec<(TaskStatus, u32)>> {
    let mut statement =
        conn.prepare_cached("SELECT status, count(*) FROM board_tasks WHERE project = ?1 GROUP BY status")?;
    let rows = statement.query_map([project.as_str()], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    })?;
    let mut counts: Vec<(TaskStatus, u32)> = rows
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter_map(|(s, n)| Some((TaskStatus::parse(&s)?, u32::try_from(n).unwrap_or(u32::MAX))))
        .collect();
    counts.sort();
    Ok(counts)
}

/// The view's filters as SQL over `board_tasks t`, and their parameters after the project.
fn filters(view: &BoardView, labels: &[String]) -> (String, Vec<Value>) {
    let mut sql = String::from("t.project = ?1");
    let mut values = vec![Value::Text(view.project.to_string())];
    if let Some(status) = view.status {
        values.push(Value::Text(status.name().into()));
        sql.push_str(&format!(" AND t.status = ?{}", values.len()));
    }
    // Each label's tasks from the labels' own index, not a lookup for every task of the project.
    for label in labels {
        values.push(Value::Text(label.clone()));
        sql.push_str(&format!(
            " AND t.seq IN (SELECT l.seq FROM board_labels l WHERE l.project = ?1 AND l.label = ?{})",
            values.len()
        ));
    }
    (sql, values)
}

fn refs(conn: &rusqlite::Connection, project: &ProjectId, seqs: &[u64]) -> crate::Result<Vec<TaskRef>> {
    let mut out = Vec::new();
    for seq in seqs.iter().take(RELATED) {
        if let Some(row) = load(conn, project, *seq)? {
            out.push(TaskRef {
                seq: row.seq,
                title: row.title,
                status: row.status,
            });
        }
    }
    Ok(out)
}

/// Task `seq` with everything its detail shows.
pub fn detail(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    seq: u64,
) -> crate::Result<Option<TaskDetail>> {
    let Some(row) = load(conn, project, seq)? else {
        return Ok(None);
    };
    let task = task(conn, project, &row)?;
    let depends_on = refs(conn, project, &task.depends_on)?;
    let dependents = refs(conn, project, &super::dependents(conn, project, seq)?)?;
    // S5: what it links, with each one's title once it is published.
    let mut artifacts = Vec::new();
    for slug in &task.artifacts {
        let title = crate::hub::artifact::artifact(conn, project, slug)?.map(|a| a.title);
        artifacts.push(ftll_protocol::hub::board::LinkedArtifact {
            slug: slug.clone(),
            title,
        });
    }
    Ok(Some(TaskDetail {
        task,
        body: row.body,
        result: row.result,
        creator: row.creator,
        depends_on,
        dependents,
        artifacts,
    }))
}

fn post(r: &rusqlite::Row<'_>) -> rusqlite::Result<Post> {
    Ok(Post {
        id: seq_of(r.get(0)?),
        channel: r.get(1)?,
        kind: PostKind::parse(&r.get::<_, String>(2)?).unwrap_or(PostKind::Note),
        thread: r.get::<_, Option<String>>(3)?.map(ThreadId),
        author: r.get(4)?,
        body: r.get(5)?,
        task: r.get::<_, Option<i64>>(6)?.map(seq_of),
        mentions: serde_json::from_str(&r.get::<_, String>(7)?).unwrap_or_default(),
        waiting: r.get::<_, i64>(8)? != 0,
        at: r.get(9)?,
    })
}

/// Posts of `project` (in `channel`, or all), newest first.
pub fn posts(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    channel: Option<&str>,
    offset: u32,
    limit: u32,
) -> crate::Result<(Vec<Post>, u32)> {
    let channel = channel.map(str::to_owned);
    let total: i64 = conn.query_row(
        "SELECT count(*) FROM board_posts WHERE project = ?1 AND (?2 IS NULL OR channel = ?2)",
        params![project.as_str(), channel],
        |r| r.get(0),
    )?;
    let mut statement = conn.prepare_cached(
        "SELECT id, channel, kind, thread, author, body, task, mentions, waiting, at FROM board_posts
          WHERE project = ?1 AND (?2 IS NULL OR channel = ?2) ORDER BY id DESC LIMIT ?3 OFFSET ?4",
    )?;
    let rows = statement.query_map(params![project.as_str(), channel, limit, offset], post)?;
    Ok((
        rows.collect::<rusqlite::Result<_>>()?,
        u32::try_from(total).unwrap_or(u32::MAX),
    ))
}

/// Each label's count among the tasks `view`'s filters keep, most first, at most [`FACETS`].
///
/// Read the cheapest exact way: with no filter, every label row is a task's (tasks are never
/// deleted), so the labels' index counts them alone. With labels, from the few tasks they keep
/// to their labels. With a status that holds most tasks, as the counts by status say, the labels
/// of every other status are taken from all of them: few tasks to read instead of most.
fn facets(
    conn: &rusqlite::Connection,
    view: &BoardView,
    labels: &[String],
    counts: &[(TaskStatus, u32)],
) -> crate::Result<Vec<LabelCount>> {
    let count = |r: &rusqlite::Row<'_>| -> rusqlite::Result<(String, u32)> {
        Ok((r.get(0)?, u32::try_from(r.get::<_, i64>(1)?).unwrap_or(u32::MAX)))
    };
    let project = view.project.as_str();
    let all = |conn: &rusqlite::Connection, limit: i64| -> crate::Result<Vec<(String, u32)>> {
        let mut statement = conn.prepare_cached(
            "SELECT f.label, count(*) FROM board_labels f WHERE f.project = ?1
              GROUP BY f.label ORDER BY count(*) DESC, f.label LIMIT ?2",
        )?;
        let rows = statement.query_map(params![project, limit], count)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    };
    let tasks: u32 = counts.iter().map(|(_, n)| *n).fold(0, u32::saturating_add);
    let rows: Vec<(String, u32)> = match view.status {
        None if labels.is_empty() => all(conn, FACETS as i64)?,
        Some(status)
            if labels.is_empty()
                && counts.iter().find(|(s, _)| *s == status).map_or(0, |(_, n)| *n) * 2 > tasks =>
        {
            let mut statement = conn.prepare_cached(
                "SELECT f.label, count(*) FROM (SELECT t.seq FROM board_tasks t WHERE t.project = ?1 AND t.status != ?2) other
                  CROSS JOIN board_labels f ON f.project = ?1 AND f.seq = other.seq GROUP BY f.label",
            )?;
            let others: std::collections::HashMap<String, u32> = statement
                .query_map(params![project, status.name()], count)?
                .collect::<rusqlite::Result<_>>()?;
            let mut kept: Vec<(String, u32)> = all(conn, -1)?
                .into_iter()
                .map(|(label, n)| {
                    let other = others.get(&label).copied().unwrap_or(0);
                    (label, n.saturating_sub(other))
                })
                .filter(|(_, n)| *n > 0)
                .collect();
            kept.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            kept.truncate(FACETS);
            kept
        }
        _ => {
            // From the tasks the filters keep to their labels, not from every label to its task.
            let (filter, mut values) = filters(view, labels);
            values.push(Value::Integer(FACETS as i64));
            let sql = format!(
                "SELECT f.label, count(*) FROM (SELECT t.seq FROM board_tasks t WHERE {filter}) kept
                  CROSS JOIN board_labels f ON f.project = ?1 AND f.seq = kept.seq
                  GROUP BY f.label ORDER BY count(*) DESC, f.label LIMIT ?{}",
                values.len()
            );
            let mut statement = conn.prepare(&sql)?;
            let rows = statement.query_map(rusqlite::params_from_iter(values.iter()), count)?;
            rows.collect::<rusqlite::Result<_>>()?
        }
    };
    Ok(rows
        .into_iter()
        .map(|(label, count)| LabelCount { label, count })
        .collect())
}

/// Pick just the task IDs so only the visible rows need to be read in full.
fn task_page_sql(view: &BoardView, filter: &str, values: &mut Vec<Value>) -> String {
    let order = match view.sort {
        // With one status the closed flag is constant. Leave it out so SQLite can
        // read the page in priority order straight from board_tasks_by_status.
        Sort::Priority if view.status.is_some() => "t.priority, t.seq",
        Sort::Priority => "(t.status IN ('done', 'cancelled')), t.priority, t.seq",
        Sort::Newest => "t.seq DESC",
        Sort::Updated => "t.updated DESC, t.seq DESC",
    };
    values.push(Value::Integer(i64::from(view.limit)));
    values.push(Value::Integer(i64::from(view.offset)));
    let n = values.len();
    format!(
        "SELECT t.seq FROM board_tasks t WHERE {filter} ORDER BY {order} LIMIT ?{} OFFSET ?{n}",
        n - 1
    )
}

/// The page `view` asks for, as the Board stands.
pub fn page(core: &Core, view: &BoardView) -> crate::Result<BoardPage> {
    let conn = core.conn();
    let project = &view.project;
    let mut view = view.clone();
    view.limit = view.limit.clamp(1, MAX_PAGE);
    let mut labels: Vec<String> = view.labels.iter().map(|l| l.trim().to_lowercase()).collect();
    labels.sort();
    labels.dedup();
    labels.truncate(super::MAX_LABELS_FILTER);
    let mut out = BoardPage {
        view: view.clone(),
        total: 0,
        tasks: Vec::new(),
        posts: Vec::new(),
        labels: Vec::new(),
        counts: counts(conn, project)?,
        channels: Vec::new(),
        detail: None,
        waiting: 0,
    };
    match view.tab {
        Tab::Tasks => {
            let (filter, mut values) = filters(&view, &labels);
            // Without labels, the total is in the counts by status already read.
            out.total = if labels.is_empty() {
                out.counts
                    .iter()
                    .filter(|(status, _)| view.status.is_none_or(|s| s == *status))
                    .map(|(_, n)| *n)
                    .fold(0u32, u32::saturating_add)
            } else {
                let total: i64 = conn.query_row(
                    &format!("SELECT count(*) FROM board_tasks t WHERE {filter}"),
                    rusqlite::params_from_iter(values.iter()),
                    |r| r.get(0),
                )?;
                u32::try_from(total).unwrap_or(u32::MAX)
            };
            let sql = task_page_sql(&view, &filter, &mut values);
            let seqs: Vec<i64> = {
                let mut statement = conn.prepare(&sql)?;
                let rows = statement.query_map(rusqlite::params_from_iter(values.iter()), |r| r.get(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            for seq in seqs {
                if let Some(r) = load(conn, project, seq_of(seq))? {
                    out.tasks.push(task(conn, project, &r)?);
                }
            }
            // Facets: each label's count under the other filters, so picking one narrows.
            out.labels = facets(conn, &view, &labels, &out.counts)?;
            // A chosen label with no task under the other filters still shows, at zero.
            for label in &labels {
                if !out.labels.iter().any(|f| &f.label == label) {
                    out.labels.push(LabelCount {
                        label: label.clone(),
                        count: 0,
                    });
                }
            }
        }
        Tab::Posts => {
            let (posts, total) = posts(conn, project, view.channel.as_deref(), view.offset, view.limit)?;
            out.posts = posts;
            out.total = total;
        }
    }
    let mut statement = conn.prepare_cached(
        "SELECT DISTINCT channel FROM board_posts WHERE project = ?1 ORDER BY channel LIMIT 50",
    )?;
    let channels = statement.query_map([project.as_str()], |r| r.get::<_, String>(0))?;
    out.channels = channels.collect::<rusqlite::Result<_>>()?;
    if let Some(open) = view.open {
        out.detail = detail(conn, project, open)?;
    }
    let waiting: i64 = conn.query_row(
        "SELECT (SELECT count(*) FROM board_posts WHERE project = ?1 AND waiting = 1)
              + (SELECT count(*) FROM board_tasks WHERE project = ?1 AND review_waiting = 1)",
        [project.as_str()],
        |r| r.get(0),
    )?;
    out.waiting = u32::try_from(waiting).unwrap_or_default();
    Ok(out)
}

fn payload(id: &RequestId, page: BoardPage) -> Result<Payload, RpcError> {
    Payload::json(&Notification::Stream {
        subscription: id.clone(),
        item: StreamItem::Board(Box::new(page)),
    })
    .map_err(internal)
}

async fn read(commander: &Commander, view: &BoardView) -> Result<BoardPage, RpcError> {
    let view = view.clone();
    commander
        .read(move |core| {
            if core.project(&view.project)?.is_none() {
                return Ok(Err(RpcError::new(
                    ErrorCode::NotFound,
                    format!("no such project {}", view.project),
                )));
            }
            Ok::<_, crate::Error>(Ok(page(core, &view)?))
        })
        .await
        .map_err(internal)?
}

/// `subscribe_board`: the page `view` asks for now, then again whenever it differs from what
/// this client last got.
pub async fn subscribe(
    commander: &Arc<Commander>,
    incoming: IncomingRequest,
    link: &Link,
    id: &RequestId,
    view: BoardView,
) -> Option<AbortHandle> {
    // Subscribed to the signal before the first read, so a change between them is not missed.
    let mut changes = commander.read(|core| core.board_signal().subscribe()).await;
    let first = match read(commander, &view).await {
        Ok(page) => page,
        Err(error) => {
            let _ = incoming.fail(error);
            return None;
        }
    };
    let initial = match payload(id, first.clone()) {
        Ok(initial) => initial,
        Err(error) => {
            let _ = incoming.fail(error);
            return None;
        }
    };
    incoming.reply(&ftll_protocol::Reply::Subscribed).ok()?;
    let (commander, link, id) = (commander.clone(), link.clone(), id.clone());
    let task = tokio::spawn(async move {
        if !crate::server::send_stream(&link, initial).await {
            return;
        }
        let mut last = first;
        loop {
            tokio::select! {
                changed = changes.changed() => if changed.is_err() { return },
                () = tokio::time::sleep(RECHECK) => {}
            }
            let Ok(page) = read(&commander, &view).await else {
                continue;
            };
            if page == last {
                continue;
            }
            let Ok(next) = payload(&id, page.clone()) else {
                continue;
            };
            if !crate::server::send_stream(&link, next).await {
                return;
            }
            last = page;
        }
    });
    Some(task.abort_handle())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_priority_page_in_one_status_stops_after_the_first_fifty_tasks() {
        let store = ftll_store::Store::open_in_memory(&[&super::super::BOARD]).unwrap();
        let conn = store.conn();
        conn.execute_batch(
            "WITH RECURSIVE ids(n) AS (VALUES(1) UNION ALL SELECT n + 1 FROM ids WHERE n < 10000)
             INSERT INTO board_tasks (project, seq, title, status, priority, creator, created, updated)
             SELECT 'app', n, 'task', 'todo', n % 4, 'user', n, n FROM ids",
        )
        .unwrap();
        let mut view = BoardView::tasks("app".into(), 50);
        view.status = Some(TaskStatus::Todo);
        let (filter, mut values) = filters(&view, &[]);
        let sql = task_page_sql(&view, &filter, &mut values);
        let mut statement = conn.prepare(&sql).unwrap();
        let rows = statement
            .query_map(rusqlite::params_from_iter(&values), |row| row.get::<_, i64>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(rows.len(), 50);
        // An index walk takes about 320 steps. Even visiting every task once exceeds this.
        let steps = statement.get_status(rusqlite::StatementStatus::VmStep);
        assert!(steps < 2_000, "first page took {steps} SQLite VM steps");
    }
}
