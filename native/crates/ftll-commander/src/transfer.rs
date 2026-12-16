//! Thread transfer (H9): the commander moves a thread between satellites (`docs/COMMANDER.md`
//! §2.4). Satellites never link to each other, so every byte and every step goes through here.
//!
//! - **One move per thread at a time.** `thread.move` records the move (`transfer_moves`, one row
//!   per thread: its latest) under the core's lock, where a second request for the same thread is
//!   answered with the move already going (the same destination) or refused (another one), and a
//!   repeat of the same request id gets the move it started.
//! - **Steps with receipts.** A driver task per thread runs the steps in order, each a command to
//!   one satellite under `<move>/<step>`, so a step sent again (a dropped link, a commander that
//!   restarted) is answered from the satellite's receipt and runs once. The row records each step
//!   once it is done, in the same transaction as its `transfer.progress` event, and a commander
//!   that opens finds the moves not done and drives them on ([`resume`]).
//! - **The thread is on one machine at every point.** The source is frozen before anything is
//!   exported, and the destination's copy is inert until the switch: the thread is pinned to its
//!   source ([`crate::Core`]'s pins), so the directory, the sidebar and routing keep pointing
//!   there. The switch moves the pin, the directory and the sidebar's copy in one transaction;
//!   only then is the source told to release its copy. A failure before the switch rolls back:
//!   the destination abandons its copy and the source thaws, both through the durable outbox
//!   when a machine is away.
//! - **Blobs.** The manifest and the bundle come from the source on blob lanes into the
//!   commander's blob store (verified by size and SHA-256), and go on to the destination the same
//!   way.
//! - **Clients** see each thread's latest move in the fleet ([`shown`]); thread subscriptions
//!   follow a thread to its new log with a snapshot ([`Runs::moves`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ftll_link::{Link, LinkError};
use ftll_protocol::lane::{BlobId, LaneKind, MAX_BLOB};
use ftll_protocol::placement::{Delivery, MAX_TTL};
use ftll_protocol::transfer::{self, Command, Move, Reply as TransferReply, SHOWN_FOR, Step};
use ftll_protocol::{
    Command as MachineCommand, ErrorCode, Event, LogId, MachineId, Millis, Reply, Request, RequestId,
    RpcError, ThreadId,
};
use ftll_store::Subject;
use rusqlite::{OptionalExtension, params};
use tokio::sync::watch;

use crate::core::Core;
use crate::server::Commander;
use crate::server::router::forward;

/// The commander's moves.
pub const TRANSFER: Subject = Subject {
    name: "transfer",
    steps: &[
        // 1: each thread's latest move: the client's request, the log holding the thread (the
        // source's until the switch, then the destination's), what the export gave, and the move
        // as clients see it.
        "
    CREATE TABLE transfer_moves (
        thread TEXT PRIMARY KEY,
        id TEXT NOT NULL UNIQUE,
        request TEXT NOT NULL,
        holder TEXT NOT NULL,
        interrupt INTEGER NOT NULL,
        exported TEXT,
        json TEXT NOT NULL
    );
    ",
    ],
    legacy: &[],
};

/// How long a step waits for a machine that went away before the move fails (before the switch)
/// or keeps waiting in the outbox (after it).
const PATIENCE: Duration = Duration::from_secs(120);
/// How long the switch waits for the destination's mirror to hold the imported thread.
const MIRROR_WAIT: Duration = Duration::from_secs(60);
/// How long one blob's carrying may take at a slow 1 MB/s, on top of this.
const BLOB_WAIT: Duration = Duration::from_secs(60);

