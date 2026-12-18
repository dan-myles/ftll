//! Thread and project management: rename and titles, shelves (pin, settle, snooze, archive),
//! order, unread, delete, fork, search, scratch folders, resume, and the timer that settles idle
//! threads and wakes snoozed ones.
//!
//! Every read-modify-write here runs inside one [`Orchestrator::with`] closure, under the store
//! lock that commits it, so two commands for one thread can't both act on what they read before
//! either wrote. Titles also take a per-thread lock across the backend call that sets them.

mod relocate;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ftll_backend::{Backend, BackendError, Capabilities, ForkPoint, SessionId, StartSession};
use ftll_protocol::{
    Abilities, Command, ErrorCode, Event, Millis, Placement, Project, ProjectId, Reply, RequestId, RpcError,
    RunId, Shelf, Thread, ThreadId, ThreadStatus, TurnItem, TurnItemBody, TurnItemId,
};
use ftll_retry::{Backoff, Retry};

use crate::orchestrator::{Inner, Live, Orchestrator, backend_error, internal, not_found};
use crate::store::{Batch, Store, StoreError, now};
use crate::{projects, threads};

/// How the daemon looks after threads on its own.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// System policy loaded before the backend starts.
    pub max_runtime_mode: Option<ftll_protocol::RuntimeMode>,
    /// Where scratch threads get their folders. `None` refuses `scratch.create`.
    pub scratch_dir: Option<PathBuf>,
    /// Settle a thread nobody touched for this long. `None` never does.
    pub settle_after: Option<Duration>,
    /// The database file, for a read-only connection searches run on. `None` searches on the
    /// writer.
    pub database: Option<PathBuf>,
    /// The first wait before a failed backend title write is tried again; it doubles each time.
    /// `None` is one second.
    pub title_retry: Option<Duration>,
    // Thread extras (U4)
    /// Leave a thread where it is when its pull request merges, until the commander's
    /// `threads.settle_on_merge` says otherwise. By default it settles.
    pub keep_merged: bool,
    // Agent questions (U6)
    /// Where files attached to answers are kept, a folder per thread. `None` refuses them.
    pub question_files: Option<PathBuf>,
    // Diagnostics (N3/S5)
    /// How `machine.diagnose` runs `ftll doctor` here. `None` refuses it.
    pub doctor: Option<crate::diagnose::Doctor>,
}

/// State management keeps beside the store: per-thread title locks, the search reader, the latest
/// search per channel, and threads whose backend title needs setting back.
#[derive(Default)]
pub struct Locks {
    titles: Mutex<HashMap<ThreadId, Arc<tokio::sync::Mutex<()>>>>,
    reader: Arc<Mutex<Option<rusqlite::Connection>>>,
    searches: Mutex<HashMap<String, Arc<AtomicU64>>>,
    /// Threads whose backend title should be set to the user's. A set, so a thread queued many
    /// times is written once, with the title it has then; it holds at most one entry per thread.
    retitle: Mutex<std::collections::BTreeSet<ThreadId>>,
    retitled: Arc<tokio::sync::Notify>,
}

// Thread extras (U4)
/// Why a reply from before the thread's session was cleared can't be forked.
pub const BEFORE_CLEAR: &str = "This reply is from before the session was cleared; fork from a later one.";

/// Why a thread from before forks were supported can't be forked.
pub const PREDATES_FORKS: &str = "This thread started before forks were supported.";

/// What a search that ended this way answers. One a newer search on its channel stopped answers
/// empty: its client waits on the newer one, so it isn't an error to show. Running out of time is.
fn search_reply(
    query: String,
    hits: Result<Vec<ftll_protocol::SearchHit>, StoreError>,
    superseded: bool,
) -> Result<Reply, RpcError> {
    match hits {
        Ok(hits) => Ok(Reply::SearchResults { query, hits }),
        Err(StoreError::Sql(rusqlite::Error::SqliteFailure(failure, _)))
            if failure.code == rusqlite::ErrorCode::OperationInterrupted =>
        {
            if superseded {
                Ok(Reply::SearchResults {
                    query,
                    hits: Vec::new(),
                })
            } else {
                Err(conflict("the search took too long; try more specific words"))
            }
        }
        Err(error) => Err(internal(error)),
    }
}

fn superseded(ticket: Option<&(Arc<AtomicU64>, u64)>) -> bool {
    ticket.is_some_and(|(latest, mine)| latest.load(Ordering::SeqCst) != *mine)
}

/// What Resume sends.
pub const RESUME_TEXT: &str = "continue";
/// Longest title kept; longer ones are cut.
const TITLE_LIMIT: usize = 200;
const SEARCH_LIMIT: u32 = 100;
/// A search running longer than this gives up rather than hold the reader.
const SEARCH_BUDGET: Duration = Duration::from_millis(250);
/// SQLite steps between checks for a newer search or an exhausted budget.
const SEARCH_CHECK_EVERY: i32 = 2_000;

fn bad_request(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, message)
}

fn conflict(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::Conflict, message)
}

fn unsupported(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::Unsupported, message)
}

fn clean_title(title: &str) -> Result<String, RpcError> {
    let title: String = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let title: String = title.chars().take(TITLE_LIMIT).collect();
    if title.is_empty() {
        return Err(bad_request("a title can't be empty"));
    }
    Ok(title)
}

/// What a thread on a backend with `capabilities` can do.
pub fn abilities(capabilities: Capabilities) -> Abilities {
    Abilities {
        generate_title: capabilities.generate_title,
        fork: capabilities.fork,
        predates_forks: false,
    }
}

