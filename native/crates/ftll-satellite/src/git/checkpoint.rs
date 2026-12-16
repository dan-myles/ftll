//! Checkpoints: a git tree of a thread's workspace when the thread is made and as each of its
//! turns ends, so a turn's diff is the tree before it against the tree after it.
//!
//! A capture stages the whole workspace, untracked files included and ignored files not, into a
//! temporary copy of the index and writes that as a tree. The real index, HEAD and the files are
//! never touched, so it is safe beside an agent or a user using git. Each tree is kept from
//! garbage collection by a ref, `refs/ftll/checkpoints/<thread>/<seq>`.
//!
//! Captures follow the event log: `thread.created` takes the first, `run.started` takes one if
//! the thread has none yet (threads from before checkpoints), and `run.finished` takes the
//! turn's own. Captures of one thread run in log order, one at a time; different threads'
//! run side by side. Known limit: a turn that starts while the previous one's capture is still
//! running (a capture takes well under a second on most repositories) can have its first edits
//! counted in the previous turn.

use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ftll_backend::Backend;
use ftll_protocol::{ErrorCode, Event, EventRecord, RpcError, RunId, Seq, ThreadId};
use rusqlite::params;
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use super::git_error;
use super::group::Set;
use super::run::{self, git};
use crate::orchestrator::{Orchestrator, internal};

/// Stages the workspace at `dir` into a temporary index and returns the tree it makes.
pub async fn capture(dir: &Path) -> Result<String, RpcError> {
    let index = git(
        dir,
        ["rev-parse", "--path-format=absolute", "--git-path", "index"],
    )
    .output()
    .await
    .map_err(git_error)?;
    let index = PathBuf::from(index.trim_end_matches('\n'));
    let temp = tokio::task::spawn_blocking(move || Temp::copy_index(&index))
        .await
        .map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string()))?
        .map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string()))?;
    let env = temp.0.to_string_lossy().into_owned();
    let staged = async {
        git(dir, ["add", "--all", "--", "."])
            .env("GIT_INDEX_FILE", env.clone())
            .deadline(run::WRITE)
            .output()
            .await
            .map_err(git_error)?;
        git(dir, ["write-tree"])
            .env("GIT_INDEX_FILE", env.clone())
            .deadline(run::WRITE)
            .output()
            .await
            .map_err(git_error)
    }
    .await;
    temp.remove().await;
    Ok(staged?.trim().to_owned())
}

/// A temporary index, removed once a capture is done (or, if it is dropped mid-way, soon after).
struct Temp(PathBuf);

impl Temp {
    // Git rechecks same-size edits with timestamps as recent as the index ("racy Git").
    // A new timestamp on the copy makes those entries look safe to skip. Take both the
    // bytes and the timestamp from one open file in case Git replaces the index.
    fn copy_index(index: &Path) -> io::Result<Self> {
        let path = PathBuf::from(format!(
            "{}.ftll-{}",
            index.display(),
            uuid::Uuid::new_v4().simple()
        ));
        let mut source = match File::open(index) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self(path)),
            Err(e) => return Err(e),
        };
        let metadata = source.metadata()?;
        let mut copy = File::create_new(&path)?;
        let temp = Self(path);
        copy.set_permissions(metadata.permissions())?;
        io::copy(&mut source, &mut copy)?;
        copy.set_modified(metadata.modified()?)?;
        Ok(temp)
    }

    async fn remove(mut self) {
        let path = std::mem::take(&mut self.0);
        let _ = tokio::fs::remove_file(&path).await;
        let _ = tokio::fs::remove_file(format!("{}.lock", path.display())).await;
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        if self.0.as_os_str().is_empty() {
            return;
        }
        let path = std::mem::take(&mut self.0);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let _ = tokio::fs::remove_file(&path).await;
            });
        }
    }
}

/// One checkpoint row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    pub seq: u64,
    pub run: Option<RunId>,
    pub tree: String,
}

/// What a capture is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// The thread was made.
    Made,
    /// A run started: a first checkpoint only if the thread has none.
    Start,
    /// A run ended.
    End,
}

