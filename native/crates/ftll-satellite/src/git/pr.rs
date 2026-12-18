//! A thread's pull request: linking it, keeping its state in sync, and watching it for the agent.
//!
//! - **Linking.** A pull request a git action opens (or finds open for the branch) links at once.
//!   One whose head is the thread's branch links when the satellite finds it. The user links or
//!   unlinks one by hand; an unlinked one is never linked again by its branch.
//! - **Sync.** Check active PRs and running CI every minute, quiet ones every five.
//!   Check for a missing PR every fifteen minutes. Stop a day after closure or at merge.
//!   The Construct shares change feeds and applies GitHub's quota and retry deadlines.
//! - **Watch.** A watched pull request's new failing checks and new reviews and comments become a
//!   follow-up message to the thread's agent. What a follow-up reports is marked in the same
//!   transaction that records the follow-up, so each failure or remark is told once. Follow-ups
//!   wait in `git_pr_wakes` until the agent is free, and go out under a request id derived from
//!   the follow-up and its attempt, so a crash between sending and marking it sent can't send it
//!   twice.
//!
//! Every change to one thread's pull request (link, unlink, watch, sync) runs under that thread's
//! lock and re-reads the thread there.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ftll_backend::Backend;
use ftll_protocol::git::{PrState, ThreadPr};
use ftll_protocol::repos::{PullRead, PullSelector};
use ftll_protocol::{Command, ErrorCode, Event, ProjectId, Reply, RequestId, RpcError, Thread, ThreadId};
use futures_util::{StreamExt, stream};
use tokio::sync::Notify;

use super::forge::{Detail, ForgeError, Outcome, Remark, selector};
#[cfg(feature = "test-seams")]
use super::forge::{Forge, Gh};
use super::ops;
use crate::orchestrator::{Orchestrator, internal, not_found};
use crate::store::prs::Row;
use crate::store::{Batch, now};

impl super::Git {
    /// Read GitHub through the Construct, including folders opened before FTLL managed copies.
    async fn read_pr(
        &self,
        project: &ProjectId,
        dir: &std::path::Path,
        common: &std::path::Path,
        selector: PullSelector,
        fresh: bool,
    ) -> Result<(Option<String>, Option<Detail>), ForgeError> {
        let link = self
            .upstream_link(dir, common)
            .await
            .map_err(|e| ForgeError::Failed(e.message))?;
        if let Some(link) = link {
            let request = ftll_protocol::machine::Uplink::RepoPullRead {
                project: project.clone(),
                selector,
                fresh,
            };
            let reply = link
                .request_within::<_, PullRead>(&request, super::forge::DEADLINE)
                .await
                .map_err(|e| ForgeError::Failed(e.to_string()))?;
            return match reply {
                PullRead::Found { login, view } => Ok((login, Some(super::forge::detail(&view)?))),
                PullRead::Missing => Ok((None, None)),
                PullRead::Limited => Err(ForgeError::GatewayLimited),
            };
        }
        let forge = match self.local_forge(dir).await {
            Ok(forge) => forge,
            Err(_) if matches!(selector, PullSelector::Branch(_)) => return Ok((None, None)),
            Err(error) => return Err(ForgeError::Failed(error.message)),
        };
        let login = match forge.status().await {
            ftll_protocol::git::Forge::Ready { login } => login,
            _ if matches!(selector, PullSelector::Branch(_)) => return Ok((None, None)),
            ftll_protocol::git::Forge::Missing => return Err(ForgeError::Missing),
            other => {
                return Err(ForgeError::Failed(
                    other.why().unwrap_or("Forge unavailable").into(),
                ));
            }
        };
        let name = match selector {
            PullSelector::Number(n) => n.to_string(),
            PullSelector::Branch(s) | PullSelector::Url(s) => s,
        };
        Ok((login, forge.view(dir, &name).await?))
    }

    pub(super) async fn find_pr(
        &self,
        project: &ProjectId,
        dir: &std::path::Path,
        common: &std::path::Path,
        selector: String,
    ) -> Result<Detail, RpcError> {
        let reference = selector
            .parse()
            .map(PullSelector::Number)
            .unwrap_or_else(|_| PullSelector::Url(selector.clone()));
        self.read_pr(project, dir, common, reference, true)
            .await
            .map_err(forge_error)?
            .1
            .ok_or_else(|| RpcError::new(ErrorCode::NotFound, format!("No pull request {selector}")))
    }
}