/// 32 random hex digits.
fn random_hex() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the OS's random numbers");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The pins in the commander's database: each moved or moving thread, and the log holding it.
pub(crate) fn pins(conn: &rusqlite::Connection) -> crate::Result<HashMap<ThreadId, LogId>> {
    let mut statement = conn.prepare("SELECT thread, holder FROM transfer_moves")?;
    let rows = statement.query_map([], |row| Ok((ThreadId(row.get(0)?), LogId(row.get(1)?))))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What the commander keeps about moves beside its database: one driver per thread, the signal
/// thread subscriptions wait on, and a test seam.
pub struct Runs {
    turns: Mutex<HashMap<ThreadId, Arc<tokio::sync::Mutex<()>>>>,
    moved: watch::Sender<u64>,
    /// The commander's blob store, which a move's blobs pass through.
    blobs: crate::blobs::Blobs,
    /// A test seam (feature `test-seams`, never in a build people run): a file naming a step; a
    /// driver that finishes that step stops there, as a commander killed right then would.
    #[cfg(feature = "test-seams")]
    halt: std::path::PathBuf,
}

impl Runs {
    pub(crate) fn new(dir: &std::path::Path) -> Self {
        Self {
            turns: Mutex::default(),
            moved: watch::channel(0).0,
            blobs: crate::blobs::Blobs::new(dir.join(crate::blobs::FOLDER)),
            #[cfg(feature = "test-seams")]
            halt: dir.join(HALT),
        }
    }

    /// Told whenever a thread switches machines.
    pub(crate) fn moves(&self) -> watch::Receiver<u64> {
        self.moved.subscribe()
    }

    fn turn(&self, thread: &ThreadId) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.turns).entry(thread.clone()).or_default().clone()
    }

    /// Whether the test seam says to stop after `step`. Never, without feature `test-seams`.
    #[cfg(not(feature = "test-seams"))]
    async fn halts_after(&self, _: Step) -> bool {
        false
    }

    /// Whether the test seam says to stop after `step`.
    #[cfg(feature = "test-seams")]
    async fn halts_after(&self, step: Step) -> bool {
        match tokio::fs::read_to_string(&self.halt).await {
            Ok(text) => serde_json::from_value::<Step>(serde_json::Value::String(text.trim().to_owned()))
                .is_ok_and(|named| named == step),
            Err(_) => false,
        }
    }
}

/// The test seam's file in the commander's data folder: a step's name (`exporting`) stops every
/// driver once that step is done, until the commander restarts without it. Only a commander built
/// with feature `test-seams` reads it.
#[cfg(feature = "test-seams")]
#[doc(hidden)]
pub const HALT: &str = "transfer.halt";

/// One thread's latest move, as stored.
#[derive(Debug, Clone)]
struct Row {
    current: Move,
    request: String,
    interrupt: bool,
    exported: Option<TransferReply>,
}

