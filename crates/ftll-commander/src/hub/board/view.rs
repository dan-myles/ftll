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

use super::{ROW, load, row, seq_of, task};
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
    for label in labels {
        values.push(Value::Text(label.clone()));
        sql.push_str(&format!(
            " AND EXISTS (SELECT 1 FROM board_labels l WHERE l.project = t.project AND l.seq = t.seq AND l.label = ?{})",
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
    Ok(Some(TaskDetail {
        task,
        body: row.body,
        result: row.result,
        creator: row.creator,
        depends_on,
        dependents,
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
            let (filter, values) = filters(&view, &labels);
            let total: i64 = conn.query_row(
                &format!("SELECT count(*) FROM board_tasks t WHERE {filter}"),
                rusqlite::params_from_iter(values.iter()),
                |r| r.get(0),
            )?;
            out.total = u32::try_from(total).unwrap_or(u32::MAX);
            let order = match view.sort {
                Sort::Priority => "(t.status IN ('done', 'cancelled')), t.priority, t.seq",
                Sort::Newest => "t.seq DESC",
                Sort::Updated => "t.updated DESC, t.seq DESC",
            };
            let mut values = values;
            values.push(Value::Integer(i64::from(view.limit)));
            values.push(Value::Integer(i64::from(view.offset)));
            let n = values.len();
            let sql = format!(
                "{ROW} t WHERE {filter} ORDER BY {order} LIMIT ?{} OFFSET ?{n}",
                n - 1
            );
            let rows: Vec<super::Row> = {
                let mut statement = conn.prepare(&sql)?;
                let rows = statement.query_map(rusqlite::params_from_iter(values.iter()), row)?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            for r in &rows {
                out.tasks.push(task(conn, project, r)?);
            }
            // Facets: each label's count under the other filters, so picking one narrows.
            let (filter, mut values) = filters(&view, &labels);
            values.push(Value::Integer(FACETS as i64));
            let sql = format!(
                "SELECT f.label, count(*) FROM board_labels f JOIN board_tasks t ON t.project = f.project AND t.seq = f.seq
                  WHERE {filter} GROUP BY f.label ORDER BY count(*) DESC, f.label LIMIT ?{}",
                values.len()
            );
            let mut statement = conn.prepare(&sql)?;
            let facets = statement.query_map(rusqlite::params_from_iter(values.iter()), |r| {
                Ok(LabelCount {
                    label: r.get(0)?,
                    count: u32::try_from(r.get::<_, i64>(1)?).unwrap_or(u32::MAX),
                })
            })?;
            out.labels = facets.collect::<rusqlite::Result<_>>()?;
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