/// How often pull requests are looked at, and how reads back off.
#[derive(Debug, Clone)]
pub struct Timing {
    /// How often the loop looks for work: reads due, follow-ups to deliver.
    pub tick: Duration,
    /// Between reads of an active pull request or one with checks running.
    pub open: Duration,
    /// Between reads once the pull request has been idle for `idle_after`.
    pub idle: Duration,
    pub idle_after: Duration,
    /// The longest a failing read backs off.
    pub backoff_max: Duration,
    /// How long GitHub's rate limit pauses every read.
    pub rate_pause: Duration,
    /// How often threads without a pull request are checked for one on their branch, and how
    /// recently active a thread must be for that.
    pub discover: Duration,
    pub discover_within: Duration,
    /// Reads one tick makes at most.
    pub reads_per_tick: usize,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            tick: Duration::from_secs(5),
            open: Duration::from_secs(60),
            idle: Duration::from_secs(5 * 60),
            idle_after: Duration::from_secs(30 * 60),
            backoff_max: Duration::from_secs(15 * 60),
            rate_pause: Duration::from_secs(15 * 60),
            discover: Duration::from_secs(15 * 60),
            discover_within: Duration::from_secs(24 * 60 * 60),
            reads_per_tick: 50,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Due {
    at: Instant,
    failures: u32,
}

enum SyncResult {
    Linked { open: bool, active: bool },
    Missing,
    Done,
}

fn closed_mark(id: &ThreadId, pr: &Detail) -> Row {
    let key = format!("closed:{}:", pr.number);
    if pr.state == PrState::Closed {
        Row::Mark {
            thread: id.clone(),
            key,
            at: pr.closed_at.unwrap_or_else(now),
        }
    } else {
        Row::Unmark {
            thread: id.clone(),
            prefix: key,
        }
    }
}

/// What the satellite keeps for pull requests.
pub struct Prs {
    #[cfg(feature = "test-seams")]
    forge: Mutex<Arc<dyn Forge>>,
    timing: Mutex<Timing>,
    locks: Mutex<HashMap<ThreadId, Arc<tokio::sync::Mutex<()>>>>,
    due: Mutex<HashMap<ThreadId, Due>>,
    paused_until: Mutex<Option<Instant>>,
    discovered_at: Mutex<Option<Instant>>,
    /// Reads made, for tests of backoff and stopping.
    reads: std::sync::atomic::AtomicUsize,
    kick: Notify,
    pub(super) binding_changed: tokio::sync::watch::Sender<(ThreadId, i64)>,
}

impl Default for Prs {
    fn default() -> Self {
        Self {
            #[cfg(feature = "test-seams")]
            forge: Mutex::new(Arc::new(Gh::new(""))),
            timing: Mutex::new(Timing::default()),
            locks: Mutex::default(),
            due: Mutex::default(),
            paused_until: Mutex::default(),
            discovered_at: Mutex::default(),
            reads: std::sync::atomic::AtomicUsize::new(0),
            kick: Notify::new(),
            binding_changed: tokio::sync::watch::channel(("".into(), 0)).0,
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Prs {
    #[cfg(feature = "test-seams")]
    pub fn forge(&self) -> Arc<dyn Forge> {
        lock(&self.forge).clone()
    }

    #[cfg(feature = "test-seams")]
    pub fn configure(&self, forge: Arc<dyn Forge>, timing: Timing) {
        *lock(&self.forge) = forge;
        *lock(&self.timing) = timing;
    }

    pub fn timing(&self) -> Timing {
        lock(&self.timing).clone()
    }

    /// Reads of pull requests made so far.
    pub fn reads(&self) -> usize {
        self.reads.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// How long until `thread`'s pull request is read next, if it is scheduled.
    pub fn due_in(&self, thread: &ThreadId) -> Option<Duration> {
        lock(&self.due)
            .get(thread)
            .map(|d| d.at.saturating_duration_since(Instant::now()))
    }

    /// Makes `thread`'s next read due now, keeping its failures: for tests of backoff.
    pub fn due_now(&self, thread: &ThreadId) {
        if let Some(due) = lock(&self.due).get_mut(thread) {
            due.at = Instant::now();
        }
    }

    /// Whether GitHub's rate limit has paused every read.
    pub fn paused(&self) -> bool {
        lock(&self.paused_until).is_some_and(|until| until > Instant::now())
    }

    /// Ends a rate-limit pause now.
    pub fn resume(&self) {
        *lock(&self.paused_until) = None;
    }

    pub(crate) fn thread_lock(&self, thread: &ThreadId) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = lock(&self.locks);
        locks.retain(|_, l| Arc::strong_count(l) > 1);
        locks.entry(thread.clone()).or_default().clone()
    }

    /// Reads `thread`'s pull request on the next tick.
    fn soon(&self, thread: &ThreadId) {
        lock(&self.due).insert(
            thread.clone(),
            Due {
                at: Instant::now(),
                failures: 0,
            },
        );
        self.kick.notify_one();
    }
}

pub(crate) fn forge_error(error: ForgeError) -> RpcError {
    match error {
        ForgeError::Missing => RpcError::new(
            ErrorCode::Unsupported,
            ftll_protocol::git::Forge::Missing.why().unwrap_or_default(),
        ),
        ForgeError::RateLimited | ForgeError::GatewayLimited => {
            RpcError::new(ErrorCode::Conflict, error.to_string())
        }
        ForgeError::Timeout(_) => RpcError::new(ErrorCode::Backend, error.to_string()),
        ForgeError::Failed(message) => RpcError::new(ErrorCode::Conflict, message),
    }
}

/// The marks of pull request `number`.
fn seen_prefix(number: u64) -> String {
    format!("seen:{number}:")
}

fn watch_key(number: u64) -> String {
    format!("watch:{number}")
}

fn ignore_key(number: u64) -> String {
    format!("ignore:{number}")
}

/// What a watch tells the agent about one read, and the marks that keep it from telling again.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub lines: Vec<String>,
    pub marks: Vec<String>,
}

const LISTED: usize = 8;
const SNIPPET: usize = 400;

fn snippet(body: &str) -> String {
    let flat: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= SNIPPET {
        return flat;
    }
    let cut: String = flat.chars().take(SNIPPET - 3).collect();
    format!("{cut}...")
}

/// What's new on a watched pull request since `seen`: failing checks not yet told, and reviews
/// and comments made since the watch began (`since`), not by `me`, not yet told. Pure.
pub fn report(detail: &Detail, seen: &HashSet<String>, since: i64, me: Option<&str>) -> Report {
    let mut out = Report::default();
    let prefix = seen_prefix(detail.number);
    let failed: Vec<_> = detail
        .checks
        .iter()
        .filter(|c| c.outcome == Outcome::Failed)
        .filter(|c| !seen.contains(&format!("{prefix}check:{}", c.key())))
        .collect();
    if !failed.is_empty() {
        let on = detail
            .head_oid
            .as_deref()
            .map(|oid| format!(" on {}", oid.chars().take(7).collect::<String>()))
            .unwrap_or_default();
        out.lines.push(format!("- Checks failed{on}:"));
        for check in failed.iter().take(LISTED) {
            let url = check.url.as_deref().map(|u| format!(" {u}")).unwrap_or_default();
            out.lines.push(format!("  - {}{url}", check.name));
        }
        if failed.len() > LISTED {
            out.lines.push(format!("  - and {} more", failed.len() - LISTED));
        }
        out.marks
            .extend(failed.iter().map(|c| format!("{prefix}check:{}", c.key())));
    }
    let remarks: Vec<&Remark> = detail
        .remarks
        .iter()
        .filter(|r| r.at >= since)
        .filter(|r| me.is_none() || r.author.as_deref() != me)
        .filter(|r| !seen.contains(&format!("{prefix}remark:{}", r.id)))
        .collect();
    if !remarks.is_empty() {
        let noun = if remarks.len() == 1 { "comment" } else { "comments" };
        out.lines.push(format!("- {} new {noun}:", remarks.len()));
        for remark in remarks.iter().take(LISTED) {
            let who = remark.author.as_deref().unwrap_or("someone");
            let body = snippet(&remark.body);
            let said = match (&remark.review, body.is_empty()) {
                (Some(state), true) => state.replace('_', " "),
                (Some(state), false) if state != "commented" => {
                    format!("\"{body}\" ({})", state.replace('_', " "))
                }
                _ => format!("\"{body}\""),
            };
            let url = remark.url.as_deref().map(|u| format!(" {u}")).unwrap_or_default();
            out.lines.push(format!("  - {who}: {said}{url}"));
        }
        if remarks.len() > LISTED {
            out.lines.push(format!("  - and {} more", remarks.len() - LISTED));
        }
        out.marks
            .extend(remarks.iter().map(|r| format!("{prefix}remark:{}", r.id)));
    }
    out
}

/// The follow-up an agent gets for `lines` about pull request `pr`.
pub fn wake_text(pr: &ThreadPr, lines: &[String]) -> String {
    format!(
        "Update on pull request #{} ({}), which FTLL is watching for you:\n{}\n\nLook into it and fix what needs fixing, then push again.",
        pr.number,
        pr.url,
        lines.join("\n")
    )
}

impl<B: Backend> Orchestrator<B> {
    async fn load_thread(&self, thread: &ThreadId) -> Result<Thread, RpcError> {
        let id = thread.clone();
        self.read(move |store| store.thread(&id))
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found(format!("thread {thread}")))
    }

    /// Links `detail` to `thread`. Relinking the one already linked updates it and keeps its watch.
    pub(crate) async fn pr_link(&self, thread: &ThreadId, detail: &Detail) -> Result<ThreadPr, RpcError> {
        self.link_detail(thread, detail, false).await
    }

    async fn link_detail(
        &self,
        thread: &ThreadId,
        detail: &Detail,
        discovered: bool,
    ) -> Result<ThreadPr, RpcError> {
        let held = self.git.prs.thread_lock(thread);
        let _held = held.lock().await;
        let (id, detail) = (thread.clone(), detail.clone());
        let pr = self
            .with(move |inner, live| {
                let current = inner
                    .store
                    .thread(&id)
                    .map_err(internal)?
                    .ok_or_else(|| not_found(format!("thread {id}")))?
                    .pr;
                // A branch lookup may finish after a manual link or unlink.
                if discovered
                    && (current.is_some()
                        || inner
                            .store
                            .pr_mark(&id, &ignore_key(detail.number))
                            .map_err(internal)?
                            .is_some())
                {
                    return Err(RpcError::bad_request(
                        "The pull request link changed during discovery",
                    ));
                }
                let same = current.as_ref().is_some_and(|c| c.number == detail.number);
                let pr = detail.thread_pr(same && current.as_ref().is_some_and(|c| c.watch));
                let event = match &current {
                    Some(c) if same && *c == pr => None,
                    _ if same => Some(Event::ThreadPrUpdated {
                        thread: id.clone(),
                        pr: pr.clone(),
                    }),
                    _ => Some(Event::ThreadPrLinked {
                        thread: id.clone(),
                        pr: pr.clone(),
                    }),
                };
                let mut prs = vec![Row::Unmark {
                    thread: id.clone(),
                    prefix: ignore_key(detail.number),
                }];
                prs.push(closed_mark(&id, &detail));
                if let Some(old) = current.filter(|c| c.number != detail.number) {
                    prs.push(Row::Unmark {
                        thread: id.clone(),
                        prefix: watch_key(old.number),
                    });
                }
                inner.commit(
                    live,
                    Batch {
                        events: event.into_iter().collect(),
                        prs,
                        ..Batch::default()
                    },
                )?;
                Ok::<_, RpcError>(pr)
            })
            .await?;
        if pr.state.is_open() {
            self.git.prs.soon(thread);
        }
        Ok(pr)
    }

    /// Runs a `git.pr_*` command.
    pub(crate) async fn pr_command(&self, command: Command) -> crate::store::Outcome {
        match command {
            Command::GitPrLink { thread, pr } => {
                let selector = selector(&pr).ok_or_else(|| {
                    RpcError::bad_request(format!("“{pr}” is not a pull request number or URL"))
                })?;
                let target = self.git_target(&thread).await?;
                let detail = self
                    .git
                    .find_pr(&target.project, &target.dir, &target.common, selector)
                    .await?;
                self.pr_link(&thread, &detail).await?;
                Ok(Reply::Accepted)
            }
            Command::GitPrUnlink { thread } => {
                let held = self.git.prs.thread_lock(&thread);
                let _held = held.lock().await;
                self.with(move |inner, live| {
                    let found = inner
                        .store
                        .thread(&thread)
                        .map_err(internal)?
                        .ok_or_else(|| not_found(format!("thread {thread}")))?;
                    let Some(pr) = found.pr else {
                        return Ok(Reply::Accepted);
                    };
                    inner.commit(
                        live,
                        Batch {
                            events: vec![Event::ThreadPrUnlinked {
                                thread: thread.clone(),
                            }],
                            prs: vec![
                                Row::Mark {
                                    thread: thread.clone(),
                                    key: ignore_key(pr.number),
                                    at: now(),
                                },
                                Row::Unmark {
                                    thread,
                                    prefix: watch_key(pr.number),
                                },
                            ],
                            ..Batch::default()
                        },
                    )?;
                    Ok(Reply::Accepted)
                })
                .await
            }
            Command::GitPrWatch { thread, watch } => {
                let held = self.git.prs.thread_lock(&thread);
                let _held = held.lock().await;
                let id = thread.clone();
                self.with(move |inner, live| {
                    let found = inner
                        .store
                        .thread(&id)
                        .map_err(internal)?
                        .ok_or_else(|| not_found(format!("thread {id}")))?;
                    let Some(pr) = found.pr else {
                        return Err(RpcError::new(
                            ErrorCode::NotFound,
                            "No pull request is linked to this thread",
                        ));
                    };
                    if watch && super::autopilot::bound(&inner.store, &id)? {
                        return Err(RpcError::bad_request("Turn off Autopilot before starting Watch"));
                    }
                    if pr.watch == watch {
                        return Ok(());
                    }
                    let key = watch_key(pr.number);
                    let mut prs = vec![Row::Unmark {
                        thread: id.clone(),
                        prefix: key.clone(),
                    }];
                    if watch {
                        prs.push(Row::Mark {
                            thread: id.clone(),
                            key,
                            at: now(),
                        });
                    }
                    inner.commit(
                        live,
                        Batch {
                            events: vec![Event::ThreadPrUpdated {
                                thread: id,
                                pr: ThreadPr { watch, ..pr },
                            }],
                            prs,
                            ..Batch::default()
                        },
                    )?;
                    Ok(())
                })
                .await?;
                if watch {
                    self.git.prs.soon(&thread);
                }
                Ok(Reply::Accepted)
            }
            Command::GitPrRefresh { thread } => {
                self.pr_sync(&thread, true).await.map_err(forge_error)?;
                Ok(Reply::Accepted)
            }
            Command::GitPrResolve { project, pr } => self.pr_resolve(project, pr).await,
            _ => Err(RpcError::new(ErrorCode::Internal, "not a pull request command")),
        }
    }

    async fn pr_resolve(&self, project: ProjectId, pr: String) -> crate::store::Outcome {
        let selector = selector(&pr)
            .ok_or_else(|| RpcError::bad_request(format!("“{pr}” is not a pull request number or URL")))?;
        let found = self
            .read(move |store| store.project(&project))
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found("that project"))?;
        let dir = tokio::fs::canonicalize(&found.path)
            .await
            .map_err(|_| RpcError::new(ErrorCode::NotFound, format!("The folder {} is gone", found.path)))?;
        let detail = self.git.find_pr(&found.id, &dir, &dir, selector).await?;
        Ok(Reply::PullRequest { pr: detail.info() })
    }