fn row(conn: &rusqlite::Connection, thread: &ThreadId) -> crate::Result<Option<Row>> {
    let found: Option<(String, String, bool, Option<String>)> = conn
        .query_row(
            "SELECT json, request, interrupt, exported FROM transfer_moves WHERE thread = ?1",
            [thread.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    let Some((json, request, interrupt, exported)) = found else {
        return Ok(None);
    };
    Ok(Some(Row {
        current: serde_json::from_str(&json).map_err(crate::Error::Json)?,
        request,
        interrupt,
        exported: exported
            .map(|text| serde_json::from_str(&text))
            .transpose()
            .map_err(crate::Error::Json)?,
    }))
}

/// Records `current` and its progress event, with whatever `more` writes, in one transaction.
fn record(
    core: &mut Core,
    current: &Move,
    more: impl FnOnce(&rusqlite::Transaction<'_>) -> crate::Result<()>,
) -> crate::Result<()> {
    let json = serde_json::to_string(current).map_err(crate::Error::Json)?;
    let event = Event::Transfer(transfer::Event::Progress {
        transfer: current.clone(),
    });
    let thread = current.thread.clone();
    core.write(vec![event], move |tx| {
        more(tx)?;
        tx.execute(
            "UPDATE transfer_moves SET json = ?2 WHERE thread = ?1",
            params![thread.as_str(), json],
        )?;
        Ok(())
    })?;
    Ok(())
}

/// Where `thread` is (its machine and log) if it may move to `to`: another machine, holding a
/// checkout of its project.
fn check(
    core: &Core,
    thread: &ThreadId,
    to: &MachineId,
) -> crate::Result<Result<(MachineId, LogId), RpcError>> {
    let from = match core.thread_machine(thread) {
        Ok(from) => from,
        Err(error) => return Ok(Err(error)),
    };
    if &from == to {
        return Ok(Err(RpcError::new(
            ErrorCode::BadRequest,
            format!("This thread is on {to} already."),
        )));
    }
    let no_thread = || RpcError::new(ErrorCode::NotFound, format!("no such thread {thread}"));
    let Some(holder) = core.thread_log(thread).cloned() else {
        return Ok(Err(no_thread()));
    };
    let Some(store) = core.thread_store(thread)? else {
        return Ok(Err(no_thread()));
    };
    let Some(project) = store.thread(thread)?.map(|t| t.project) else {
        return Ok(Err(no_thread()));
    };
    if !core.checkouts(&project)?.iter().any(|held| &held.machine == to) {
        return Ok(Err(RpcError::new(
            ErrorCode::BadRequest,
            format!("{to} has no checkout of this project. Add one there first."),
        )));
    }
    Ok(Ok((from, holder)))
}

/// Starts a move of `thread` to `to` for request `request`, or answers with the one going.
fn begin(
    core: &mut Core,
    request: &RequestId,
    thread: &ThreadId,
    to: &MachineId,
    interrupt: bool,
    now: Millis,
) -> crate::Result<Result<(Move, bool), RpcError>> {
    if let Some(existing) = row(core.conn(), thread)? {
        if existing.request == request.as_str() {
            return Ok(Ok((existing.current, false)));
        }
        if !existing.current.step.is_over() {
            if &existing.current.to == to {
                return Ok(Ok((existing.current, false)));
            }
            return Ok(Err(RpcError::new(
                ErrorCode::Conflict,
                format!("This thread is already moving to {}.", existing.current.to),
            )));
        }
    }
    let (from, holder) = match check(core, thread, to)? {
        Ok(found) => found,
        Err(error) => return Ok(Err(error)),
    };
    let current = Move {
        id: format!("mv_{}", random_hex()),
        thread: thread.clone(),
        from,
        to: to.clone(),
        step: Step::Freezing,
        started_at: now,
        updated_at: now,
        error: None,
        carried: None,
        note: None,
    };
    let json = serde_json::to_string(&current).map_err(crate::Error::Json)?;
    let event = Event::Transfer(transfer::Event::Progress {
        transfer: current.clone(),
    });
    let (row_thread, row_id, row_request, row_holder) = (
        thread.clone(),
        current.id.clone(),
        request.as_str().to_owned(),
        holder.clone(),
    );
    core.write(vec![event], move |tx| {
        tx.execute(
            "INSERT OR REPLACE INTO transfer_moves (thread, id, request, holder, interrupt, exported, json)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6)",
            params![
                row_thread.as_str(),
                row_id,
                row_request,
                row_holder.as_str(),
                interrupt,
                json
            ],
        )?;
        Ok(())
    })?;
    core.pins.insert(thread.clone(), holder);
    Ok(Ok((current, true)))
}

/// The thread's move with `change` made and `step` reached, recorded.
fn advance(
    core: &mut Core,
    thread: &ThreadId,
    step: Step,
    change: impl FnOnce(&mut Move),
) -> crate::Result<Option<Move>> {
    let Some(mut found) = row(core.conn(), thread)? else {
        return Ok(None);
    };
    found.current.step = step;
    found.current.updated_at = core.now();
    change(&mut found.current);
    record(core, &found.current, |_| Ok(()))?;
    Ok(Some(found.current))
}

/// The switch: the thread is the destination's from now on, for routing, the sidebar and thread
/// subscribers, in one transaction. `None` until the destination's mirror holds it.
fn switch(core: &mut Core, thread: &ThreadId, to: &MachineId) -> crate::Result<Option<Move>> {
    let Some(found) = row(core.conn(), thread)? else {
        return Ok(None);
    };
    let Some(log) = core.registry.get(to).map(|known| known.log.clone()) else {
        return Ok(None);
    };
    let Some(mirror) = core.mirrors.get(&log) else {
        return Ok(None);
    };
    let Some(mut arrived) = mirror.store()?.thread(thread)? else {
        return Ok(None);
    };
    core.decorate_thread(&log, &mut arrived);
    let mut current = found.current;
    current.step = Step::CleaningUp;
    current.updated_at = core.now();
    let json = serde_json::to_string(&current).map_err(crate::Error::Json)?;
    let event = Event::Transfer(transfer::Event::Progress {
        transfer: current.clone(),
    });
    let (row_thread, row_log) = (thread.clone(), log.clone());
    // The sidebar's copy of the thread becomes the destination's, naming its machine.
    core.write_relaying(
        vec![event],
        vec![Event::ThreadCreated { thread: arrived }],
        move |tx| {
            tx.execute(
                "UPDATE transfer_moves SET holder = ?2, json = ?3 WHERE thread = ?1",
                params![row_thread.as_str(), row_log.as_str(), json],
            )?;
            Ok(())
        },
    )?;
    core.pins.insert(thread.clone(), log.clone());
    core.directory.insert(thread.clone(), log);
    Ok(Some(current))
}

/// Each thread's latest move that is going or ended within [`SHOWN_FOR`], for the fleet.
pub(crate) fn shown(core: &Core, now: Millis) -> crate::Result<Vec<Move>> {
    let mut statement = core.conn().prepare("SELECT json FROM transfer_moves")?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    let mut moves = Vec::new();
    for json in rows {
        let current: Move = serde_json::from_str(&json?).map_err(crate::Error::Json)?;
        if !current.step.is_over() || now.saturating_sub(current.updated_at) < SHOWN_FOR {
            moves.push(current);
        }
    }
    moves.sort_by_key(|m| std::cmp::Reverse(m.updated_at));
    Ok(moves)
}

/// The move `started` once it is over, or as it stands after `limit`.
pub(crate) async fn wait(commander: &Arc<Commander>, started: &Move, limit: Duration) -> Option<Move> {
    let deadline = Instant::now() + limit;
    loop {
        let mut changes = commander.fleet().changes();
        changes.borrow_and_update();
        let thread = started.thread.clone();
        let found = commander
            .read(move |core| row(core.conn(), &thread))
            .await
            .ok()
            .flatten()
            .map(|row| row.current)
            .filter(|current| current.id == started.id);
        match found {
            Some(current) if current.step.is_over() || Instant::now() >= deadline => return Some(current),
            None => return None,
            Some(_) => {
                let _ = tokio::time::timeout_at(deadline.into(), changes.changed()).await;
            }
        }
    }
}

/// Answers a transfer command from a client.
pub async fn command(commander: &Arc<Commander>, id: RequestId, command: Command) -> Result<Reply, RpcError> {
    let Command::Move {
        thread,
        to,
        interrupt,
    } = command
    else {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            "only a construct sends transfer.*, to its own satellites",
        ));
    };
    let (known, destination) = (thread.clone(), to.clone());
    let (from, _) = commander
        .read(move |core| check(core, &known, &destination))
        .await
        .map_err(internal)??;
    for machine in [&from, &to] {
        if !commander.is_online(machine) {
            return Err(RpcError::new(
                ErrorCode::Unreachable,
                format!("{machine} is offline, so the thread can't move now."),
            ));
        }
    }
    let (request, moving, destination) = (id.clone(), thread.clone(), to.clone());
    let (current, started) = commander
        .with(move |inner| {
            begin(
                &mut inner.core,
                &request,
                &moving,
                &destination,
                interrupt,
                ftll_store::now(),
            )
        })
        .await
        .map_err(internal)??;
    commander.fleet().touch();
    if started || !current.step.is_over() {
        tokio::spawn(drive(commander.clone(), thread));
    }
    Ok(Reply::Transfer(TransferReply::Moving { transfer: current }))
}

/// Drives on every move a commander that stopped left unfinished. Called once it opens.
pub(crate) async fn resume(commander: Arc<Commander>) {
    let going = commander
        .read(|core| -> crate::Result<Vec<ThreadId>> {
            let mut statement = core.conn().prepare("SELECT thread, json FROM transfer_moves")?;
            let rows =
                statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
            let mut going = Vec::new();
            for row in rows {
                let (thread, json) = row?;
                let current: Move = serde_json::from_str(&json).map_err(crate::Error::Json)?;
                if !current.step.is_over() {
                    going.push(ThreadId(thread));
                }
            }
            Ok(going)
        })
        .await;
    match going {
        Ok(going) => {
            for thread in going {
                tracing::info!(%thread, "going on with a move a restart cut short");
                tokio::spawn(drive(commander.clone(), thread));
            }
        }
        Err(error) => tracing::error!(%error, "could not read the moves to go on with"),
    }
}

/// Why a step didn't finish.
enum Stopped {
    /// The move can't go on: roll it back, saying this.
    Failed(String),
    /// The commander can't go on (its own error): leave the move for the next try.
    Broken(String),
}

impl From<crate::Error> for Stopped {
    fn from(error: crate::Error) -> Self {
        Stopped::Broken(error.to_string())
    }
}

/// Runs `thread`'s move to its end, one driver per thread.
async fn drive(commander: Arc<Commander>, thread: ThreadId) {
    let turn = commander.transfers().turn(&thread);
    let _turn = turn.lock().await;
    loop {
        let wanted = thread.clone();
        let found = commander.read(move |core| row(core.conn(), &wanted)).await;
        let found = match found {
            Ok(Some(found)) => found,
            Ok(None) => return,
            Err(error) => {
                tracing::error!(%error, %thread, "could not read a move");
                return;
            }
        };
        let step = found.current.step;
        if step.is_over() {
            return;
        }
        let done = match step {
            Step::Freezing => freeze(&commander, &found).await,
            Step::Exporting => export(&commander, &found).await,
            Step::Carrying => carry(&commander, &found).await,
            Step::Importing => import(&commander, &found).await,
            Step::Switching => switch_over(&commander, &found).await,
            Step::CleaningUp => release(&commander, &found).await,
            Step::Done | Step::Failed => return,
        };
        commander.fleet().touch();
        match done {
            Ok(()) => {
                if commander.transfers().halts_after(step).await {
                    tracing::warn!(%thread, ?step, "a move stops here, as the test seam says");
                    std::future::pending::<()>().await;
                }
            }
            Err(Stopped::Failed(error)) => {
                tracing::warn!(%thread, %error, "a move failed; rolling it back");
                roll_back(&commander, &found, error).await;
                commander.fleet().touch();
                return;
            }
            Err(Stopped::Broken(error)) => {
                tracing::error!(%thread, %error, "a move can't go on until the construct restarts");
                return;
            }
        }
    }
}

/// Sends `command` to `machine` under `request`, waiting up to [`PATIENCE`] for a machine that is
/// away to come back.
async fn call(
    commander: &Arc<Commander>,
    machine: &MachineId,
    request: RequestId,
    command: MachineCommand,
) -> Result<Reply, RpcError> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let mut changes = commander.link_changes();
        changes.borrow_and_update();
        match forward(
            commander,
            machine,
            request.clone(),
            command.clone(),
            Delivery::Now,
        )
        .await
        {
            Err(error) if error.code == ErrorCode::Unreachable && Instant::now() < deadline => {
                let _ = tokio::time::timeout_at(deadline.into(), changes.changed()).await;
            }
            other => return other,
        }
    }
}