/// What a message needs before it may start a run. Checked under the lock that records the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admit {
    /// Any message: refused while the thread is archived.
    Message,
    /// Resume: only while the run the client saw stop (the thread's `after`th finished run) is
    /// still the last one, and it failed or was interrupted.
    Resume { after: u64 },
}

impl Admit {
    pub(crate) fn check(self, store: &Store, thread: &ThreadId) -> Result<(), RpcError> {
        let found = store
            .thread(thread)
            .map_err(internal)?
            .ok_or_else(|| not_found(format!("thread {thread}")))?;
        if found.sidebar.shelf == Shelf::Archived {
            return Err(conflict("this thread is archived; unarchive it to continue"));
        }
        if let Admit::Resume { after } = self {
            let stopped = matches!(found.status, ThreadStatus::Interrupted | ThreadStatus::Failed);
            if !stopped || found.sidebar.finished != after {
                return Err(conflict("this thread has nothing to resume"));
            }
        }
        Ok(())
    }
}

/// `YYYY-MM-DD` in UTC for `millis` since the epoch, for naming scratch folders.
fn date(millis: Millis) -> String {
    // Howard Hinnant's days-to-civil.
    let days = millis.div_euclid(86_400_000);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The items a fork keeps: up to the end of `item`'s run (all of them for `None`), with fresh ids
/// for the new thread, each source run mapped to a fresh run so the copy keeps its turns, and only
/// items still running closed. Also the kept user messages' ids and the later ones'.
#[derive(Debug)]
pub struct ForkCopy {
    pub items: Vec<TurnItem>,
    /// `(source item, copy)` for each kept user message.
    pub kept: Vec<(TurnItemId, TurnItemId)>,
    /// Source user messages after the cut.
    pub later: Vec<TurnItemId>,
}

pub fn fork_items(
    items: &[TurnItem],
    item: Option<&TurnItemId>,
    into: &ThreadId,
) -> Result<ForkCopy, RpcError> {
    let cut = match item {
        None => items.len(),
        Some(id) => {
            let at = items
                .iter()
                .position(|i| &i.id == id)
                .ok_or_else(|| not_found(format!("item {id}")))?;
            // Through the last item of the same run, so the whole answer comes along.
            let run = items[at].run.clone();
            let mut end = at + 1;
            while run.is_some() && end < items.len() && items[end].run == run {
                end += 1;
            }
            end
        }
    };
    let mut runs: HashMap<RunId, RunId> = HashMap::new();
    let mut kept = Vec::new();
    let copies = (0u64..)
        .zip(&items[..cut])
        .map(|(ordinal, source)| {
            let copy = TurnItem {
                id: threads::new_item_id(),
                thread: into.clone(),
                run: source.run.as_ref().map(|run| {
                    runs.entry(run.clone())
                        .or_insert_with(|| threads::new_run(into.clone(), 0).id)
                        .clone()
                }),
                ordinal,
                ..source.clone()
            };
            if matches!(source.body, TurnItemBody::UserMessage { .. }) {
                kept.push((source.id.clone(), copy.id.clone()));
            }
            if copy.status == ftll_protocol::ItemStatus::Running {
                threads::close(copy, &ftll_protocol::RunOutcome::Completed, now())
            } else {
                copy
            }
        })
        .collect();
    let later = items[cut..]
        .iter()
        .filter(|i| matches!(i.body, TurnItemBody::UserMessage { .. }))
        .map(|i| i.id.clone())
        .collect();
    Ok(ForkCopy {
        items: copies,
        kept,
        later,
    })
}

/// Shelf changes the clock makes at `at`: snoozes that are due wake, and open threads untouched for
/// longer than `settle_after` settle. Placing a thread counts as touching it.
pub fn tidy(threads: &[Thread], at: Millis, settle_after: Option<Duration>) -> Vec<Event> {
    let settle_before = settle_after
        .and_then(|after| i64::try_from(after.as_millis()).ok())
        .map(|after| at.saturating_sub(after));
    threads
        .iter()
        .filter_map(|thread| {
            let shelf = match thread.sidebar.shelf {
                Shelf::Snoozed { until: Some(until) } if until <= at => Shelf::Active,
                Shelf::Active
                    if !thread.status.is_running()
                        && settle_before.is_some_and(|before| {
                            thread.sidebar.last_touched(thread.updated_at) < before
                        }) =>
                {
                    Shelf::Settled
                }
                _ => return None,
            };
            Some(Event::ThreadPlaced {
                thread: thread.id.clone(),
                place: Placement { shelf, rank: None },
            })
        })
        .collect()
}

fn load(inner: &Inner, id: &ThreadId) -> Result<Thread, RpcError> {
    inner
        .store
        .thread(id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("thread {id}")))
}

fn commit(
    inner: &mut Inner,
    live: &Live,
    request: RequestId,
    events: Vec<Event>,
    reply: Reply,
) -> Result<Reply, RpcError> {
    inner.commit(
        live,
        Batch {
            events,
            receipt: Some((request, reply.clone())),
            ..Batch::default()
        },
    )?;
    Ok(reply)
}

/// Changes a project under the store lock and records it.
fn update_project(
    inner: &mut Inner,
    live: &Live,
    request: RequestId,
    id: &ProjectId,
    change: impl FnOnce(&mut Project) -> Result<(), RpcError>,
) -> Result<Reply, RpcError> {
    let mut project = inner
        .store
        .project(id)
        .map_err(internal)?
        .ok_or_else(|| not_found(format!("project {id}")))?;
    let before = project.clone();
    change(&mut project)?;
    let events = if project == before {
        Vec::new()
    } else {
        vec![Event::ProjectUpdated { project }]
    };
    commit(inner, live, request, events, Reply::Accepted)
}