    /// Reads `thread`'s pull request and records what changed, with any follow-up its watch owes.
    /// Returns whether the PR is still open.
    pub async fn pr_sync(&self, thread: &ThreadId, forced: bool) -> Result<bool, ForgeError> {
        match self.sync_link(thread, forced).await? {
            SyncResult::Missing => Err(ForgeError::Failed("The linked pull request is gone".into())),
            SyncResult::Linked { open, .. } => Ok(open),
            SyncResult::Done => Ok(false),
        }
    }

    async fn sync_link(&self, thread: &ThreadId, forced: bool) -> Result<SyncResult, ForgeError> {
        let held = self.git.prs.thread_lock(thread);
        let _held = held.lock().await;
        let Ok(found) = self.load_thread(thread).await else {
            return Ok(SyncResult::Done);
        };
        let Some(current) = found.pr.clone() else {
            return Ok(SyncResult::Done);
        };
        if !forced && current.state == PrState::Merged {
            return Ok(SyncResult::Done);
        }
        let target = self
            .git_target(thread)
            .await
            .map_err(|e| ForgeError::Failed(e.message))?;
        self.git
            .prs
            .reads
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (me, detail) = self
            .git
            .read_pr(
                &target.project,
                &target.dir,
                &target.common,
                PullSelector::Number(current.number),
                forced,
            )
            .await?;
        let Some(detail) = detail else {
            return Ok(SyncResult::Missing);
        };
        let timing = self.git.prs.timing();
        let active = detail
            .checks
            .iter()
            .any(|check| check.outcome == Outcome::Pending)
            || now().saturating_sub(detail.updated_at.unwrap_or(found.updated_at))
                < i64::try_from(timing.idle_after.as_millis()).unwrap_or(i64::MAX);
        let (id, number) = (thread.clone(), current.number);
        // Thread extras (U4)
        let keep_merged = !self
            .settings
            .settle_on_merge()
            .unwrap_or(!self.options.keep_merged);
        let result = self
            .with(move |inner, live| -> Result<SyncResult, RpcError> {
                // Re-read under the store lock: a delete may have come in meanwhile.
                let Some(now_thread) = inner.store.thread(&id).map_err(internal)? else {
                    return Ok(SyncResult::Done);
                };
                let Some(current) = now_thread.pr.filter(|p| p.number == number) else {
                    return Ok(SyncResult::Done);
                };
                let ended = !detail.state.is_open();
                // Thread extras (U4): settle on merge, once, as it merges, if it's on the shelf
                // nobody chose and nothing of it runs. A watched one is left for its agent, which
                // hears about the merge (and that wakes the thread); it settles once idle.
                let settles = !keep_merged
                    && !current.watch
                    && current.state.is_open()
                    && detail.state == PrState::Merged
                    && now_thread.sidebar.shelf == ftll_protocol::Shelf::Active
                    && !now_thread.status.is_running()
                    && !inner.active.contains_key(&id);
                let mut pr = detail.thread_pr(current.watch && !ended);
                pr.watch = current.watch && !ended;
                let mut rows = Vec::new();
                if current.state != pr.state {
                    rows.push(closed_mark(&id, &detail));
                }
                let mut lines = Vec::new();
                if current.watch {
                    let since = match inner.store.pr_mark(&id, &watch_key(number)).map_err(internal)? {
                        Some(at) => at,
                        None => {
                            rows.push(Row::Mark {
                                thread: id.clone(),
                                key: watch_key(number),
                                at: now(),
                            });
                            now()
                        }
                    };
                    let seen: HashSet<String> = inner
                        .store
                        .pr_marks(&id, &seen_prefix(number))
                        .map_err(internal)?
                        .into_iter()
                        .collect();
                    let found = report(&detail, &seen, since, me.as_deref());
                    lines = found.lines;
                    rows.extend(found.marks.into_iter().map(|key| Row::Mark {
                        thread: id.clone(),
                        key,
                        at: now(),
                    }));
                    if ended {
                        let how = if detail.state == PrState::Merged {
                            "merged"
                        } else {
                            "closed"
                        };
                        lines.push(format!("- It was {how}, so FTLL stopped watching it."));
                        rows.push(Row::Unmark {
                            thread: id.clone(),
                            prefix: watch_key(number),
                        });
                    }
                }
                if !lines.is_empty() {
                    rows.push(Row::Wake {
                        id: uuid::Uuid::new_v4().simple().to_string(),
                        thread: id.clone(),
                        text: wake_text(&pr, &lines),
                        at: now(),
                    });
                }
                let mut events = if pr == current {
                    Vec::new()
                } else {
                    vec![Event::ThreadPrUpdated {
                        thread: id.clone(),
                        pr: pr.clone(),
                    }]
                };
                // Thread extras (U4)
                if settles {
                    events.push(Event::ThreadPlaced {
                        thread: id.clone(),
                        place: ftll_protocol::Placement {
                            shelf: ftll_protocol::Shelf::Settled,
                            rank: None,
                        },
                    });
                }
                if !events.is_empty() || !rows.is_empty() {
                    inner.commit(
                        live,
                        Batch {
                            events,
                            prs: rows,
                            ..Batch::default()
                        },
                    )?;
                }
                Ok(if pr.state == PrState::Merged {
                    SyncResult::Done
                } else {
                    SyncResult::Linked {
                        open: pr.state.is_open(),
                        active,
                    }
                })
            })
            .await
            .map_err(|e| ForgeError::Failed(e.message))?;
        Ok(result)
    }