fn step_id(current: &Move, step: &str) -> RequestId {
    RequestId(format!("{}/{step}", current.id))
}

async fn advance_to(
    commander: &Arc<Commander>,
    thread: &ThreadId,
    step: Step,
    change: impl FnOnce(&mut Move) + Send + 'static,
) -> Result<(), Stopped> {
    let thread = thread.clone();
    commander
        .with(move |inner| advance(&mut inner.core, &thread, step, change))
        .await?;
    Ok(())
}

async fn freeze(commander: &Arc<Commander>, found: &Row) -> Result<(), Stopped> {
    let current = &found.current;
    let command = MachineCommand::Transfer(Command::Freeze {
        thread: current.thread.clone(),
        transfer: current.id.clone(),
        to: current.to.clone(),
        interrupt: found.interrupt,
    });
    call(commander, &current.from, step_id(current, "freeze"), command)
        .await
        .map_err(|error| Stopped::Failed(error.message))?;
    advance_to(commander, &current.thread, Step::Exporting, |_| {}).await
}

async fn export(commander: &Arc<Commander>, found: &Row) -> Result<(), Stopped> {
    let current = &found.current;
    let command = MachineCommand::Transfer(Command::Export {
        thread: current.thread.clone(),
        transfer: current.id.clone(),
    });
    let reply = call(commander, &current.from, step_id(current, "export"), command)
        .await
        .map_err(|error| Stopped::Failed(error.message))?;
    let Reply::Transfer(exported @ TransferReply::Exported { .. }) = reply else {
        return Err(Stopped::Failed(format!(
            "{} answered the export with something else",
            current.from
        )));
    };
    let saved = serde_json::to_string(&exported).map_err(|e| Stopped::Broken(e.to_string()))?;
    let thread = current.thread.clone();
    commander
        .with(move |inner| -> crate::Result<()> {
            inner.core.conn().execute(
                "UPDATE transfer_moves SET exported = ?2 WHERE thread = ?1",
                params![thread.as_str(), saved],
            )?;
            advance(&mut inner.core, &thread, Step::Carrying, |_| {})?;
            Ok(())
        })
        .await?;
    Ok(())
}

