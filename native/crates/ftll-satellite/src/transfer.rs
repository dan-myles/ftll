//! Thread transfer (H9): this machine's side of moving a thread (`docs/COMMANDER.md` §2.4).
//!
//! The commander sends each step as a command under a request id derived from the move's id, so
//! the receipt of a step that ran answers it again; each step is also safe to run twice.
//!
//! - **Freeze** (source): under the thread's composer gate, refuses while a run goes (or stops it
//!   first, when asked), while messages wait in its queue, and while a delivery is unconfirmed;
//!   then records the thread as moving (`transfer_out`). From then on every command that would
//!   change the thread is refused, and a message is refused where it would be admitted, under the
//!   same gate, so nothing new reaches the agent here.
//! - **Export** (source): the manifest (thread, runs, transcript, message ids, attachment bytes,
//!   the harness's session export) and a git bundle of the thread's commit with its uncommitted
//!   work as a commit on a hidden ref (`refs/ftll/transfer/<move>/edits`), never on a branch. The
//!   bundle leaves out what `origin`'s default branch has, when it has a merge base with it; the
//!   destination fetches `origin` if it lacks that. Both go into this machine's blob store and
//!   the reply names them.
//! - **Import** (destination): a worktree on the thread's branch (or a free name like it) from the
//!   bundle, the uncommitted work restored to its files (`git restore --source`, unstaged), then
//!   [`ftll_protocol::Event::ThreadImported`] under the same id, its message ids and attachment
//!   bytes, and its session: the exported one, or a fresh one with a brief of the conversation
//!   ([`brief`]). The thread, its session, its attachment rows and the `transfer_in` row commit
//!   together; a retry finds the worktree it made (recorded in the repository's config before
//!   `git worktree add`) and the import it finished.
//! - **Release** (source, after the switch): removes the thread's worktree (its uncommitted work
//!   is on the hidden ref, which stays) and deletes the thread here, its session included.
//! - **Thaw** (source) and **Abandon** (destination) roll a failed move back. A move's import and
//!   abandon take turns here: an abandon waits for an import still running, then drops its copy,
//!   and an import that arrives after its abandon is refused.

mod group;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use base64::Engine;
use ftll_backend::{Backend, ImportSession};
use ftll_protocol::composer::Usage;
use ftll_protocol::git::Workspace;
use ftll_protocol::lane::{BlobId, MAX_BLOB};
use ftll_protocol::transfer::{Carried, Command, MAX_BRIEF, Reply as TransferReply};
use ftll_protocol::{
    Command as MachineCommand, ErrorCode, Event, MachineId, Project, ProjectTrust, Reply, RequestId,
    RpcError, Run, Thread, ThreadId, ThreadStatus, TurnItem, TurnItemBody, TurnItemId,
};
use ftll_store::Subject;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::git::run::{self, git};
use crate::git::{git_error, workspace};
use crate::orchestrator::{Orchestrator, backend_error, internal};
use crate::store::{Batch, Outcome};

/// The satellite's transfer tables.
pub const TRANSFER: Subject = Subject {
    name: "transfer",
    steps: &[
        // 1: threads frozen for a move away (with what their export gave), and moves that landed
        // here (how their session came). `IF NOT EXISTS`: safe to run again over tables
        // already there, as a database rebuilt to a version from before subjects has.
        "
    CREATE TABLE IF NOT EXISTS transfer_out (
        thread TEXT PRIMARY KEY,
        transfer TEXT NOT NULL,
        to_machine TEXT NOT NULL,
        exported TEXT
    );
    CREATE TABLE IF NOT EXISTS transfer_in (
        transfer TEXT PRIMARY KEY,
        thread TEXT NOT NULL,
        carried TEXT NOT NULL,
        note TEXT
    );
    ",
    ],
    legacy: &[],
};

/// The manifest's format.
const VERSION: u32 = 1;
/// How long a Stop for a move may take to end the run.
const STOP_WAIT: Duration = Duration::from_secs(60);
/// The most of one message a brief keeps.
const BRIEF_MESSAGE: usize = 4 * 1024;

fn conflict(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::Conflict, message)
}

fn io(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

fn sql(error: rusqlite::Error) -> RpcError {
    internal(error.into())
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A move's id goes into ref names and config keys, so it is checked first.
fn check_id(transfer: &str) -> Result<(), RpcError> {
    let ok = !transfer.is_empty()
        && transfer.len() <= 64
        && transfer
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if ok {
        Ok(())
    } else {
        Err(RpcError::bad_request(format!("“{transfer}” is not a move id")))
    }
}

fn hidden(transfer: &str, what: &str) -> String {
    format!("refs/ftll/transfer/{transfer}/{what}")
}

/// What this machine knows about moves: the threads frozen for one, and where its blobs go.
#[derive(Default)]
pub struct Transfers {
    frozen: Mutex<HashMap<ThreadId, (String, MachineId)>>,
    blobs: OnceLock<PathBuf>,
    // Threads across machines (A2)
    /// One turn per move arriving here, which its import and its abandon take: an abandon waits
    /// for an import still running (the construct gave up on it), then drops what it made.
    turns: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Moves abandoned here since this process started. An import that comes after its abandon
    /// (a request still in flight when the construct rolled back) is refused, not committed as a
    /// copy no one would drop. A restart ends every request in flight, so memory is enough. One
    /// short id per rolled back move.
    abandoned: Mutex<HashSet<String>>,
}

impl Transfers {
    /// The threads frozen in `store`.
    pub(crate) fn load(store: &ftll_store::Store) -> ftll_store::Result<Self> {
        let mut statement = store
            .conn()
            .prepare("SELECT thread, transfer, to_machine FROM transfer_out")?;
        let rows = statement.query_map([], |row| {
            Ok((
                ThreadId(row.get(0)?),
                (row.get::<_, String>(1)?, MachineId(row.get(2)?)),
            ))
        })?;
        let frozen = rows.collect::<rusqlite::Result<_>>()?;
        Ok(Self {
            frozen: Mutex::new(frozen),
            ..Self::default()
        })
    }

    /// Keeps transfer blobs in `dir`, the satellite's blob store.
    pub fn set_blobs(&self, dir: PathBuf) {
        let _ = self.blobs.set(dir);
    }

    fn blobs(&self) -> Result<&Path, RpcError> {
        self.blobs.get().map(PathBuf::as_path).ok_or_else(|| {
            RpcError::new(
                ErrorCode::Unsupported,
                "This machine keeps no blobs, so threads can't move here or away.",
            )
        })
    }

    fn turn(&self, transfer: &str) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.turns).entry(transfer.to_owned()).or_default().clone()
    }

    fn frozen_for(&self, thread: &ThreadId) -> Option<(String, MachineId)> {
        lock(&self.frozen).get(thread).cloned()
    }

    /// Refuses work for a thread that is moving away.
    pub(crate) fn refuse(&self, thread: &ThreadId) -> Result<(), RpcError> {
        match lock(&self.frozen).get(thread) {
            Some((_, to)) => Err(conflict(format!(
                "This thread is moving to {to}. It takes new work once it's there."
            ))),
            None => Ok(()),
        }
    }
}