    /// Sends the follow-ups owed to agents that are free now.
    pub async fn pr_deliver(self: &Arc<Self>) {
        let Ok(wakes) = self.read(|store| store.pr_wakes()).await else {
            return;
        };
        for wake in wakes {
            let thread = wake.thread.clone();
            let _lock = self.git.prs.thread_lock(&thread).lock_owned().await;
            let id = wake.id.clone();
            let attempt = wake.attempt;
            let deliver = self
                .with(move |inner, _| {
                    !inner.active.contains_key(&thread)
                        && inner.store.pr_wake_current(&id, attempt).unwrap_or(false)
                        && !super::autopilot::bound(&inner.store, &thread).unwrap_or(true)
                })
                .await;
            if !deliver {
                continue;
            }
            // The pending row fences Bind until Done. Release the PR lock before
            // taking the composer gate, which an automated turn may already hold.
            drop(_lock);
            let request = RequestId(format!("prwake-{}-{}", wake.id, wake.attempt));
            let sent = self
                .handle(
                    request,
                    Command::MessageSend {
                        thread: wake.thread.clone(),
                        text: wake.text.clone(),
                        attachments: Default::default(),
                        delivery: Default::default(),
                    },
                )
                .await;
            let row = match sent {
                Ok(_) => Some(Row::Done { id: wake.id.clone() }),
                // Busy after all: the next try goes under a new request id.
                Err(error) if error.code == ErrorCode::Conflict => Some(Row::Retry { id: wake.id.clone() }),
                // Worth trying again as it is.
                Err(error) if error.code == ErrorCode::Internal => None,
                Err(error) => {
                    tracing::warn!(thread = %wake.thread, %error, "a pull request follow-up can't be delivered");
                    Some(Row::Done { id: wake.id.clone() })
                }
            };
            if let Some(row) = row {
                let _ = self
                    .with(move |inner, live| {
                        inner.commit(
                            live,
                            Batch {
                                prs: vec![row],
                                ..Batch::default()
                            },
                        )
                    })
                    .await;
            }
        }
    }