/// The blobs the export named, with their sizes.
fn blobs_of(found: &Row) -> Result<Vec<(BlobId, u64)>, Stopped> {
    match &found.exported {
        Some(TransferReply::Exported {
            manifest,
            manifest_size,
            bundle,
            bundle_size,
        }) => {
            let mut blobs = vec![(manifest.clone(), *manifest_size)];
            if let Some(bundle) = bundle {
                blobs.push((bundle.clone(), *bundle_size));
            }
            Ok(blobs)
        }
        _ => Err(Stopped::Failed("the move lost what its export gave".into())),
    }
}

async fn carry(commander: &Arc<Commander>, found: &Row) -> Result<(), Stopped> {
    let current = &found.current;
    let store = commander.transfers().blobs.clone();
    for (blob, size) in blobs_of(found)? {
        if size > MAX_BLOB {
            return Err(Stopped::Failed(format!(
                "The move's files are {size} bytes, over the {MAX_BLOB}-byte limit."
            )));
        }
        let (fetched, wanted) = (store.clone(), blob.clone());
        if !tokio::task::spawn_blocking(move || fetched.has(&wanted))
            .await
            .unwrap_or(false)
        {
            with_patience(commander, &current.from, |link| {
                let store = store.clone();
                let blob = blob.clone();
                async move { store.fetch_from(&link, &blob, size).await }
            })
            .await?;
        }
        with_patience(commander, &current.to, |link| {
            let store = store.clone();
            let blob = blob.clone();
            async move { store.push_to(&link, &blob, size).await }
        })
        .await?;
    }
    advance_to(commander, &current.thread, Step::Importing, |_| {}).await
}