/// The thread a command would change, when it changes one: reads pass while a thread moves.
pub(crate) fn changes(command: &MachineCommand) -> Option<&ThreadId> {
    use ftll_protocol::placement::Target;
    if matches!(
        command,
        MachineCommand::AttachmentRead { .. } | MachineCommand::ThreadLogins { .. }
    ) || crate::git::is_read(command)
        || crate::files::is_read(command)
        || matches!(command, MachineCommand::Repo(repo) if repo.is_read())
    {
        return None;
    }
    match command.target() {
        Target::Thread(thread) => Some(thread),
        _ => None,
    }
}

/// An attachment's bytes, as a message keeps them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Attached {
    item: TurnItemId,
    position: u32,
    name: String,
    mime: String,
    /// Base64.
    data: String,
}

/// Where the thread's commit and uncommitted work are in the bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Git {
    /// It worked in a worktree of its own, not its project's folder.
    worktree: bool,
    /// Its branch, when it was on one.
    branch: Option<String>,
    head: String,
    /// The commit holding its uncommitted work, on top of `head`.
    edits: Option<String>,
    /// A commit the bundle leaves out, which the destination needs: where `head` meets `origin`.
    prerequisite: Option<String>,
}

/// Everything a thread takes along but its files.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Manifest {
    version: u32,
    transfer: String,
    thread: Thread,
    runs: Vec<Run>,
    items: Vec<TurnItem>,
    session_from: Option<u64>,
    usage: Option<Usage>,
    /// The harness that wrote `session`.
    backend: String,
    /// The harness's session export, base64.
    session: Option<String>,
    /// Why there is none, when there isn't.
    session_note: Option<String>,
    /// Each user message's id in the session.
    messages: Vec<(TurnItemId, String)>,
    attachments: Vec<Attached>,
    git: Option<Git>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    group: Option<group::Group>,
}

/// What an import writes beside its events, in the same transaction.
#[derive(Debug, Clone)]
pub struct Landing {
    transfer: String,
    thread: ThreadId,
    carried: String,
    note: Option<String>,
    attachments: Vec<Attached>,
    history: Vec<(Option<ftll_protocol::RunId>, String)>,
}

/// Writes `landing`'s rows; called by [`crate::store::Store::append`] in the batch's transaction.
pub(crate) fn land(tx: &rusqlite::Transaction<'_>, landing: &Landing) -> crate::store::Result<()> {
    let engine = base64::engine::general_purpose::STANDARD;
    // Negative sequence numbers sort imported history before every local event,
    // even if this machine has a shorter log than the source.
    for (i, (run, tree)) in landing.history.iter().enumerate() {
        tx.execute(
            "INSERT INTO git_checkpoints(thread,seq,run,tree) VALUES (?1,?2,?3,?4)",
            params![
                landing.thread.as_str(),
                i as i64 - landing.history.len() as i64,
                run.as_ref().map(|r| r.as_str()),
                tree
            ],
        )?;
    }
    for attached in &landing.attachments {
        let data = engine
            .decode(&attached.data)
            .map_err(|e| crate::store::StoreError::Invalid(format!("an attachment's bytes: {e}")))?;
        tx.execute(
            "INSERT OR REPLACE INTO attachment_blobs (owner, position, name, mime, data)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                format!("item:{}", attached.item),
                attached.position,
                attached.name,
                attached.mime,
                data
            ],
        )?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO transfer_in (transfer, thread, carried, note) VALUES (?1, ?2, ?3, ?4)",
        params![
            landing.transfer,
            landing.thread.as_str(),
            landing.carried,
            landing.note
        ],
    )?;
    Ok(())
}

fn carried_text(carried: Carried) -> &'static str {
    match carried {
        Carried::Session => "session",
        Carried::Brief => "brief",
    }
}

fn carried_from(text: &str) -> Carried {
    if text == "session" {
        Carried::Session
    } else {
        Carried::Brief
    }
}

/// A brief of the conversation for an agent that starts fresh: who said what, newest kept when
/// it is long, within [`MAX_BRIEF`].
pub fn brief(thread: &Thread, items: &[TurnItem]) -> String {
    let cut = |text: &str| -> String {
        if text.len() <= BRIEF_MESSAGE {
            return text.trim().to_owned();
        }
        let mut end = BRIEF_MESSAGE;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        format!("{} …", text[..end].trim())
    };
    let mut lines: Vec<String> = Vec::new();
    for item in items {
        let line = match &item.body {
            TurnItemBody::UserMessage { text, .. } if !text.trim().is_empty() => {
                format!("User: {}", cut(text))
            }
            TurnItemBody::AssistantMessage { text, .. } if !text.trim().is_empty() => {
                format!("You: {}", cut(text))
            }
            TurnItemBody::CommandExecution { command, .. } => format!("(you ran `{}`)", cut(command)),
            TurnItemBody::FileChange { path, .. } => format!("(you changed {path})"),
            TurnItemBody::Tool { name, .. } => format!("(you used {name})"),
            _ => continue,
        };
        lines.push(line);
    }
    let head = format!("Thread: {}\n", thread.title);
    let mut budget = MAX_BRIEF.saturating_sub(head.len() + 64);
    let mut kept = Vec::new();
    for line in lines.iter().rev() {
        if line.len() + 2 > budget {
            break;
        }
        budget -= line.len() + 2;
        kept.push(line.as_str());
    }
    kept.reverse();
    let left_out = lines.len() - kept.len();
    let mut out = head;
    if left_out > 0 {
        out.push_str(&format!("({left_out} earlier turns left out)\n"));
    }
    out.push('\n');
    out.push_str(&kept.join("\n\n"));
    out
}