    /// Links an open pull request whose head is a recently active thread's branch.
    async fn pr_discover(&self, within: Duration) -> Result<(), ForgeError> {
        let since = now() - i64::try_from(within.as_millis()).unwrap_or(i64::MAX);
        let threads = self
            .read(move |store| store.threads_without_prs(since))
            .await
            .unwrap_or_default();
        let mut reads = stream::iter(threads.into_iter().take(20))
            .map(|thread| self.discover_thread(thread))
            .buffer_unordered(5);
        while let Some(result) = reads.next().await {
            result?;
        }
        Ok(())
    }

    async fn discover_thread(&self, thread: Thread) -> Result<(), ForgeError> {
        let Ok(target) = self.git_target(&thread.id).await else {
            return Ok(());
        };
        let status = ops::status(&target.dir, target.worktree).await;
        let Some(branch) = status.branch.clone() else {
            return Ok(());
        };
        let head = match (&status.upstream, &status.remote) {
            (Some(up), Some(remote)) => up
                .strip_prefix(&format!("{remote}/"))
                .unwrap_or(&branch)
                .to_owned(),
            _ => return Ok(()),
        };
        let base = status.base.as_deref().map(|b| b.rsplit('/').next().unwrap_or(b));
        if base == Some(head.as_str()) {
            return Ok(());
        }
        self.git
            .prs
            .reads
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (_, detail) = self
            .git
            .read_pr(
                &target.project,
                &target.dir,
                &target.common,
                PullSelector::Branch(head.clone()),
                false,
            )
            .await?;
        let Some(detail) = detail else {
            return Ok(());
        };
        if !detail.state.is_open() || detail.head != head {
            return Ok(());
        }
        let _ = self.link_detail(&thread.id, &detail, true).await;
        Ok(())
    }