/// Runs `work` on `machine`'s link, again on its next link when one drops, for up to
/// [`PATIENCE`] in all.
async fn with_patience<F, Fut>(
    commander: &Arc<Commander>,
    machine: &MachineId,
    work: F,
) -> Result<(), Stopped>
where
    F: Fn(Link) -> Fut,
    Fut: std::future::Future<Output = Result<(), RpcError>>,
{
    let deadline = Instant::now() + PATIENCE;
    loop {
        let mut changes = commander.link_changes();
        changes.borrow_and_update();
        let error = match commander.linked(machine) {
            Some(linked) => match work(linked.link.clone()).await {
                Ok(()) => return Ok(()),
                Err(error) if linked.link.is_closed() => error,
                Err(error) => return Err(Stopped::Failed(error.message)),
            },
            None => RpcError::new(ErrorCode::Unreachable, format!("{machine} is offline.")),
        };
        if Instant::now() >= deadline {
            return Err(Stopped::Failed(error.message));
        }
        let _ = tokio::time::timeout_at(deadline.into(), changes.changed()).await;
    }
}

async fn import(commander: &Arc<Commander>, found: &Row) -> Result<(), Stopped> {
    let current = &found.current;
    let blobs = blobs_of(found)?;
    let command = MachineCommand::Transfer(Command::Import {
        transfer: current.id.clone(),
        from: current.from.clone(),
        manifest: blobs[0].0.clone(),
        bundle: blobs.get(1).map(|(blob, _)| blob.clone()),
    });
    let reply = call(commander, &current.to, step_id(current, "import"), command)
        .await
        .map_err(|error| Stopped::Failed(error.message))?;
    let Reply::Transfer(TransferReply::Imported { carried, note }) = reply else {
        return Err(Stopped::Failed(format!(
            "{} answered the import with something else",
            current.to
        )));
    };
    advance_to(commander, &current.thread, Step::Switching, move |current| {
        current.carried = Some(carried);
        current.note = note;
    })
    .await
}

