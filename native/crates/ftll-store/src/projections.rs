//! How each event changes the projection tables. Runs inside an [`crate::Append`]'s transaction.

use ftll_protocol::{ComposerState, Event, Millis, Run, RunStatus, Thread, ThreadStatus, TurnItem};
use rusqlite::{OptionalExtension, Transaction, params};

use crate::{Result, StoreError};

fn status_text<T: serde::Serialize>(status: &T) -> Result<String> {
    Ok(serde_json::to_value(status)?
        .as_str()
        .unwrap_or_default()
        .to_owned())
}

pub(super) fn load<T: serde::de::DeserializeOwned>(tx: &Transaction<'_>, sql: &str, id: &str) -> Result<T> {
    let text: Option<String> = tx.query_row(sql, [id], |row| row.get(0)).optional()?;
    let text =
        text.ok_or_else(|| StoreError::Invalid(format!("an event names {id}, which doesn't exist")))?;
    Ok(serde_json::from_str(&text)?)
}

fn save_thread(tx: &Transaction<'_>, thread: &Thread) -> Result<()> {
    tx.execute(
        "UPDATE threads SET updated_at = ?2, json = ?3 WHERE id = ?1",
        params![
            thread.id.as_str(),
            thread.updated_at,
            serde_json::to_string(thread)?
        ],
    )?;
    Ok(())
}

pub(super) fn update_thread(
    tx: &Transaction<'_>,
    id: &str,
    at: Millis,
    change: impl FnOnce(&mut Thread),
) -> Result<()> {
    let mut thread: Thread = load(tx, "SELECT json FROM threads WHERE id = ?1", id)?;
    change(&mut thread);
    thread.updated_at = at;
    save_thread(tx, &thread)
}

/// Changes a thread without counting as activity, so it keeps its place in recency order.
fn place_thread(tx: &Transaction<'_>, id: &str, change: impl FnOnce(&mut Thread)) -> Result<()> {
    let mut thread: Thread = load(tx, "SELECT json FROM threads WHERE id = ?1", id)?;
    change(&mut thread);
    save_thread(tx, &thread)
}

fn save_item(tx: &Transaction<'_>, item: &TurnItem) -> Result<()> {
    tx.prepare_cached(
        "INSERT INTO items (id, thread, run, ordinal, status, json) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT (id) DO UPDATE SET status = excluded.status, json = excluded.json",
    )?
    .execute(params![
        item.id.as_str(),
        item.thread.as_str(),
        item.run.as_ref().map(|run| run.as_str()),
        i64::try_from(item.ordinal).unwrap_or(i64::MAX),
        status_text(&item.status)?,
        serde_json::to_string(item)?
    ])?;
    Ok(())
}