/// Stores the file at `path` as a blob in `dir`, moving it there.
async fn store_file(dir: &Path, path: PathBuf) -> Result<(BlobId, u64), RpcError> {
    let dir = dir.to_owned();
    tokio::task::spawn_blocking(move || -> std::io::Result<(BlobId, u64)> {
        use std::io::Read;
        let mut file = std::fs::File::open(&path)?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0u8; 256 * 1024];
        let mut size = 0u64;
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            size += read as u64;
            hasher.update(&buffer[..read]);
        }
        let hex: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
        let blob = BlobId::parse(&hex).expect("a sha-256 digest");
        std::fs::rename(&path, dir.join(blob.as_str()))?;
        Ok((blob, size))
    })
    .await
    .map_err(io)?
    .map_err(io)
}

/// Stores `bytes` as a blob in `dir`.
async fn store_bytes(dir: &Path, bytes: Vec<u8>) -> Result<(BlobId, u64), RpcError> {
    let staging = dir.join("tmp");
    tokio::fs::create_dir_all(&staging).await.map_err(io)?;
    let temp = staging.join(format!("transfer-{}", uuid::Uuid::new_v4().simple()));
    tokio::fs::write(&temp, bytes).await.map_err(io)?;
    store_file(dir, temp).await
}

async fn read_blob(dir: &Path, blob: &BlobId) -> Result<Vec<u8>, RpcError> {
    let path = dir.join(blob.as_str());
    let size = tokio::fs::metadata(&path)
        .await
        .map_err(|_| RpcError::new(ErrorCode::NotFound, format!("no blob {blob} here")))?
        .len();
    if size > MAX_BLOB {
        return Err(RpcError::bad_request("the move's manifest is too large"));
    }
    tokio::fs::read(&path).await.map_err(io)
}

async fn rev(dir: &Path, what: &str) -> Option<String> {
    git(dir, ["rev-parse", "--verify", "--quiet", what])
        .output()
        .await
        .ok()
        .map(|out| out.trim().to_owned())
        .filter(|out| !out.is_empty())
}