async fn switch_over(commander: &Arc<Commander>, found: &Row) -> Result<(), Stopped> {
    let current = &found.current;
    let deadline = Instant::now() + MIRROR_WAIT;
    loop {
        let mut ingests = commander.ingests();
        ingests.borrow_and_update();
        let (thread, to) = (current.thread.clone(), current.to.clone());
        let switched = commander
            .with(move |inner| switch(&mut inner.core, &thread, &to))
            .await?;
        if switched.is_some() {
            commander
                .transfers()
                .moved
                .send_modify(|n| *n = n.wrapping_add(1));
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(Stopped::Failed(format!(
                "{} imported the thread, but it never reached the construct",
                current.to
            )));
        }
        let _ = tokio::time::timeout_at(deadline.into(), ingests.changed()).await;
    }
}

async fn release(commander: &Arc<Commander>, found: &Row) -> Result<(), Stopped> {
    let current = &found.current;
    let command = MachineCommand::Transfer(Command::Release {
        thread: current.thread.clone(),
        transfer: current.id.clone(),
    });
    // The thread runs on the destination already: the source lets go of its copy whenever it is
    // next online, through the outbox.
    let delivery = Delivery::WhenOnline { ttl: MAX_TTL };
    if let Err(error) = forward(
        commander,
        &current.from,
        step_id(current, "release"),
        command,
        delivery,
    )
    .await
    {
        tracing::warn!(thread = %current.thread, %error, "the source kept its copy of a thread that moved");
    }
    advance_to(commander, &current.thread, Step::Done, |_| {}).await
}