    /// One pass: deliver follow-ups, read the pull requests that are due, and now and then look
    /// for new ones. Returns how many reads it made.
    pub async fn pr_pass(self: &Arc<Self>) -> usize {
        self.pr_deliver().await;
        let prs = &self.git.prs;
        let timing = prs.timing();
        let started = Instant::now();
        if lock(&prs.paused_until).is_some_and(|until| until > started) {
            return 0;
        }
        let threads = self
            .read(|store| store.threads_with_live_prs(now() - 24 * 60 * 60 * 1000))
            .await
            .unwrap_or_default();
        let open: HashSet<ThreadId> = threads.iter().map(|t| t.id.clone()).collect();
        let mut due: Vec<(Instant, Thread)> = {
            let mut table = lock(&prs.due);
            table.retain(|id, _| open.contains(id));
            threads
                .into_iter()
                .map(|t| {
                    let at = table
                        .entry(t.id.clone())
                        .or_insert(Due {
                            at: started,
                            failures: 0,
                        })
                        .at;
                    (at, t)
                })
                .filter(|(at, _)| *at <= started)
                .collect()
        };
        due.sort_by_key(|(at, _)| *at);
        let mut reads = 0;
        let mut pending = stream::iter(due.into_iter().take(timing.reads_per_tick))
            .map(|(at, thread)| async move {
                let result = self.sync_link(&thread.id, false).await;
                (at, thread.id, result)
            })
            .buffer_unordered(25);
        while let Some((at, id, result)) = pending.next().await {
            reads += 1;
            let mut table = lock(&prs.due);
            // A concurrent relink or Watch has already requested an earlier read.
            let Some(due) = table.get_mut(&id).filter(|due| due.at == at) else {
                continue;
            };
            let wait = match result {
                Ok(SyncResult::Done) => {
                    table.remove(&id);
                    continue;
                }
                Ok(result) => {
                    due.failures = 0;
                    match result {
                        SyncResult::Linked {
                            active: true,
                            open: true,
                        } => timing.open,
                        SyncResult::Missing => timing.discover,
                        _ => timing.idle,
                    }
                }
                // The shared gateway owns Retry-After and the credential's quota.
                // A managed PR must not pause unrelated forges on this satellite.
                Err(ForgeError::GatewayLimited) => timing.open,
                Err(ForgeError::RateLimited) => {
                    *lock(&prs.paused_until) = Some(Instant::now() + timing.rate_pause);
                    tracing::warn!("forge rate limit reached, pausing pull request reads");
                    timing.rate_pause
                }
                Err(error) => {
                    let wait = timing
                        .open
                        .saturating_mul(1u32 << due.failures.min(16))
                        .min(timing.backoff_max);
                    due.failures = due.failures.saturating_add(1);
                    tracing::debug!(thread = %id, %error, ?wait, "a pull request read failed");
                    wait
                }
            };
            due.at = Instant::now() + wait;
        }
        let discover = {
            let mut last = lock(&prs.discovered_at);
            let due = last.is_none_or(|at| at.elapsed() >= timing.discover);
            if due {
                *last = Some(Instant::now());
            }
            due
        };
        if discover
            && !prs.paused()
            && let Err(ForgeError::RateLimited) = self.pr_discover(timing.discover_within).await
        {
            *lock(&prs.paused_until) = Some(Instant::now() + timing.rate_pause);
        }
        // A follow-up a read just recorded goes out now if the agent is free.
        if reads > 0 {
            self.pr_deliver().await;
        }
        reads
    }