pub fn apply(tx: &Transaction<'_>, event: &Event, at: Millis) -> Result<()> {
    super::search::index(tx, event)?;
    // Composer: first, while a rewind's items are still there to look up.
    if ComposerState::changes(event)
        && let Some(thread) = event.thread()
    {
        fold_composer(tx, thread.as_str(), event)?;
    }
    match event {
        Event::ProjectAdded { project } => {
            tx.execute(
                "INSERT INTO projects (id, path, json) VALUES (?1, ?2, ?3)",
                params![project.id.as_str(), project.path, serde_json::to_string(project)?],
            )?;
        }
        Event::ThreadCreated { thread } => {
            tx.execute(
                "INSERT INTO threads (id, project, updated_at, json) VALUES (?1, ?2, ?3, ?4)",
                params![
                    thread.id.as_str(),
                    thread.project.as_str(),
                    thread.updated_at,
                    serde_json::to_string(thread)?
                ],
            )?;
        }
        Event::ThreadRenamed { thread, title } => {
            update_thread(tx, thread.as_str(), at, |t| {
                t.title.clone_from(title);
                // Sidebar & thread management
                t.sidebar.title_revision += 1;
            })?;
        }
        Event::RunStarted { run } => {
            tx.execute(
                "INSERT INTO runs (id, thread, status, json) VALUES (?1, ?2, ?3, ?4)",
                params![
                    run.id.as_str(),
                    run.thread.as_str(),
                    status_text(&run.status)?,
                    serde_json::to_string(run)?
                ],
            )?;
            tx.execute(
                "INSERT INTO usage_by_run (run, model)
                 SELECT ?1, json_extract(json, '$.model') FROM threads WHERE id=?2",
                params![run.id.as_str(), run.thread.as_str()],
            )?;
            update_thread(tx, run.thread.as_str(), at, |t| {
                t.status = ThreadStatus::Running;
                t.activity = None;
                t.sidebar.wake();
            })?;
        }
        Event::RunFinished { thread, run, outcome } => {
            let mut stored: Run = load(tx, "SELECT json FROM runs WHERE id = ?1", run.as_str())?;
            stored.status = outcome.status();
            stored.ended_at = Some(at);
            tx.execute(
                "UPDATE runs SET status = ?2, json = ?3 WHERE id = ?1",
                params![
                    run.as_str(),
                    status_text(&stored.status)?,
                    serde_json::to_string(&stored)?
                ],
            )?;
            tx.execute(
                "UPDATE usage_by_run SET ended = ?1 WHERE run = ?2",
                params![at, run.as_str()],
            )?;
            debug_assert_ne!(stored.status, RunStatus::Running);
            // The thread shows how its last run ended once no run of it is going: one can wait
            // while the agent's own work runs. Every finished run counts for unread.
            let going: i64 = tx.query_row(
                "SELECT COUNT(*) FROM runs WHERE thread = ?1 AND status = 'running'",
                [thread.as_str()],
                |row| row.get(0),
            )?;
            update_thread(tx, thread.as_str(), at, |t| {
                if going == 0 {
                    t.status = ThreadStatus::after(outcome);
                }
                t.activity = None;
                t.sidebar.run_finished(outcome);
            })?;
        }
        Event::ItemUpserted { item } => {
            save_item(tx, item)?;
            // OpenCode reports cumulative counters. Replacing the row avoids counting
            // intermediate steps, reconnects and corrections a second time.
            if let ftll_protocol::TurnItemBody::Usage { usage } = &item.body
                && let Some(run) = &item.run
            {
                tx.execute(
                    "UPDATE usage_by_run SET usage = ?1 WHERE run = ?2",
                    params![serde_json::to_string(usage)?, run.as_str()],
                )?;
            }
            // The upserted body is whole; text streamed before it is already in it.
            tx.prepare_cached("DELETE FROM item_text WHERE item = ?1")?
                .execute([item.id.as_str()])?;
        }
        // One small insert per append: no decode or rewrite of the item while it streams.
        Event::ItemTextAppended { item, text, .. } => {
            tx.prepare_cached("INSERT INTO item_text (item, text) VALUES (?1, ?2)")?
                .execute(params![item.as_str(), text])?;
        }
        // Sidebar & thread management
        Event::ProjectUpdated { project } => {
            // A fresh mirror can replay events written before archive dates. Match log step 7.
            let legacy;
            let project = if project.sidebar.archived && project.sidebar.archived_at.is_none() {
                let previous: ftll_protocol::Project = load(tx, "SELECT json FROM projects WHERE id = ?1", project.id.as_str())?;
                let mut dated = project.clone();
                dated.sidebar.archived_at = previous.sidebar.archived_at.or(Some(at));
                legacy = dated;
                &legacy
            } else {
                project
            };
            tx.execute(
                "UPDATE projects SET json = ?2 WHERE id = ?1",
                params![project.id.as_str(), serde_json::to_string(project)?],
            )?;
        }
        Event::ThreadTitled { thread, title } => {
            update_thread(tx, thread.as_str(), at, |t| {
                t.title.clone_from(title);
                t.sidebar.title_revision += 1;
                t.sidebar.title_source = ftll_protocol::TitleSource::User;
            })?;
        }
        Event::ThreadPlaced { thread, place } => {
            place_thread(tx, thread.as_str(), |t| t.sidebar.place(*place, at))?;
        }
        Event::ThreadsReordered { threads } => {
            for (rank, thread) in (0u32..).zip(threads) {
                place_thread(tx, thread.as_str(), |t| t.sidebar.set_rank(rank))?;
            }
        }
        Event::ThreadUnreadSet { thread, unread } => {
            place_thread(tx, thread.as_str(), |t| t.sidebar.unread = *unread)?;
        }
        // Thread groups (N1)
        Event::ThreadGroupSet { thread, group } => {
            place_thread(tx, thread.as_str(), |t| t.group.clone_from(group))?;
        }
        // A subject with rows that refer to the thread's (the satellite's backend sessions, say)
        // deletes them first, in the same transaction.
        Event::ThreadDeleted { thread } => {
            tx.execute("DELETE FROM thread_composer WHERE thread = ?1", [thread.as_str()])?;
            tx.execute(
                "DELETE FROM item_text WHERE item IN (SELECT id FROM items WHERE thread = ?1)",
                [thread.as_str()],
            )?;
            for table in ["items", "runs"] {
                tx.execute(
                    &format!("DELETE FROM {table} WHERE thread = ?1"),
                    [thread.as_str()],
                )?;
            }
            tx.execute("DELETE FROM threads WHERE id = ?1", [thread.as_str()])?;
        }
        // A tool change keeps the thread in its place in the list.
        Event::ThreadStatusChanged { thread, activity: Some(line), .. } => {
            place_thread(tx, thread.as_str(), |t| {
                if t.status == ThreadStatus::Running {
                    t.activity = Some(line.clone());
                }
            })?;
        }
        // Approvals
        Event::ThreadStatusChanged { .. }
        | Event::ThreadRuntimeModeSet { .. }
        | Event::DefaultRuntimeModeSet { .. }
        | Event::ThreadPermissionsGranted { .. }
        | Event::ThreadPermissionRevoked { .. }
        | Event::ProjectTrustSet { .. } => super::approvals::apply(tx, event, at)?,
        // Git actions: a pull request's changes aren't the thread's activity, so it keeps its
        // place in recency order.
        Event::ThreadPrLinked { thread, pr } | Event::ThreadPrUpdated { thread, pr } => {
            place_thread(tx, thread.as_str(), |t| t.pr = Some(pr.clone()))?;
        }
        Event::ThreadPrUnlinked { thread } => {
            place_thread(tx, thread.as_str(), |t| t.pr = None)?;
        }
        // Cleanup (N3): not activity.
        Event::ThreadWorktreeParked { thread, branch } => {
            place_thread(tx, thread.as_str(), |t| {
                if let Some(w) = &mut t.workspace {
                    w.parked = branch.clone();
                }
            })?;
        }
        // Issues (N3): not activity.
        Event::ThreadIssueSet { thread, issue } => {
            place_thread(tx, thread.as_str(), |t| t.issue = issue.clone())?;
        }
        // Per-thread login
        Event::ThreadLoginChanged { thread, login } => {
            place_thread(tx, thread.as_str(), |t| t.login.clone_from(login))?;
        }
        // Resume at reset (U6): not activity.
        Event::ThreadResumeSet { thread, resume } => {
            place_thread(tx, thread.as_str(), |t| t.resume_at = *resume)?;
        }
        // Composer: the thread's model and variant; not activity.
        Event::ThreadSlotWait { thread, waiting } => {
            place_thread(tx, thread.as_str(), |t| t.sidebar.waiting_for_slot = *waiting)?;
        }
        Event::ThreadConfigured {
            thread,
            model,
            variant,
        } => {
            let text: String = tx
                .query_row(
                    "SELECT json FROM threads WHERE id = ?1",
                    [thread.as_str()],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(|| StoreError::Invalid(format!("no thread {thread}")))?;
            let mut stored: Thread = serde_json::from_str(&text)?;
            stored.model.clone_from(model);
            stored.variant.clone_from(variant);
            tx.execute(
                "UPDATE threads SET json = ?2 WHERE id = ?1",
                params![thread.as_str(), serde_json::to_string(&stored)?],
            )?;
        }
        // A rewind: the thread's items from `ordinal` on go. (A subject with rows that refer to
        // them deletes those first.)
        Event::ItemsRemoved { thread, ordinal } => {
            let ordinal = i64::try_from(*ordinal).unwrap_or(i64::MAX);
            tx.execute(
                "DELETE FROM item_text WHERE item IN (SELECT id FROM items WHERE thread = ?1 AND ordinal >= ?2)",
                params![thread.as_str(), ordinal],
            )?;
            tx.execute(
                "DELETE FROM items WHERE thread = ?1 AND ordinal >= ?2",
                params![thread.as_str(), ordinal],
            )?;
        }
        // A message the agent never took, taken back into the queue: its item goes.
        Event::ItemWithdrawn { item, .. } => {
            tx.execute("DELETE FROM item_text WHERE item = ?1", [item.as_str()])?;
            tx.execute("DELETE FROM items WHERE id = ?1", [item.as_str()])?;
        }
        // The composer's queue, outbox, usage and sessions: the satellite's tables.
        Event::ThreadUsage { .. }
        | Event::QueueAdded { .. }
        | Event::QueueUpdated { .. }
        | Event::QueueRemoved { .. }
        | Event::QueueWaiting { .. }
        | Event::QueueMoved { .. }
        | Event::QueueFailed { .. }
        | Event::ThreadSessionStarted { .. }
        // Threads across machines (A2): the satellite's sessions and transfer_out
        | Event::ThreadSessionBound { .. }
        | Event::ThreadFrozen { .. }
        | Event::ThreadThawed { .. }
        | Event::DeliveryFailed { .. }
        | Event::DeliveryRetrying { .. }
        | Event::DeliveryDiscarded { .. }
        | Event::QueueReturned { .. }
        | Event::DeliveryCleared { .. } => {}
        // Thread transfer (H9): the thread, its runs as they ended and its transcript, as written
        // where it came from.
        Event::ThreadImported { thread, runs, items } => {
            tx.execute(
                "INSERT INTO threads (id, project, updated_at, json) VALUES (?1, ?2, ?3, ?4)",
                params![
                    thread.id.as_str(),
                    thread.project.as_str(),
                    thread.updated_at,
                    serde_json::to_string(thread)?
                ],
            )?;
            for run in runs {
                tx.execute(
                    "INSERT INTO runs (id, thread, status, json) VALUES (?1, ?2, ?3, ?4)",
                    params![
                        run.id.as_str(),
                        run.thread.as_str(),
                        status_text(&run.status)?,
                        serde_json::to_string(run)?
                    ],
                )?;
            }
            for item in items {
                save_item(tx, item)?;
            }
            super::search::index_imported(tx, thread, items)?;
        }
        // Commander: its subjects project into tables of their own, in the same transaction.
        // S5: a launch is the commander's `tool_children` row, written with it.
        Event::ThreadLaunched { .. }
        | Event::Machine(_)
        | Event::Placement(_)
        | Event::Config(_)
        | Event::Hub(_)
        | Event::Automation(_)
        // Board
        | Event::Board(_)
        | Event::Captain(_)
        // Batches (H10)
        | Event::Swarm(_)
        | Event::Tool(_)
        | Event::Executor(_)
        | Event::Catalog(_)
        // Outbox and the decision queue
        | Event::Queue(_)
        // Thread transfer (H9)
        | Event::Transfer(_) => {}
    }
    Ok(())
}

/// Folds a composer event into its thread's [`ComposerState`].
fn fold_composer(tx: &Transaction<'_>, thread: &str, event: &Event) -> Result<()> {
    let stored: Option<String> = tx
        .query_row(
            "SELECT json FROM thread_composer WHERE thread = ?1",
            [thread],
            |row| row.get(0),
        )
        .optional()?;
    let mut state: ComposerState = match stored {
        Some(text) => serde_json::from_str(&text)?,
        None => ComposerState::default(),
    };
    state.apply(event, |item| {
        tx.query_row(
            "SELECT ordinal FROM items WHERE id = ?1",
            [item.as_str()],
            |row| row.get::<_, i64>(0),
        )
        .optional()
        .ok()
        .flatten()
        .and_then(|at| u64::try_from(at).ok())
    });
    tx.execute(
        "INSERT OR REPLACE INTO thread_composer (thread, json) VALUES (?1, ?2)",
        params![thread, serde_json::to_string(&state)?],
    )?;
    Ok(())
}