impl<B: Backend> Orchestrator<B> {
    pub(crate) async fn thread(&self, id: &ThreadId) -> Result<Thread, RpcError> {
        let id = id.clone();
        self.read(move |store| store.thread(&id).map(|found| found.ok_or(id)))
            .await
            .map_err(internal)?
            .map_err(|id| not_found(format!("thread {id}")))
    }

    fn title_lock(&self, thread: &ThreadId) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .sidebar
            .titles
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        locks.entry(thread.clone()).or_default().clone()
    }

    /// Records a new thread on its backend session, with `events` before it, `items` after, and
    /// the backend's ids for copied user messages.
    async fn open_thread(
        &self,
        request: RequestId,
        mut events: Vec<Event>,
        thread: Thread,
        session: SessionId,
        items: Vec<TurnItem>,
        messages: Vec<(TurnItemId, String)>,
    ) -> Result<Reply, RpcError> {
        // S4: a session nothing was copied into holds nothing told yet; a fork's copies are
        // history, shown as these items.
        let fresh = items.is_empty() && messages.is_empty();
        let backend = self.backend()?.id().to_owned();
        self.with(move |inner, live| {
            let reply = Reply::Thread {
                thread: thread.clone(),
            };
            events.push(Event::ThreadCreated {
                thread: thread.clone(),
            });
            events.extend(items.into_iter().map(|item| Event::ItemUpserted { item }));
            let batch = Batch {
                events,
                session: Some((thread.id.clone(), backend, session.clone())),
                fresh,
                receipt: Some((request, reply.clone())),
                messages,
                ..Batch::default()
            };
            inner.commit(live, batch)?;
            Ok(reply)
        })
        .await
    }

    pub(crate) async fn manage(&self, request: RequestId, command: Command) -> Result<Reply, RpcError> {
        match command {
            Command::ThreadRename { thread, title } => self.rename(request, thread, title).await,
            Command::ThreadRegenerateTitle { thread } => self.regenerate(request, thread).await,
            Command::ThreadShelve { thread, shelf } => {
                self.with(move |inner, live| {
                    let found = load(inner, &thread)?.sidebar;
                    let before = found.placement();
                    if before.shelf == shelf {
                        let reply = Reply::Placed {
                            before,
                            after: before,
                            revision: found.placement_revision,
                        };
                        return commit(inner, live, request, Vec::new(), reply);
                    }
                    let after = Placement { shelf, rank: None };
                    let reply = Reply::Placed {
                        before,
                        after,
                        revision: found.placement_revision + 1,
                    };
                    let event = Event::ThreadPlaced { thread, place: after };
                    commit(inner, live, request, vec![event], reply)
                })
                .await
            }
            Command::ThreadRestore {
                thread,
                place,
                revision,
            } => {
                self.with(move |inner, live| {
                    if load(inner, &thread)?.sidebar.placement_revision != revision {
                        return Err(conflict("the thread has moved since; nothing was undone"));
                    }
                    let event = Event::ThreadPlaced { thread, place };
                    commit(inner, live, request, vec![event], Reply::Accepted)
                })
                .await
            }
            Command::ThreadReorder { threads } => {
                self.with(move |inner, live| {
                    for thread in &threads {
                        load(inner, thread)?;
                    }
                    let event = Event::ThreadsReordered { threads };
                    commit(inner, live, request, vec![event], Reply::Accepted)
                })
                .await
            }
            Command::ThreadMarkRead { thread, through } => {
                self.with(move |inner, live| {
                    let mut place = load(inner, &thread)?.sidebar;
                    let events = if place.mark_read(through) {
                        vec![Event::ThreadUnreadSet {
                            thread,
                            unread: false,
                        }]
                    } else {
                        Vec::new()
                    };
                    commit(inner, live, request, events, Reply::Accepted)
                })
                .await
            }
            Command::ThreadMarkUnread { thread } => {
                self.with(move |inner, live| {
                    let events = if load(inner, &thread)?.sidebar.unread {
                        Vec::new()
                    } else {
                        vec![Event::ThreadUnreadSet { thread, unread: true }]
                    };
                    commit(inner, live, request, events, Reply::Accepted)
                })
                .await
            }
            // Thread groups (N1): a name, or none; the same one again changes nothing.
            Command::ThreadGroupSet { thread, group } => {
                let group = match group {
                    Some(name) => ftll_protocol::sidebar::group_name(&name).map_err(bad_request)?,
                    None => None,
                };
                self.with(move |inner, live| {
                    let events = if load(inner, &thread)?.group == group {
                        Vec::new()
                    } else {
                        vec![Event::ThreadGroupSet { thread, group }]
                    };
                    commit(inner, live, request, events, Reply::Accepted)
                })
                .await
            }
            Command::ThreadDelete { thread } => self.delete(request, thread).await,
            Command::ThreadFork { thread, item } => self.fork(request, thread, item, false).await,
            Command::ThreadSideChat { thread } => self.fork(request, thread, None, true).await,
            Command::ThreadMoveProject {
                thread,
                project,
                model,
                ..
            } => self.relocate(request, thread, project, model).await,
            Command::ThreadSearch {
                query,
                limit,
                channel,
            } => self.search(query, limit, channel).await,
            Command::ScratchCreate { model } => self.scratch(request, model).await,
            Command::ProjectPromote { project } => {
                self.with(move |inner, live| {
                    update_project(inner, live, request, &project, |p| {
                        if !p.sidebar.scratch {
                            return Err(bad_request(format!("{} is already a project", p.name)));
                        }
                        p.sidebar.scratch = false;
                        Ok(())
                    })
                })
                .await
            }
            // Project identity (N1)
            Command::ProjectIdentity {
                project,
                name,
                icon,
                color,
            } => {
                self.with(move |inner, live| {
                    update_project(inner, live, request, &project, |p| {
                        p.name = ftll_protocol::sidebar::project_name(&name)
                            .map_err(bad_request)?
                            .to_owned();
                        p.sidebar.icon = icon;
                        if let Some(color) = color {
                            p.sidebar.color = color;
                        }
                        Ok(())
                    })
                })
                .await
            }
            Command::ProjectPin { project, pinned } => {
                self.with(move |inner, live| {
                    update_project(inner, live, request, &project, |p| {
                        p.sidebar.pinned = pinned;
                        Ok(())
                    })
                })
                .await
            }
            Command::ProjectArchive { project, archived } => {
                self.with(move |inner, live| {
                    update_project(inner, live, request, &project, |p| {
                        if p.sidebar.archived != archived {
                            p.sidebar.archived = archived;
                            p.sidebar.archived_at = archived.then(now);
                        }
                        Ok(())
                    })
                })
                .await
            }
            other => Err(RpcError::new(
                ErrorCode::Internal,
                format!("{other:?} is not a thread management command"),
            )),
        }
    }

    /// Records `title` and gives it to the backend, under the thread's title lock so another title
    /// can't land between the two.
    async fn rename(&self, request: RequestId, thread: ThreadId, title: String) -> Result<Reply, RpcError> {
        let title = clean_title(&title)?;
        let lock = self.title_lock(&thread);
        let _held = lock.lock().await;
        let (id, wanted) = (thread.clone(), title.clone());
        let changed = self
            .with(move |inner, live| {
                // Same text isn't enough to do nothing: renaming to the backend's own title still
                // makes it the user's, so the backend can't change it later.
                let current = load(inner, &id)?;
                if current.title == wanted && current.sidebar.title_source == ftll_protocol::TitleSource::User
                {
                    commit(inner, live, request, Vec::new(), Reply::Accepted)?;
                    return Ok(false);
                }
                let event = Event::ThreadTitled {
                    thread: id,
                    title: wanted,
                };
                commit(inner, live, request, vec![event], Reply::Accepted)?;
                Ok::<_, RpcError>(true)
            })
            .await?;
        if changed {
            self.tell_title(&thread, &title).await;
        }
        Ok(Reply::Accepted)
    }

    /// Asks the backend for a title, then keeps it only if nobody renamed the thread meanwhile.
    async fn regenerate(&self, request: RequestId, thread: ThreadId) -> Result<Reply, RpcError> {
        let _using = self.read_login(&thread).await;
        let asked = self.thread(&thread).await?;
        if !asked.sidebar.can.generate_title {
            return Err(unsupported("this thread's backend can't write titles"));
        }
        let session = self.session(&thread).await?;
        self.generation_login(&asked, &session).await?;
        let model = self.settings.text_model().or(asked.model);
        let title = self
            .backend()?
            .generate_title(&session)
            .await
            .map_err(|error| crate::orchestrator::draft_error(error, model.as_deref()))?;
        let title = clean_title(&title)?;
        let lock = self.title_lock(&thread);
        let _held = lock.lock().await;
        let (id, wanted, revision) = (thread.clone(), title.clone(), asked.sidebar.title_revision);
        self.with(move |inner, live| {
            if load(inner, &id)?.sidebar.title_revision != revision {
                return Err(conflict(
                    "the thread was renamed while a title was being written; kept that name",
                ));
            }
            let event = Event::ThreadTitled {
                thread: id,
                title: wanted,
            };
            commit(inner, live, request, vec![event], Reply::Accepted)
        })
        .await?;
        self.tell_title(&thread, &title).await;
        Ok(Reply::Accepted)
    }

    /// Gives the backend the title so its own titling won't replace it. A write that fails is
    /// queued for [`Self::keep_titles`], which keeps trying.
    async fn tell_title(&self, thread: &ThreadId, title: &str) {
        if !self.write_title(thread, title).await {
            self.repair_title(thread.clone());
        }
    }

    /// One attempt at the backend's title. True when it took, or when there's nothing to write to.
    async fn write_title(&self, thread: &ThreadId, title: &str) -> bool {
        let Ok(backend) = self.backend() else { return true };
        let Ok(session) = self.session(thread).await else {
            return true;
        };
        match backend.set_title(&session, title).await {
            // A session the backend no longer has has no title to set.
            Ok(()) | Err(BackendError::UnknownSession(_)) => true,
            Err(error) => {
                tracing::warn!(%error, %thread, "setting the backend's title failed; will try again");
                false
            }
        }
    }

    fn repair_title(&self, thread: ThreadId) {
        self.sidebar
            .retitle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(thread);
        self.sidebar.retitled.notify_one();
    }

    /// Deletes the backend session, then the thread. A failed backend delete is tried once more: if
    /// the first attempt deleted it before failing (a timeout), the second finds it gone, which
    /// counts as deleted. A crash between the two steps leaves the thread, and deleting it again
    /// finishes the job the same way.
    async fn delete(&self, request: RequestId, thread: ThreadId) -> Result<Reply, RpcError> {
        let found = self.thread(&thread).await?;
        let id = thread.clone();
        let session = self
            .read(move |store| store.session(&id))
            .await
            .map_err(internal)?;
        if let Some(session) = &session {
            let backend = self.backend()?;
            match backend.delete_session(session).await {
                Ok(()) | Err(BackendError::UnknownSession(_)) => {}
                Err(first) => {
                    tracing::warn!(error = %first, %thread, "deleting the session failed; trying again");
                    match backend.delete_session(session).await {
                        Ok(()) | Err(BackendError::UnknownSession(_)) => {}
                        Err(error) => return Err(backend_error(error)),
                    }
                }
            }
        }
        let project = found.project.clone();
        // terminal
        let deleting = thread.clone();
        let emptied = self
            .with(move |inner, live| {
                commit(
                    inner,
                    live,
                    request,
                    vec![Event::ThreadDeleted {
                        thread: thread.clone(),
                    }],
                    Reply::Accepted,
                )?;
                inner.active.remove(&thread);
                inner.waiting.remove(&thread);
                inner.keys.retain(|(t, _), _| *t != thread);
                let project = inner.store.project(&project).map_err(internal)?;
                let left = inner
                    .store
                    .threads()
                    .map_err(internal)?
                    .iter()
                    .filter(|t| Some(&t.project) == project.as_ref().map(|p| &p.id))
                    .count();
                Ok::<_, RpcError>(project.filter(|p| p.sidebar.scratch && left == 0))
            })
            .await?;
        // terminal: its terminals stop with it, and any that was starting.
        self.terminals.close_thread(&deleting);
        // Agent questions (U6): the files its answers named go with it.
        if let Some(root) = self.options.question_files.clone() {
            let thread = deleting.clone();
            let removed = tokio::task::spawn_blocking(move || {
                crate::approvals::files::remove_thread(&root, &thread);
            });
            if let Err(error) = removed.await {
                tracing::warn!(%error, "removing a thread's answer files stopped");
            }
        }
        if let Some(project) = emptied {
            // A scratch folder goes with its last thread only when nothing was written in it.
            match tokio::fs::remove_dir(&project.path).await {
                Ok(()) => tracing::info!(path = %project.path, "removed an empty scratch folder"),
                Err(error) => tracing::debug!(%error, path = %project.path, "kept a scratch folder"),
            }
        }
        Ok(Reply::Accepted)
    }

    async fn fork(
        &self,
        request: RequestId,
        source: ThreadId,
        item: Option<TurnItemId>,
        side_chat: bool,
    ) -> Result<Reply, RpcError> {
        let _gate = self.enter_thread(&source).await;
        let id = source.clone();
        let (snapshot, recorded, active) = self
            .with(move |inner, _| {
                let snapshot = inner.store.thread_snapshot(&id)?;
                let recorded = inner.store.message_refs(&id)?;
                Ok::<_, StoreError>((snapshot, recorded, inner.active.get(&id).cloned()))
            })
            .await
            .map_err(internal)?;
        let snapshot = snapshot.ok_or_else(|| not_found(format!("thread {source}")))?;
        let original = snapshot.thread;
        crate::approvals::managed::check(self.options.max_runtime_mode, original.runtime_mode)?;
        if original.sidebar.can.predates_forks {
            return Err(unsupported(PREDATES_FORKS));
        }
        if !original.sidebar.can.fork {
            return Err(unsupported("this thread's backend can't fork"));
        }
        if let Some(run) = active {
            let chosen = item
                .as_ref()
                .and_then(|id| snapshot.items.iter().find(|i| &i.id == id));
            if chosen.is_none_or(|i| i.run.as_ref() == Some(&run)) {
                return Err(conflict(
                    "that reply is still being written; fork it once it ends",
                ));
            }
        }
        let session = self.session(&source).await?;
        // Thread extras (U4): a fresh session (`thread.clear`) never had what came before it, and
        // the old session's ids are gone, so a cut there can't be made exactly: refused.
        if let Some(id) = &item {
            let (owner, at) = (
                source.clone(),
                snapshot.items.iter().find(|i| &i.id == id).map(|i| i.ordinal),
            );
            let from = self
                .read(move |store| store.session_from(&owner))
                .await
                .map_err(internal)?;
            if from.zip(at).is_some_and(|(from, at)| at < from) {
                return Err(unsupported(BEFORE_CLEAR));
            }
        }
        let backend = self.backend()?;
        let mut thread = threads::new_thread(
            original.project.clone(),
            backend.id(),
            original.model.clone(),
            Some(if side_chat {
                "Side chat".into()
            } else {
                format!("{} (fork)", original.title)
            }),
            now(),
        );
        thread.sidebar.can = original.sidebar.can;
        // git: the backend's copy of the session works where the original did.
        thread.workspace = original.workspace.clone();
        // Approvals: a fork goes on as its thread would, under its mode and grants, on the same
        // server (with or without the project's config). Its new session is made to ask FTLL
        // before its first prompt.
        thread.runtime_mode = original.runtime_mode;
        thread.grants.clone_from(&original.grants);
        thread.project_config = original.project_config;
        // Composer: the fork runs with the original's settings.
        thread.variant.clone_from(&original.variant);
        thread.login.clone_from(&original.login);
        // Thread extras (U4): the fork links back to where it came from.
        thread.forked_from = Some(Box::new(ftll_protocol::ForkOrigin {
            side_chat,
            thread: source.clone(),
            item: item.clone(),
            title: original.title.clone(),
        }));
        let copy = fork_items(&snapshot.items, item.as_ref(), &thread.id)?;
        // Each user message's backend id, minted before it was sent (or recorded as a fork's copy).
        // One never recorded is left out; the backend then refuses a cut that would carry it
        // unseen.
        let message = |id: &TurnItemId| recorded.get(id).cloned();
        let at = ForkPoint {
            keep: copy
                .kept
                .iter()
                .filter_map(|(source, _)| message(source))
                .collect(),
            later: copy.later.iter().filter_map(&message).collect(),
        };
        self.bind_login(&original, &session, None, false).await?;
        let forked = backend.fork_session(&session, at).await.map_err(backend_error)?;
        self.bind_login(&thread, &forked.session, None, false).await?;
        let copies: HashMap<String, &TurnItemId> = copy
            .kept
            .iter()
            .filter_map(|(source, copied)| message(source).map(|id| (id, copied)))
            .collect();
        let messages = forked
            .messages
            .iter()
            .filter_map(|(source, fork)| copies.get(source).map(|copied| ((*copied).clone(), fork.clone())))
            .collect();
        if let Err(error) = backend.set_title(&forked.session, &thread.title).await {
            tracing::warn!(%error, "the fork kept the backend's title");
        }
        let pairs = copy.kept.clone();
        let reply = self
            .open_thread(request, Vec::new(), thread, forked.session, copy.items, messages)
            .await?;
        // Composer: a copied message gets its own copy of its attachment bytes, for its previews.
        let copied = self
            .with(move |inner, _| {
                for (source, copy) in &pairs {
                    inner.store.copy_item_blobs(source, copy)?;
                }
                Ok::<_, StoreError>(())
            })
            .await;
        if let Err(error) = copied {
            tracing::warn!(%error, "a fork's messages lost their attachment previews");
        }
        Ok(reply)
    }

    /// Runs a search on its own read-only connection, off the store lock. A newer search on the
    /// same channel, or the time budget, stops it early.
    async fn search(&self, query: String, limit: u32, channel: Option<String>) -> Result<Reply, RpcError> {
        let limit = limit.clamp(1, SEARCH_LIMIT);
        let Some(database) = self.options.database.clone() else {
            let searched = query.clone();
            let hits = self
                .read(move |store| store.search(&searched, limit))
                .await
                .map_err(internal)?;
            return Ok(Reply::SearchResults { query, hits });
        };
        let ticket = channel.map(|channel| {
            let mut searches = self
                .sidebar
                .searches
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let latest = searches.entry(channel).or_default().clone();
            let mine = latest.fetch_add(1, Ordering::SeqCst) + 1;
            (latest, mine)
        });
        let reader = self.sidebar.reader.clone();
        let searched = query.clone();
        let mine = ticket.clone();
        let hits = tokio::task::spawn_blocking(move || {
            let mut reader = reader.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if reader.is_none() {
                let flags =
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
                *reader = Some(rusqlite::Connection::open_with_flags(&database, flags)?);
            }
            let conn = reader.as_ref().expect("opened above");
            let started = Instant::now();
            conn.progress_handler(
                SEARCH_CHECK_EVERY,
                Some(move || {
                    let superseded = ticket
                        .as_ref()
                        .is_some_and(|(latest, mine)| latest.load(Ordering::SeqCst) != *mine);
                    superseded || started.elapsed() > SEARCH_BUDGET
                }),
            );
            let hits = crate::store::search(conn, &searched, limit);
            conn.progress_handler(0, None::<fn() -> bool>);
            hits
        })
        .await
        .map_err(|error| RpcError::new(ErrorCode::Internal, error.to_string()))?;
        search_reply(query, hits, superseded(mine.as_ref()))
    }

    async fn scratch(&self, request: RequestId, model: Option<String>) -> Result<Reply, RpcError> {
        crate::credentials::dispatch::check_model(model.as_deref())?;
        let root = self
            .options
            .scratch_dir
            .as_ref()
            .ok_or_else(|| unsupported("this satellite has no scratch folder configured"))?;
        let backend = self.backend()?;
        let at = now();
        let id = uuid::Uuid::new_v4().simple().to_string();
        let folder = root.join(format!("{}-{}", date(at), &id[..8]));
        tokio::fs::create_dir_all(&folder)
            .await
            .map_err(|error| RpcError::new(ErrorCode::Internal, format!("{}: {error}", folder.display())))?;
        let made = async {
            let path = projects::resolve(&folder.to_string_lossy())?;
            let mut project = projects::new_project(path, at);
            project.sidebar.scratch = true;
            let session = backend
                .start_session(StartSession {
                    project_config: true,
                    directory: project.path.clone(),
                    config: ftll_backend::SessionConfig {
                        model: model.clone(),
                        ..ftll_backend::SessionConfig::default()
                    },
                })
                .await
                .map_err(backend_error)?;
            let mut thread = threads::new_thread(project.id.clone(), backend.id(), model, None, at);
            thread.sidebar.can = abilities(backend.capabilities());
            // Approvals: in the mode new threads start in.
            thread.runtime_mode = self
                .read(|store| store.default_runtime_mode())
                .await
                .map_err(internal)?;
            let events = vec![Event::ProjectAdded { project }];
            self.open_thread(request, events, thread, session, Vec::new(), Vec::new())
                .await
        }
        .await;
        if made.is_err() {
            // Only the empty folder made above; anything else in it stays.
            let _ = tokio::fs::remove_dir(&folder).await;
        }
        made
    }

    /// Hands threads whose backend title strayed from the user's to [`Self::keep_titles`].
    pub(crate) async fn queue_retitles(&self) {
        let strayed = self.with(|inner, _| std::mem::take(&mut inner.retitle)).await;
        for thread in strayed {
            self.repair_title(thread);
        }
    }

    /// Writes the user's title to the backend for each queued thread, under its title lock, until
    /// the daemon stops. Each write uses the title the thread has then, so only the latest counts.
    /// A queued thread is written at once; a write that fails waits and tries again, the wait
    /// doubling up to five minutes, until it takes or the title stops being the user's. Runs once
    /// per daemon.
    pub async fn keep_titles(self: Arc<Self>) {
        let backoff = Backoff {
            first: self.options.title_retry.unwrap_or(Duration::from_secs(1)),
            max: Duration::from_secs(300),
        };
        let wake = self.sidebar.retitled.clone();
        // A write that failed before the daemon stopped is still owed, and the backend may have
        // retitled a session meanwhile, with no event to say so: every title the user gave is
        // written once more at start. Writing a title the backend already has changes nothing.
        match self.read(|store| store.user_titled()).await {
            Ok(threads) => threads.into_iter().for_each(|thread| self.repair_title(thread)),
            Err(error) => tracing::warn!(%error, "could not list the titles to write at start"),
        }
        // Only while it works on a thread does the task hold the daemon, so it ends with it.
        let daemon = Arc::downgrade(&self);
        drop(self);
        // Per thread: when to write next, and its failed writes so far. Ordered, so a history
        // replays the same.
        let mut due: std::collections::BTreeMap<ThreadId, (tokio::time::Instant, Retry)> =
            std::collections::BTreeMap::new();
        loop {
            {
                let Some(this) = daemon.upgrade() else { return };
                let queued = std::mem::take(
                    &mut *this
                        .sidebar
                        .retitle
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner),
                );
                let now = tokio::time::Instant::now();
                for thread in queued {
                    due.entry(thread).or_insert((now, Retry::new(backoff)));
                }
                let ready: Vec<ThreadId> = due
                    .iter()
                    .filter(|(_, (at, _))| *at <= now)
                    .map(|(thread, _)| thread.clone())
                    .collect();
                for thread in ready {
                    let lock = this.title_lock(&thread);
                    let _held = lock.lock().await;
                    let owned = this
                        .thread(&thread)
                        .await
                        .ok()
                        .filter(|t| t.sidebar.title_source == ftll_protocol::TitleSource::User);
                    let Some(current) = owned else {
                        due.remove(&thread);
                        continue;
                    };
                    if this.write_title(&thread, &current.title).await {
                        due.remove(&thread);
                    } else {
                        let mut retry = due.get(&thread).map_or(Retry::new(backoff), |(_, retry)| *retry);
                        let at = tokio::time::Instant::now() + retry.next_wait();
                        due.insert(thread, (at, retry));
                    }
                }
            }
            let next = due.values().map(|(at, _)| *at).min();
            tokio::select! {
                () = wake.notified() => {}
                () = async {
                    match next {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                } => {}
            }
        }
    }

    /// Applies [`tidy`] now.
    pub async fn tidy_shelves(&self) {
        // Settings and providers: the commander's setting, when it set one, over the flag.
        let settle_after = self.settings.settle_after().unwrap_or(self.options.settle_after);
        let result = self
            .with(move |inner, live| {
                let threads = inner.store.threads().map_err(internal)?;
                let events = tidy(&threads, now(), settle_after);
                if events.is_empty() {
                    return Ok(());
                }
                inner
                    .commit(
                        live,
                        Batch {
                            events,
                            ..Batch::default()
                        },
                    )
                    .map(drop)
            })
            .await;
        if let Err(error) = result {
            tracing::error!(%error, "could not tidy shelves");
        }
    }

    /// Tidies shelves every `every` until the daemon stops.
    pub async fn keep_shelves(self: Arc<Self>, every: Duration) {
        let mut ticks = tokio::time::interval(every);
        loop {
            ticks.tick().await;
            self.tidy_shelves().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use ftll_protocol::{ItemStatus, ThreadSidebar};

    use super::*;

    fn thread(id: &str, shelf: Shelf, status: ThreadStatus, updated_at: Millis) -> Thread {
        Thread {
            group: None,
            runtime_mode: Default::default(),
            grants: Vec::new(),
            project_config: true,
            id: id.into(),
            project: "p".into(),
            title: id.into(),
            backend: "opencode".into(),
            model: None,
            variant: None,
            status,
            created_at: 0,
            updated_at,
            sidebar: ThreadSidebar {
                shelf,
                ..ThreadSidebar::default()
            },
            workspace: None,
            pr: None,
            issue: None,
            machine: None,
            resume_at: None,
            login: Default::default(),
            activity: None,
            forked_from: None,
        }
    }

    #[test]
    fn a_search_a_newer_one_stopped_answers_empty_and_a_slow_one_errors() {
        let interrupted = || {
            Err(StoreError::Sql(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_INTERRUPT),
                None,
            )))
        };
        assert_eq!(
            search_reply("old".into(), interrupted(), true),
            Ok(Reply::SearchResults {
                query: "old".into(),
                hits: Vec::new()
            }),
            "no banner for a search the user typed past"
        );
        let slow = search_reply("slow".into(), interrupted(), false).unwrap_err();
        assert_eq!(slow.code, ErrorCode::Conflict);
    }

    #[test]
    fn scratch_folders_are_named_by_utc_date() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_765_238_400_000), "2025-12-09");
        assert_eq!(date(951_782_400_000), "2000-02-29");
    }

    #[test]
    fn tidying_wakes_due_snoozes_and_settles_idle_open_threads_only() {
        let day = 86_400_000;
        let now = 30 * day;
        let threads = [
            thread(
                "due",
                Shelf::Snoozed { until: Some(now - 1) },
                ThreadStatus::Idle,
                0,
            ),
            thread(
                "later",
                Shelf::Snoozed { until: Some(now + 1) },
                ThreadStatus::Idle,
                0,
            ),
            thread("forever", Shelf::Snoozed { until: None }, ThreadStatus::Idle, 0),
            thread("stale", Shelf::Active, ThreadStatus::Idle, now - 8 * day),
            thread("running", Shelf::Active, ThreadStatus::Running, now - 8 * day),
            thread(
                "asking",
                Shelf::Active,
                ThreadStatus::NeedsApproval,
                now - 8 * day,
            ),
            thread("fresh", Shelf::Active, ThreadStatus::Idle, now - day),
            thread("pinned", Shelf::Pinned, ThreadStatus::Idle, now - 8 * day),
        ];
        let events = tidy(&threads, now, Some(Duration::from_secs(7 * 86_400)));
        let active = Placement::default();
        let settled = Placement {
            shelf: Shelf::Settled,
            rank: None,
        };
        assert_eq!(
            events,
            [
                Event::ThreadPlaced {
                    thread: "due".into(),
                    place: active
                },
                Event::ThreadPlaced {
                    thread: "stale".into(),
                    place: settled
                },
            ]
        );
        assert!(tidy(&threads[3..4], now, None).is_empty(), "no rule, no settling");
    }

    #[test]
    fn a_thread_unsettled_by_hand_is_not_settled_again_by_the_next_tick() {
        let day = 86_400_000;
        let now = 30 * day;
        let mut old = thread("old", Shelf::Settled, ThreadStatus::Idle, now - 8 * day);
        old.sidebar.place(Placement::default(), now - 1000);
        assert!(
            tidy(&[old], now, Some(Duration::from_secs(7 * 86_400))).is_empty(),
            "placing it counts as touching it"
        );
    }

    fn item(id: &str, run: Option<&str>, body: TurnItemBody, status: ItemStatus) -> TurnItem {
        TurnItem {
            id: TurnItemId::from(id),
            thread: "src".into(),
            run: run.map(RunId::from),
            ordinal: 0,
            status,
            body,
            parent: None,
            started_at: None,
            ended_at: None,
        }
    }

    fn user(text: &str) -> TurnItemBody {
        TurnItemBody::UserMessage {
            text: text.into(),
            attachments: Vec::new(),
        }
    }

    fn said(text: &str) -> TurnItemBody {
        TurnItemBody::AssistantMessage {
            text: text.into(),
            streaming: false,
        }
    }

    #[test]
    fn a_fork_from_a_reply_keeps_its_whole_run_and_names_the_messages_on_each_side() {
        let items = [
            item("u1", Some("r1"), user("one"), ItemStatus::Completed),
            item("a1", Some("r1"), said("first"), ItemStatus::Completed),
            item("t1", Some("r1"), said("and more"), ItemStatus::Completed),
            item("u2", Some("r2"), user("two"), ItemStatus::Completed),
            item("a2", Some("r2"), said("second"), ItemStatus::Completed),
        ];
        let into = ThreadId::from("fork");
        let copy = fork_items(&items, Some(&"a1".into()), &into).unwrap();
        assert_eq!(copy.items.len(), 3, "the rest of run r1 comes along");
        assert_eq!(
            copy.kept.iter().map(|(s, _)| s.as_str()).collect::<Vec<_>>(),
            ["u1"]
        );
        assert_eq!(copy.later, [TurnItemId::from("u2")]);
        assert!(copy.items.iter().all(|i| i.thread == into));
        assert_eq!(
            copy.items.iter().map(|i| i.ordinal).collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert!(fork_items(&items, Some(&"nope".into()), &into).is_err());
    }

    #[test]
    fn a_fork_of_a_fork_still_cuts_at_the_end_of_a_copied_run() {
        let items = [
            item("u1", Some("r1"), user("one"), ItemStatus::Completed),
            item("a1", Some("r1"), said("first"), ItemStatus::Completed),
            item("t1", Some("r1"), said("and more"), ItemStatus::Completed),
            item("u2", Some("r2"), user("two"), ItemStatus::Completed),
            item("a2", Some("r2"), said("second"), ItemStatus::Completed),
        ];
        let first = fork_items(&items, None, &"fork1".into()).unwrap();
        let runs: Vec<_> = first.items.iter().map(|i| i.run.clone()).collect();
        assert!(runs.iter().all(Option::is_some), "copies keep a run");
        assert_eq!(runs[0], runs[2], "one source run maps to one copied run");
        assert_ne!(runs[2], runs[3]);
        let reply = first.items[1].id.clone();
        let nested = fork_items(&first.items, Some(&reply), &"fork2".into()).unwrap();
        assert_eq!(
            nested.items.len(),
            3,
            "the copied reply's run still has all three items"
        );
    }

    #[test]
    fn a_fork_closes_only_what_was_still_running() {
        let items = [
            item("u1", Some("r1"), user("one"), ItemStatus::Completed),
            item(
                "x1",
                Some("r1"),
                TurnItemBody::CommandExecution {
                    command: "false".into(),
                    output: None,
                    exit_code: Some(1),
                },
                ItemStatus::Failed,
            ),
            item(
                "a1",
                Some("r1"),
                TurnItemBody::AssistantMessage {
                    text: "half".into(),
                    streaming: true,
                },
                ItemStatus::Running,
            ),
        ];
        let copy = fork_items(&items, None, &"fork".into()).unwrap();
        assert_eq!(
            copy.items[1].status,
            ItemStatus::Failed,
            "history isn't rewritten"
        );
        assert_eq!(
            copy.items[2].status,
            ItemStatus::Completed,
            "a copied reply isn't left streaming"
        );
    }
}