pub(crate) fn checkpoints(
    store: &crate::store::Store,
    thread: &ThreadId,
) -> crate::store::Result<Vec<Checkpoint>> {
    let mut statement = store
        .conn()
        .prepare("SELECT seq, run, tree FROM git_checkpoints WHERE thread = ?1 ORDER BY seq")?;
    let rows = statement.query_map([thread.as_str()], |row| {
        Ok(Checkpoint {
            seq: row.get::<_, i64>(0)? as u64,
            run: row.get::<_, Option<String>>(1)?.map(RunId),
            tree: row.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

impl<B: Backend> Orchestrator<B> {
    /// Takes checkpoints as the log says threads are made and turns end, until the log closes.
    /// Also refreshes a workspace's status when a turn in it ends.
    ///
    /// Subscribes to the log when called, before the caller spawns the returned future: a thread
    /// made before the task first runs (on a loaded machine, say) still gets its checkpoint.
    pub fn keep_checkpoints(self: Arc<Self>) -> impl std::future::Future<Output = ()> {
        let live = self.live();
        self.keep_checkpoints_from(live)
    }

    async fn keep_checkpoints_from(self: Arc<Self>, mut live: broadcast::Receiver<EventRecord>) {
        // Where a catch-up after lagging starts if no record has come yet: anything later than
        // this either arrived live or is read back.
        let floor = self.read(|store| store.last_seq()).await.unwrap_or_default();
        let mut cursor: Option<Seq> = None;
        let mut chains: HashMap<ThreadId, JoinHandle<()>> = HashMap::new();
        loop {
            let records: Vec<EventRecord> = match live.recv().await {
                Ok(record) => vec![record],
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let after = cursor.unwrap_or(floor);
                    match self.read(move |store| store.events_after(after, None)).await {
                        Ok(records) => records,
                        Err(error) => {
                            tracing::error!(%error, "checkpoints could not catch up with the log");
                            continue;
                        }
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return,
            };
            for record in records {
                if cursor.is_some_and(|cursor| record.seq <= cursor) {
                    continue;
                }
                cursor = Some(record.seq);
                let (thread, run, why) = match record.event {
                    Event::ThreadCreated { thread } => (thread.id, None, Why::Made),
                    Event::RunStarted { run } if !super::autopilot::automated(&run.id) => {
                        (run.thread, None, Why::Start)
                    }
                    Event::RunFinished { thread, run, .. } if !super::autopilot::automated(&run) => {
                        (thread, Some(run), Why::End)
                    }
                    _ => continue,
                };
                chains.retain(|_, job| !job.is_finished());
                let before = chains.remove(&thread);
                let this = self.clone();
                let seq = record.seq;
                let key = thread.clone();
                let job = tokio::spawn(async move {
                    if let Some(before) = before {
                        let _ = before.await;
                    }
                    if let Err(error) = this.checkpoint(&thread, seq, run, why).await {
                        tracing::debug!(%thread, %error, "no checkpoint");
                    }
                });
                chains.insert(key, job);
            }
        }
    }

    async fn checkpoint(
        &self,
        thread: &ThreadId,
        seq: Seq,
        run: Option<RunId>,
        why: Why,
    ) -> Result<(), RpcError> {
        let set = self.git_set(thread).await?;
        if why == Why::End {
            set.refresh(&self.git);
        }
        if why == Why::Start {
            let id = thread.clone();
            let have = self
                .read(move |store| checkpoints(store, &id))
                .await
                .map_err(internal)?;
            if !have.is_empty() {
                return Ok(());
            }
        }
        let _held = set.lock(&self.git).await;
        let tree = set.capture().await?;
        let name = format!("refs/ftll/checkpoints/{}/{}", ref_safe(thread.as_str()), seq.0);
        set.pin(name.as_str(), tree.as_str()).await?;
        let id = thread.clone();
        self.with(move |inner, _| {
            inner.store.conn().execute(
                "INSERT OR IGNORE INTO git_checkpoints (thread, seq, run, tree)
                 SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM threads WHERE id = ?1)",
                params![id.as_str(), seq.0 as i64, run.as_ref().map(|r| r.0.clone()), tree],
            )
        })
        .await
        .map_err(|e| internal(e.into()))?;
        Ok(())
    }
}

/// A thread id as a ref name component: ids are generated, but never trust one into a ref.
fn ref_safe(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The trees a turn's diff compares: the checkpoint before it, and its own (with `true`) or, while
/// it runs, the workspace now (with `false`).
pub(crate) async fn turn<B: Backend>(
    orchestrator: &Orchestrator<B>,
    set: &Set,
    run: &RunId,
) -> Result<(String, (String, bool)), RpcError> {
    let thread = set.members[0].thread.clone();
    let wanted = run.clone();
    let (rows, status, last) = orchestrator
        .read(move |store| -> crate::store::Result<_> {
            let rows = checkpoints(store, &thread)?;
            let status: Option<String> = store
                .conn()
                .query_row(
                    "SELECT status FROM runs WHERE id = ?1 AND thread = ?2",
                    [wanted.as_str(), thread.as_str()],
                    |row| row.get(0),
                )
                .ok();
            let last = store.last_run(&thread)?;
            Ok((rows, status, last))
        })
        .await
        .map_err(internal)?;
    let Some(status) = status else {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!("No turn {run} in this thread"),
        ));
    };
    let running = status == "running";
    let none_before = || {
        RpcError::new(
            ErrorCode::NotFound,
            "FTLL has no checkpoint from before this turn",
        )
    };
    if let Some(at) = rows.iter().position(|c| c.run.as_ref() == Some(run)) {
        let before = at
            .checked_sub(1)
            .map(|i| rows[i].tree.clone())
            .ok_or_else(none_before)?;
        return Ok((before, (rows[at].tree.clone(), true)));
    }
    // Running, or just ended with its checkpoint still being taken: the workspace now is the turn
    // so far. Not for an older turn, whose "now" would hold later turns too.
    if running || last.as_ref() == Some(run) {
        let before = rows.last().map(|c| c.tree.clone()).ok_or_else(none_before)?;
        let now = set.capture().await?;
        return Ok((before, (now, false)));
    }
    Err(RpcError::new(
        ErrorCode::NotFound,
        "FTLL has no checkpoint for the end of this turn",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ref_names_keep_only_safe_characters() {
        assert_eq!(ref_safe("thr_01ABC-x"), "thr_01ABC-x");
        assert_eq!(ref_safe("../../HEAD"), "______HEAD");
    }
}