/// Puts the thread back as it was: the destination drops its copy, the source thaws, and the
/// move ends failed with `error`. Both go through the outbox when a machine is away.
async fn roll_back(commander: &Arc<Commander>, found: &Row, error: String) {
    let current = &found.current;
    let delivery = Delivery::WhenOnline { ttl: MAX_TTL };
    if current.step >= Step::Importing {
        let abandon = MachineCommand::Transfer(Command::Abandon {
            thread: current.thread.clone(),
            transfer: current.id.clone(),
        });
        if let Err(error) = forward(
            commander,
            &current.to,
            step_id(current, "abandon"),
            abandon,
            delivery,
        )
        .await
        {
            tracing::warn!(thread = %current.thread, %error, "the destination couldn't drop its copy");
        }
    }
    let thaw = MachineCommand::Transfer(Command::Thaw {
        thread: current.thread.clone(),
        transfer: current.id.clone(),
    });
    if let Err(error) = forward(commander, &current.from, step_id(current, "thaw"), thaw, delivery).await {
        tracing::warn!(thread = %current.thread, %error, "the source couldn't take its thread back yet");
    }
    let thread = current.thread.clone();
    let recorded = commander
        .with(move |inner| {
            advance(&mut inner.core, &thread, Step::Failed, |current| {
                current.error = Some(error);
            })
        })
        .await;
    if let Err(error) = recorded {
        tracing::error!(%error, "could not record a failed move");
    }
}

// Blobs on lanes, between the commander's store and a satellite's.
impl crate::blobs::Blobs {
    /// Fetches `blob` from the machine on `link` into this store, checking its size and hash.
    pub(crate) async fn fetch_from(&self, link: &Link, blob: &BlobId, size: u64) -> Result<(), RpcError> {
        let request = ftll_protocol::ClientRequest::new(
            RequestId(format!("blob-{}", random_hex())),
            Request::BlobGet { blob: blob.clone() },
        );
        let wait = BLOB_WAIT + Duration::from_secs(size / 1_000_000);
        let reply: Reply = tokio::time::timeout(wait, link.request(&request))
            .await
            .map_err(|_| RpcError::new(ErrorCode::Unreachable, "the machine didn't answer in time"))?
            .map_err(from_link)?;
        let Reply::Blob { ticket, size: sent } = reply else {
            return Err(internal(
                "the machine answered a blob request with something else",
            ));
        };
        if sent != size {
            return Err(internal(format!("blob {blob} is {sent} bytes, not {size}")));
        }
        let lane = link.accept_lane(&ticket).await.map_err(from_link)?;
        tokio::time::timeout(wait, self.take(lane, blob, size))
            .await
            .map_err(|_| RpcError::new(ErrorCode::Unreachable, "the blob took too long"))?
    }

    /// Sends `blob` from this store to the machine on `link`.
    pub(crate) async fn push_to(&self, link: &Link, blob: &BlobId, size: u64) -> Result<(), RpcError> {
        let file = tokio::fs::File::open(self.path(blob)).await.map_err(internal)?;
        let (ticket, pending) = link.open_lane(LaneKind::Blob, Some(size)).map_err(from_link)?;
        let request = ftll_protocol::ClientRequest::new(
            RequestId(format!("blob-{}", random_hex())),
            Request::BlobPut {
                blob: blob.clone(),
                size,
                ticket,
            },
        );
        let wait = BLOB_WAIT + Duration::from_secs(size / 1_000_000);
        let reply = link.request::<_, Reply>(&request);
        let send = async {
            let lane = pending.accepted().await?;
            crate::blobs::send_file(lane, file, size).await
        };
        // The reply decides: the machine may answer without reading (it has the blob already).
        let outcome = tokio::time::timeout(wait, async {
            tokio::select! {
                replied = reply => replied.map(|_| ()).map_err(from_link),
                _ = async {
                    if let Err(error) = send.await {
                        tracing::debug!(%error, "a blob's send ended early");
                    }
                    std::future::pending::<()>().await
                } => unreachable!(),
            }
        })
        .await;
        outcome.map_err(|_| RpcError::new(ErrorCode::Unreachable, "the blob took too long"))?
    }
}

fn from_link(error: LinkError) -> RpcError {
    match error {
        LinkError::Remote(error) => error,
        other if other.is_link_lost() => RpcError::new(ErrorCode::Unreachable, other.to_string()),
        other => internal(other),
    }
}