    /// Keeps pull requests in sync for as long as the satellite runs.
    pub async fn keep_prs(self: Arc<Self>) {
        loop {
            self.pr_pass().await;
            let tick = self.git.prs.timing().tick;
            tokio::select! {
                () = tokio::time::sleep(tick) => {}
                () = self.git.prs.kick.notified() => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::forge::Check;
    use super::*;

    fn detail() -> Detail {
        Detail {
            number: 7,
            url: "https://github.com/o/r/pull/7".into(),
            head_oid: Some("abcdef123".into()),
            checks: vec![
                Check {
                    summary: None,
                    started: None,
                    completed: None,
                    name: "test".into(),
                    outcome: Outcome::Failed,
                    url: Some("https://ci/1".into()),
                },
                Check {
                    summary: None,
                    started: None,
                    completed: None,
                    name: "lint".into(),
                    outcome: Outcome::Passed,
                    url: None,
                },
            ],
            remarks: vec![
                Remark {
                    id: "old".into(),
                    author: Some("ana".into()),
                    body: "before the watch".into(),
                    review: None,
                    at: 5,
                    url: None,
                },
                Remark {
                    id: "mine".into(),
                    author: Some("me".into()),
                    body: "my own".into(),
                    review: None,
                    at: 20,
                    url: None,
                },
                Remark {
                    id: "r1".into(),
                    author: Some("bo".into()),
                    body: "Rename   this\nplease".into(),
                    review: Some("changes_requested".into()),
                    at: 30,
                    url: None,
                },
            ],
            ..Detail::default()
        }
    }

    #[test]
    fn a_report_tells_new_failures_and_remarks_since_the_watch_not_by_me() {
        let found = report(&detail(), &HashSet::new(), 10, Some("me"));
        assert_eq!(
            found.lines,
            [
                "- Checks failed on abcdef1:",
                "  - test https://ci/1",
                "- 1 new comment:",
                "  - bo: \"Rename this please\" (changes requested)",
            ]
        );
        assert_eq!(
            found.marks,
            ["seen:7:check:test|https://ci/1", "seen:7:remark:r1"]
        );
        // Told once: with the marks, nothing is new.
        let seen: HashSet<String> = found.marks.into_iter().collect();
        assert_eq!(report(&detail(), &seen, 10, Some("me")), Report::default());
    }

    #[test]
    fn a_rerun_of_a_failed_check_is_new() {
        let first = report(&detail(), &HashSet::new(), 100, None);
        let seen: HashSet<String> = first.marks.into_iter().collect();
        let mut rerun = detail();
        rerun.checks[0].url = Some("https://ci/2".into());
        let again = report(&rerun, &seen, 100, None);
        assert_eq!(again.marks, ["seen:7:check:test|https://ci/2"]);
    }

    #[test]
    fn the_follow_up_names_the_pull_request() {
        let pr = detail().thread_pr(true);
        let text = wake_text(&pr, &["- Checks failed:".into()]);
        assert!(text.starts_with("Update on pull request #7 (https://github.com/o/r/pull/7)"));
        assert!(!text.contains('—'));
    }
}