/// FTLL's name on the commit that holds uncommitted work, whatever the machine's git identity is.
fn identity(command: run::Git<'_>) -> run::Git<'_> {
    command
        .env("GIT_AUTHOR_NAME", "FTLL")
        .env("GIT_AUTHOR_EMAIL", "ftll@localhost")
        .env("GIT_COMMITTER_NAME", "FTLL")
        .env("GIT_COMMITTER_EMAIL", "ftll@localhost")
}

/// The thread's commit and its uncommitted work in a bundle file under `staging`, or `None` when
/// `dir` isn't a repository with a commit.
async fn export_git(
    dir: &Path,
    transfer: &str,
    worktree: bool,
    staging: &Path,
    history: bool,
) -> Result<Option<(Git, PathBuf)>, RpcError> {
    if workspace::common_dir(dir).await?.is_none() {
        return Ok(None);
    }
    let Some(head) = rev(dir, "HEAD^{commit}").await else {
        return Ok(None);
    };
    let branch = git(dir, ["symbolic-ref", "--quiet", "--short", "HEAD"])
        .output()
        .await
        .ok()
        .map(|out| out.trim().to_owned())
        .filter(|out| !out.is_empty());
    let tree = crate::git::checkpoint::capture(dir).await?;
    let edits = if rev(dir, "HEAD^{tree}").await.as_deref() == Some(tree.as_str()) {
        None
    } else {
        let commit = identity(git(
            dir,
            [
                "commit-tree",
                tree.as_str(),
                "-p",
                head.as_str(),
                "-m",
                "FTLL: uncommitted work that moved with the thread",
            ],
        ))
        .deadline(run::WRITE)
        .output()
        .await
        .map_err(git_error)?;
        Some(commit.trim().to_owned())
    };
    let head_ref = hidden(transfer, "head");
    git(dir, ["update-ref", head_ref.as_str(), head.as_str()])
        .output()
        .await
        .map_err(git_error)?;
    let mut refs = vec![head_ref];
    if let Some(edits) = &edits {
        let edits_ref = hidden(transfer, "edits");
        git(dir, ["update-ref", edits_ref.as_str(), edits.as_str()])
            .output()
            .await
            .map_err(git_error)?;
        refs.push(edits_ref);
    }
    // What `origin`'s default branch already has stays out of the bundle, unless that leaves it
    // empty (nothing of the thread's own to carry but what `origin` has).
    let prerequisite = match crate::git::ops::base(dir).await {
        Some(base) if base.starts_with("origin/") => git(dir, ["merge-base", "HEAD", base.as_str()])
            .output()
            .await
            .ok()
            .map(|out| out.trim().to_owned())
            .filter(|out| !out.is_empty() && (*out != head || edits.is_some())),
        _ => None,
    };
    tokio::fs::create_dir_all(staging).await.map_err(io)?;
    let file = staging.join(format!("bundle-{transfer}-{}", uuid::Uuid::new_v4().simple()));
    let mut args = vec![
        "bundle".to_owned(),
        "create".into(),
        "--quiet".into(),
        file.to_string_lossy().into_owned(),
    ];
    args.extend(refs);
    if history {
        args.push(format!("--glob={}", hidden(transfer, "history/*")));
    }
    if let Some(prerequisite) = &prerequisite {
        args.push(format!("^{prerequisite}"));
    }
    git(dir, args)
        .deadline(crate::git::actions::SLOW)
        .output()
        .await
        .map_err(git_error)?;
    Ok(Some((
        Git {
            worktree,
            branch,
            head,
            edits,
            prerequisite,
        },
        file,
    )))
}

impl<B: Backend> Orchestrator<B> {
    /// Runs one of the commander's transfer steps.
    pub(crate) async fn transfer_step(&self, request: RequestId, command: Command) -> Outcome {
        match command {
            Command::Move { .. } => Err(RpcError::new(
                ErrorCode::Unsupported,
                "a machine doesn't move threads itself; its construct does",
            )),
            Command::Freeze {
                thread,
                transfer,
                to,
                interrupt,
            } => self.freeze(thread, transfer, to, interrupt).await,
            Command::Export { thread, transfer } => self.export(thread, transfer).await,
            Command::Import {
                transfer,
                manifest,
                bundle,
                ..
            } => self.import(request, transfer, manifest, bundle).await,
            Command::Release { thread, transfer } => self.release(request, thread, transfer).await,
            Command::Thaw { thread, transfer } => self.thaw(thread, transfer).await,
            Command::Abandon { thread, transfer } => self.abandon(request, transfer, thread).await,
        }
    }

    async fn freeze(&self, thread: ThreadId, transfer: String, to: MachineId, interrupt: bool) -> Outcome {
        check_id(&transfer)?;
        match self.transfer.frozen_for(&thread) {
            Some((held, _)) if held == transfer => return Ok(Reply::Accepted),
            Some((_, to)) => return Err(conflict(format!("This thread is already moving to {to}."))),
            None => {}
        }
        let id = thread.clone();
        let found = self
            .read(move |store| store.thread(&id))
            .await
            .map_err(internal)?
            .ok_or_else(|| crate::orchestrator::not_found(format!("thread {thread}")))?;
        if interrupt {
            self.stop_for_move(&thread).await?;
        }
        let gate = self.enter_thread(&thread).await;
        let (t, row) = (thread.clone(), (transfer.clone(), to.clone()));
        let title = found.title.clone();
        self.with(move |inner, live| {
            if inner.active.contains_key(&t) {
                return Err(conflict(format!(
                    "“{title}” is working. Stop it first, or move it and stop it."
                )));
            }
            // An ask (OpenCode can ask on its own, with no run) or a subagent card still open:
            // its answer would have the agent act here after the thread left.
            if inner.store.has_running_items(&t).map_err(internal)? {
                return Err(conflict(format!(
                    "“{title}” waits on an answer from you. Answer it first, then move it."
                )));
            }
            if !inner.store.queue(&t).map_err(internal)?.is_empty() {
                return Err(conflict(
                    "Messages wait in this thread's queue. Send or remove them first.",
                ));
            }
            if !inner.store.outbox(&t).map_err(internal)?.is_empty() {
                return Err(conflict(
                    "A message's delivery isn't confirmed yet. Retry or discard it first.",
                ));
            }
            let frozen = Event::ThreadFrozen {
                thread: t,
                transfer: row.0,
                to: row.1,
            };
            inner.commit(
                live,
                Batch {
                    events: vec![frozen],
                    ..Batch::default()
                },
            )?;
            Ok(())
        })
        .await?;
        // Before the gate opens: a message waiting on it is refused where it would be admitted.
        lock(&self.transfer.frozen).insert(thread, (transfer, to));
        drop(gate);
        Ok(Reply::Accepted)
    }

    /// Stops the thread's run, if one goes, and waits for it to end.
    async fn stop_for_move(&self, thread: &ThreadId) -> Result<(), RpcError> {
        let mut live = self.live();
        let session = self.session(thread).await?;
        let t = thread.clone();
        // As `run.interrupt` does: what the run was sent isn't sent again after a restart.
        let run = self
            .with(move |inner, _| -> Result<_, RpcError> {
                let run = inner.active.get(&t).cloned();
                // The thread's active run: its messages still on their way stop with it (S4).
                if let Some(run) = &run {
                    inner.store.stopped(run, Some(&t)).map_err(internal)?;
                }
                Ok(run)
            })
            .await?;
        let Some(run) = run else {
            return Ok(());
        };
        self.backend()?
            .interrupt(&session, &run)
            .await
            .map_err(backend_error)?;
        let ended = tokio::time::timeout(STOP_WAIT, async {
            loop {
                let t = thread.clone();
                if !self.with(move |inner, _| inner.active.contains_key(&t)).await {
                    return;
                }
                match live.recv().await {
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                }
            }
        })
        .await;
        ended.map_err(|_| conflict("The thread's run didn't stop in time, so it didn't move."))
    }

    async fn export(&self, thread: ThreadId, transfer: String) -> Outcome {
        check_id(&transfer)?;
        if self.transfer.frozen_for(&thread).map(|(t, _)| t) != Some(transfer.clone()) {
            return Err(conflict("This thread isn't ready to move; freeze it first."));
        }
        let blobs = self.transfer.blobs()?.to_owned();
        let (t, done) = (thread.clone(), transfer.clone());
        let exported: Option<String> = self
            .read(move |store| {
                store
                    .conn()
                    .query_row(
                        "SELECT exported FROM transfer_out WHERE thread = ?1 AND transfer = ?2",
                        params![t.as_str(), done],
                        |row| row.get(0),
                    )
                    .optional()
            })
            .await
            .map_err(sql)?
            .flatten();
        if let Some(exported) = exported {
            let reply: TransferReply = serde_json::from_str(&exported).map_err(io)?;
            return Ok(Reply::Transfer(reply));
        }
        let t = thread.clone();
        let (snapshot, messages, session, project, attachments) = self
            .read(move |store| -> crate::store::Result<_> {
                let snapshot = store.thread_snapshot(&t)?;
                let messages = store.message_refs(&t)?;
                let session = store.session(&t)?;
                let project = match &snapshot {
                    Some(snapshot) => store.project(&snapshot.thread.project)?,
                    None => None,
                };
                let mut statement = store.conn().prepare(
                    "SELECT substr(b.owner, 6), b.position, b.name, b.mime, b.data
                     FROM attachment_blobs b JOIN items i ON b.owner = 'item:' || i.id
                     WHERE i.thread = ?1",
                )?;
                let engine = base64::engine::general_purpose::STANDARD;
                let rows = statement.query_map([t.as_str()], |row| {
                    Ok(Attached {
                        item: TurnItemId(row.get(0)?),
                        position: row.get(1)?,
                        name: row.get(2)?,
                        mime: row.get(3)?,
                        data: engine.encode(row.get::<_, Vec<u8>>(4)?),
                    })
                })?;
                let attachments = rows.collect::<rusqlite::Result<Vec<_>>>()?;
                Ok((snapshot, messages, session, project, attachments))
            })
            .await
            .map_err(internal)?;
        let snapshot = snapshot.ok_or_else(|| crate::orchestrator::not_found(format!("thread {thread}")))?;
        let project = project
            .ok_or_else(|| crate::orchestrator::not_found(format!("project {}", snapshot.thread.project)))?;
        let backend = self.backend()?;
        let (session, session_note) = match (&session, backend.capabilities().session_transfer) {
            (Some(session), true) => match backend.export_session(session).await {
                Ok(bytes) => (
                    Some(base64::engine::general_purpose::STANDARD.encode(bytes)),
                    None,
                ),
                Err(error) => {
                    tracing::warn!(%error, %thread, "the session couldn't be exported; it goes as a brief");
                    (None, Some(format!("the session couldn't be exported ({error})")))
                }
            },
            (None, _) => (None, Some("the thread had no session".to_owned())),
            (Some(_), false) => (None, Some(format!("{} can't export sessions", backend.id()))),
        };
        let dir = snapshot
            .thread
            .workspace
            .as_ref()
            .map_or(project.path.clone(), |w| w.path.clone());
        let (git, group, bundle, bundle_size) = if let Some(ws) = snapshot
            .thread
            .workspace
            .as_deref()
            .filter(|ws| !ws.repositories.is_empty())
        {
            let (group, blob, size) = self.export_group(&snapshot.thread, ws, &transfer, &blobs).await?;
            (None, Some(group), Some(blob), size)
        } else {
            let worktree = snapshot.thread.workspace.as_ref().is_some_and(|w| w.worktree);
            let staging = blobs.join("tmp");
            match export_git(Path::new(&dir), &transfer, worktree, &staging, false).await? {
                Some((git, file)) => {
                    let (blob, size) = store_file(&blobs, file).await?;
                    (Some(git), None, Some(blob), size)
                }
                None => (None, None, None, 0),
            }
        };
        let manifest = Manifest {
            version: VERSION,
            transfer: transfer.clone(),
            runs: snapshot.runs,
            items: snapshot.items,
            session_from: snapshot.session_from,
            usage: snapshot.usage,
            backend: backend.id().to_owned(),
            session,
            session_note,
            messages: messages.into_iter().collect(),
            attachments,
            git,
            group,
            thread: snapshot.thread,
        };
        let bytes = serde_json::to_vec(&manifest).map_err(io)?;
        if bytes.len() as u64 > MAX_BLOB {
            return Err(RpcError::bad_request("This thread is too large to move."));
        }
        let (manifest, manifest_size) = store_bytes(&blobs, bytes).await?;
        let reply = TransferReply::Exported {
            manifest,
            manifest_size,
            bundle,
            bundle_size,
        };
        let (saved, t) = (serde_json::to_string(&reply).map_err(io)?, thread.clone());
        self.with(move |inner, _| {
            inner.store.conn().execute(
                "UPDATE transfer_out SET exported = ?3 WHERE thread = ?1 AND transfer = ?2",
                params![t.as_str(), transfer, saved],
            )
        })
        .await
        .map_err(sql)?;
        Ok(Reply::Transfer(reply))
    }

    async fn import(
        &self,
        request: RequestId,
        transfer: String,
        manifest: BlobId,
        bundle: Option<BlobId>,
    ) -> Outcome {
        check_id(&transfer)?;
        let turn = self.transfer.turn(&transfer);
        let _turn = turn.lock().await;
        if lock(&self.transfer.abandoned).contains(&transfer) {
            return Err(conflict(
                "This move was rolled back, so the thread stays where it was.",
            ));
        }
        let done = transfer.clone();
        let landed: Option<(String, Option<String>)> = self
            .read(move |store| {
                store
                    .conn()
                    .query_row(
                        "SELECT carried, note FROM transfer_in WHERE transfer = ?1",
                        [done],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()
            })
            .await
            .map_err(sql)?;
        if let Some((carried, note)) = landed {
            return Ok(Reply::Transfer(TransferReply::Imported {
                carried: carried_from(&carried),
                note,
            }));
        }
        let blobs = self.transfer.blobs()?.to_owned();
        let bytes = read_blob(&blobs, &manifest).await?;
        let manifest: Manifest = serde_json::from_slice(&bytes)
            .map_err(|e| RpcError::bad_request(format!("the move's manifest can't be read: {e}")))?;
        if manifest.version != VERSION || manifest.transfer != transfer {
            return Err(RpcError::bad_request(
                "the manifest is for another move or another FTLL",
            ));
        }
        // A move cannot install a mode the destination would refuse on a new thread.
        crate::approvals::managed::check(self.options.max_runtime_mode, manifest.thread.runtime_mode)?;
        let (project_id, id) = (manifest.thread.project.clone(), manifest.thread.id.clone());
        let (project, existing) = self
            .read(move |store| -> crate::store::Result<_> {
                Ok((store.project(&project_id)?, store.thread(&id)?))
            })
            .await
            .map_err(internal)?;
        let project = project.ok_or_else(|| {
            RpcError::new(
                ErrorCode::NotFound,
                "The machine it moves to has no checkout of its project. Add one there first.",
            )
        })?;
        if existing.is_some() {
            return Err(conflict("The machine it moves to has this thread already."));
        }
        let backend = self.backend()?;
        self.check_login(&manifest.thread).await?;
        let grouped = manifest
            .thread
            .workspace
            .as_deref()
            .is_some_and(|w| !w.repositories.is_empty());
        if grouped != manifest.group.is_some() || (grouped && manifest.git.is_some()) {
            return Err(RpcError::bad_request(
                "The move does not match its repository layout",
            ));
        }
        let project_config = if grouped {
            false
        } else {
            self.import_config(&project, manifest.thread.project_config)
                .await?
        };
        let workspace = if let Some(group) = &manifest.group {
            let blob = bundle
                .as_ref()
                .ok_or_else(|| RpcError::bad_request("Missing repository bundles"))?;
            Some(
                self.import_group(
                    &project,
                    &manifest.thread,
                    group,
                    &blobs.join(blob.as_str()),
                    &transfer,
                )
                .await?,
            )
        } else {
            match (&manifest.git, &bundle) {
                (Some(part), Some(bundle)) => {
                    let file = blobs.join(bundle.as_str());
                    let path = self
                        .import_git(&project, &manifest.thread, part, &file, &transfer)
                        .await?;
                    Some(Workspace {
                        path: path.to_string_lossy().into_owned(),
                        worktree: true,
                        parked: None,
                        repositories: Vec::new(),
                    })
                }
                (Some(_), None) => {
                    return Err(RpcError::bad_request(
                        "the move has no bundle for the thread's files",
                    ));
                }
                (None, _) => None,
            }
        };
        let directory = workspace
            .as_ref()
            .map_or(project.path.clone(), |w| w.path.clone());
        let export = match (&manifest.session, manifest.backend == backend.id()) {
            (Some(export), true) => Some(
                base64::engine::general_purpose::STANDARD
                    .decode(export)
                    .map_err(|e| RpcError::bad_request(format!("the session export can't be read: {e}")))?,
            ),
            _ => None,
        };
        let imported = backend
            .import_session(ImportSession {
                directory,
                config: self.session_config(&manifest.thread).await?,
                project_config,
                export,
                brief: brief(&manifest.thread, &manifest.items),
            })
            .await
            .map_err(backend_error)?;
        self.bind_login(&manifest.thread, &imported.session, None, false)
            .await?;
        let note = match imported.carried {
            Carried::Session => None,
            Carried::Brief => imported.note.clone().or(manifest.session_note.clone()),
        };
        let mut thread = manifest.thread;
        thread.workspace = workspace.map(Box::new);
        thread.machine = None;
        thread.activity = None;
        thread.project_config = project_config;
        thread.sidebar.can = crate::manage::abilities(backend.capabilities());
        if workspace::busy(thread.status) {
            thread.status = ThreadStatus::Idle;
        }
        let next = manifest.items.last().map_or(0, |item| item.ordinal + 1);
        let mut events = vec![Event::ThreadImported {
            thread: thread.clone(),
            runs: manifest.runs,
            items: manifest.items,
        }];
        // The session knows the messages from where it began; a fresh one knows none of them.
        // A session whose messages came under other ids can't be rewound past the move.
        let (from, messages) = match (imported.carried, imported.kept_ids) {
            (Carried::Session, true) => (manifest.session_from, manifest.messages),
            (Carried::Session, false) => (Some(next), Vec::new()),
            (Carried::Brief, _) => (Some(next), Vec::new()),
        };
        if let Some(ordinal) = from {
            events.push(Event::ThreadSessionStarted {
                thread: thread.id.clone(),
                ordinal,
            });
        }
        if let (Carried::Session, Some(usage)) = (imported.carried, manifest.usage) {
            events.push(Event::ThreadUsage {
                thread: thread.id.clone(),
                usage,
            });
        }
        let reply = Reply::Transfer(TransferReply::Imported {
            carried: imported.carried,
            note: note.clone(),
        });
        let landing = Landing {
            transfer,
            thread: thread.id.clone(),
            carried: carried_text(imported.carried).to_owned(),
            note,
            attachments: manifest.attachments,
            history: manifest.group.map(|g| g.history).unwrap_or_default(),
        };
        let fresh_session = imported.carried == Carried::Brief;
        let (session, backend_id) = (imported.session, backend.id().to_owned());
        let answer = reply.clone();
        self.with(move |inner, live| {
            inner.commit(
                live,
                Batch {
                    events,
                    session: Some((thread.id.clone(), backend_id, session.clone())),
                    receipt: Some((request, answer)),
                    messages,
                    transfer: Some(landing),
                    // S4: a session that came whole holds history, as a fork's does; a fresh one
                    // with the brief holds nothing told yet.
                    fresh: fresh_session,
                    ..Batch::default()
                },
            )?;
            Ok::<_, RpcError>(())
        })
        .await?;
        Ok(reply)
    }

    /// Whether an arriving thread's agent reads the project's own config here: as the user chose
    /// for this checkout, else as it did where it came from, when this checkout has none to ask
    /// about.
    async fn import_config(&self, project: &Project, before: bool) -> Result<bool, RpcError> {
        match project.trust {
            ProjectTrust::Trusted => Ok(true),
            ProjectTrust::WithoutProjectConfig => Ok(false),
            ProjectTrust::Undecided => self.project_config(project).await.map(|config| config && before),
        }
    }

    /// The thread's worktree here, from the bundle at `file`, with its uncommitted work restored.
    async fn import_git(
        &self,
        project: &Project,
        thread: &Thread,
        part: &Git,
        file: &Path,
        transfer: &str,
    ) -> Result<PathBuf, RpcError> {
        let root = tokio::fs::canonicalize(&project.path).await.map_err(|_| {
            RpcError::new(
                ErrorCode::NotFound,
                format!("The folder {} is gone", project.path),
            )
        })?;
        let common = workspace::common_dir(&root).await?.ok_or_else(|| {
            RpcError::bad_request(format!(
                "{} isn't a git repository on the machine it moves to",
                project.name
            ))
        })?;
        let config = self.git.config();
        let worktrees = config.worktrees.clone().ok_or_else(|| {
            RpcError::new(
                ErrorCode::Unsupported,
                "The machine it moves to has no folder for worktrees.",
            )
        })?;
        let repo = self.git.repo_lock(&common);
        let _held = repo.lock().await;
        let key = |what: &str| format!("ftll-transfer.{transfer}.{what}");
        let recorded = async |what: &str| {
            git(&root, ["config", "--get", key(what).as_str()])
                .output()
                .await
                .ok()
                .map(|out| out.trim().to_owned())
                .filter(|out| !out.is_empty())
        };
        if let (Some(path), Some(_)) = (recorded("worktree").await, recorded("branch").await)
            && tokio::fs::try_exists(&path).await.unwrap_or(false)
        {
            return tokio::fs::canonicalize(&path).await.map_err(io);
        }
        let bundle = file.to_string_lossy().into_owned();
        let verified = git(&root, ["bundle", "verify", "--quiet", bundle.as_str()])
            .output()
            .await;
        if verified.is_err() {
            // The bundle leaves out what `origin` has: fetch it, then try again.
            if let Some(link) = self.git.upstream_link(&root, &common).await? {
                crate::git::pull::fetch_tip(
                    &link,
                    &project.id,
                    ftll_protocol::repos::FetchRef::Default,
                    true,
                )
                .await?;
            } else {
                let _ = git(&root, ["fetch", "--quiet", "--no-tags", "origin"])
                    .deadline(crate::git::actions::SLOW)
                    .output()
                    .await;
            }
            git(&root, ["bundle", "verify", "--quiet", bundle.as_str()])
                .output()
                .await
                .map_err(|error| {
                    conflict(format!(
                        "The checkout there lacks commits the thread builds on ({}). Pull it there and move the thread again.",
                        crate::git::first_line(&error.to_string())
                    ))
                })?;
        }
        // A ref whose commit the bundle leaves out (the thread's head when it has no commits of
        // its own, which this checkout has already) isn't in it: fetch what is, then point the
        // head ref at the commit the manifest names.
        let head_ref = hidden(transfer, "head");
        let listed = git(&root, ["bundle", "list-heads", bundle.as_str()])
            .output()
            .await
            .map_err(git_error)?;
        let mut fetch = vec![
            "fetch".to_owned(),
            "--quiet".into(),
            "--no-tags".into(),
            bundle.clone(),
        ];
        for what in ["head", "edits"] {
            let name = hidden(transfer, what);
            if listed.lines().any(|line| line.ends_with(&format!(" {name}"))) {
                fetch.push(format!("+{name}:{name}"));
            }
        }
        if fetch.len() > 4 {
            git(&root, fetch)
                .deadline(crate::git::actions::SLOW)
                .output()
                .await
                .map_err(git_error)?;
        }
        git(&root, ["update-ref", head_ref.as_str(), part.head.as_str()])
            .output()
            .await
            .map_err(|_| conflict("The thread's commit didn't arrive with it. Move it again."))?;
        if let Some(edits) = &part.edits
            && rev(&root, &format!("{edits}^{{commit}}")).await.is_none()
        {
            return Err(conflict(
                "The thread's uncommitted work didn't arrive with it. Move it again.",
            ));
        }
        // The branch: its own name when free here, else one like it.
        let branch = match recorded("branch").await {
            Some(branch) => branch,
            None => {
                let stem = match (&part.branch, part.worktree) {
                    (Some(branch), true) => branch.clone(),
                    _ => {
                        let slug = workspace::slug(&thread.title);
                        let slug = if slug.is_empty() { "moved".to_owned() } else { slug };
                        format!("{}{slug}", config.prefix_for(&thread.project))
                    }
                };
                let mut chosen = None;
                for n in 1..=100u32 {
                    let name = match n {
                        1 => stem.clone(),
                        2 => format!("{stem}-moved"),
                        n => format!("{stem}-moved-{}", n - 1),
                    };
                    workspace::check_branch(&root, &name).await?;
                    if rev(&root, &format!("refs/heads/{name}")).await.is_none() {
                        chosen = Some(name);
                        break;
                    }
                }
                let chosen = chosen.ok_or_else(|| conflict(format!("No free branch name like {stem}")))?;
                git(&root, ["config", key("branch").as_str(), chosen.as_str()])
                    .output()
                    .await
                    .map_err(git_error)?;
                chosen
            }
        };
        let path = match recorded("worktree").await {
            Some(path) => PathBuf::from(path),
            None => {
                let leaf = workspace::slug(branch.rsplit('/').next().unwrap_or(&branch));
                let leaf = if leaf.is_empty() { "moved".to_owned() } else { leaf };
                let name = Some(workspace::slug(&project.name)).filter(|s| !s.is_empty());
                let folder = worktrees.join(name.unwrap_or_else(|| "project".into()));
                tokio::fs::create_dir_all(&folder).await.map_err(io)?;
                let folder = tokio::fs::canonicalize(&folder).await.map_err(io)?;
                let mut free = None;
                for n in 1..=100u32 {
                    let candidate = if n == 1 {
                        folder.join(&leaf)
                    } else {
                        folder.join(format!("{leaf}-{n}"))
                    };
                    if !tokio::fs::try_exists(&candidate).await.unwrap_or(true) {
                        free = Some(candidate);
                        break;
                    }
                }
                let path =
                    free.ok_or_else(|| conflict(format!("No free folder for a worktree like {leaf}")))?;
                // Recorded first, so a retry after a crash in `worktree add` finds its own.
                let recorded = path.to_string_lossy().into_owned();
                git(&root, ["config", key("worktree").as_str(), recorded.as_str()])
                    .output()
                    .await
                    .map_err(git_error)?;
                path
            }
        };
        let path_str = path.to_string_lossy().into_owned();
        let args: Vec<String> = if rev(&root, &format!("refs/heads/{branch}")).await.is_some() {
            vec!["worktree".into(), "add".into(), path_str, branch.clone()]
        } else {
            vec![
                "worktree".into(),
                "add".into(),
                "-b".into(),
                branch.clone(),
                path_str,
                head_ref,
            ]
        };
        git(&root, args)
            .deadline(run::WRITE)
            .output()
            .await
            .map_err(git_error)?;
        if part.edits.is_some() {
            let source = format!("--source={}", hidden(transfer, "edits"));
            git(&path, ["restore", source.as_str(), "--worktree", "--", "."])
                .deadline(run::WRITE)
                .output()
                .await
                .map_err(git_error)?;
        }
        tokio::fs::canonicalize(&path).await.map_err(io)
    }

    async fn release(&self, request: RequestId, thread: ThreadId, transfer: String) -> Outcome {
        check_id(&transfer)?;
        let id = thread.clone();
        let found = self
            .read(move |store| store.thread(&id))
            .await
            .map_err(internal)?;
        match (self.transfer.frozen_for(&thread), &found) {
            (Some((held, _)), _) if held == transfer => {}
            // Released before: the thread is gone.
            (None, None) => return Ok(Reply::Accepted),
            _ => return Err(conflict("This thread isn't moving away with that move.")),
        }
        if let Some(found) = &found {
            if found.workspace.as_ref().is_some_and(|w| w.worktree) {
                // Its uncommitted work went with it, and stays on the hidden ref here.
                if let Err(error) = self.git_remove_worktree(thread.clone(), true).await {
                    tracing::warn!(%thread, %error, "kept the worktree of a thread that moved away");
                }
            }
            match self
                .manage(
                    request,
                    MachineCommand::ThreadDelete {
                        thread: thread.clone(),
                    },
                )
                .await
            {
                Ok(_) => {}
                Err(error) if error.code == ErrorCode::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        self.forget_frozen(&thread, &transfer).await?;
        Ok(Reply::Accepted)
    }

    async fn thaw(&self, thread: ThreadId, transfer: String) -> Outcome {
        check_id(&transfer)?;
        match self.transfer.frozen_for(&thread) {
            Some((held, _)) if held == transfer => self.forget_frozen(&thread, &transfer).await?,
            _ => return Ok(Reply::Accepted),
        }
        // The refs the export made are of no use once the thread stays.
        let id = thread.clone();
        let place = self
            .read(move |store| -> crate::store::Result<_> {
                let Some(thread) = store.thread(&id)? else {
                    return Ok(None);
                };
                let project = store.project(&thread.project)?;
                Ok(project.map(|p| thread.workspace.map_or(p.path, |w| w.path)))
            })
            .await
            .map_err(internal)?;
        if let Some(dir) = place {
            for what in ["head", "edits"] {
                let name = hidden(&transfer, what);
                let _ = git(Path::new(&dir), ["update-ref", "-d", name.as_str()])
                    .output()
                    .await;
            }
        }
        Ok(Reply::Accepted)
    }

    async fn forget_frozen(&self, thread: &ThreadId, transfer: &str) -> Result<(), RpcError> {
        let (t, done) = (thread.clone(), transfer.to_owned());
        self.with(move |inner, live| {
            let thawed = Event::ThreadThawed {
                thread: t,
                transfer: done,
            };
            inner.commit(
                live,
                Batch {
                    events: vec![thawed],
                    ..Batch::default()
                },
            )
        })
        .await?;
        let mut frozen = lock(&self.transfer.frozen);
        if frozen.get(thread).is_some_and(|(held, _)| held == transfer) {
            frozen.remove(thread);
        }
        Ok(())
    }

    async fn abandon(&self, request: RequestId, transfer: String, thread: ThreadId) -> Outcome {
        check_id(&transfer)?;
        // After any import of this move still running, and before any still to come.
        let turn = self.transfer.turn(&transfer);
        let _turn = turn.lock().await;
        lock(&self.transfer.abandoned).insert(transfer.clone());
        let (done, id) = (transfer.clone(), thread.clone());
        let (ours, found) = self
            .read(move |store| -> crate::store::Result<_> {
                let ours: Option<String> = store
                    .conn()
                    .query_row(
                        "SELECT thread FROM transfer_in WHERE transfer = ?1",
                        [done],
                        |row| row.get(0),
                    )
                    .optional()?;
                Ok((ours, store.thread(&id)?))
            })
            .await
            .map_err(internal)?;
        if ours.as_deref() != Some(thread.as_str()) {
            if ours.is_none() && found.is_none() {
                self.abandon_preparation(&transfer, &thread).await?;
            }
            return Ok(Reply::Accepted);
        }
        if let Some(found) = found {
            if found.workspace.as_ref().is_some_and(|w| w.worktree)
                && let Err(error) = self.git_remove_worktree(thread.clone(), true).await
            {
                tracing::warn!(%thread, %error, "kept the worktree of a move that was rolled back");
            }
            match self
                .manage(
                    request,
                    MachineCommand::ThreadDelete {
                        thread: thread.clone(),
                    },
                )
                .await
            {
                Ok(_) => {}
                Err(error) if error.code == ErrorCode::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        self.with(move |inner, _| {
            inner
                .store
                .conn()
                .execute("DELETE FROM transfer_in WHERE transfer = ?1", [transfer])
        })
        .await
        .map_err(sql)?;
        Ok(Reply::Accepted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(ordinal: u64, body: TurnItemBody) -> TurnItem {
        TurnItem {
            id: TurnItemId(format!("i{ordinal}")),
            thread: "t1".into(),
            run: None,
            ordinal,
            status: ftll_protocol::ItemStatus::Completed,
            body,
            started_at: None,
            ended_at: None,
            parent: None,
        }
    }

    #[test]
    fn a_brief_keeps_the_newest_turns_within_its_budget() {
        let thread =
            crate::threads::new_thread("p1".into(), "opencode", None, Some("Fix the outbox".into()), 0);
        let mut items = vec![
            item(
                0,
                TurnItemBody::UserMessage {
                    text: "The secret word is pelican.".into(),
                    attachments: Vec::new(),
                },
            ),
            item(
                1,
                TurnItemBody::AssistantMessage {
                    text: "Noted.".into(),
                    streaming: false,
                },
            ),
        ];
        let short = brief(&thread, &items);
        assert!(short.starts_with("Thread: Fix the outbox"), "{short}");
        assert!(short.contains("User: The secret word is pelican.") && short.contains("You: Noted."));
        for n in 2..200 {
            items.push(item(
                n,
                TurnItemBody::AssistantMessage {
                    text: "x".repeat(1000),
                    streaming: false,
                },
            ));
        }
        let long = brief(&thread, &items);
        assert!(long.len() <= MAX_BRIEF, "{}", long.len());
        assert!(long.contains("earlier turns left out") && !long.contains("pelican"));
        assert!(check_id("mv_0a1b").is_ok() && check_id("../x").is_err() && check_id("").is_err());
    }
}
