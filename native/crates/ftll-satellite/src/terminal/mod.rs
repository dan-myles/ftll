//! Integrated terminals: a PTY per terminal, started in its thread's workspace with the user's
//! login shell and environment.
//!
//! Terminals belong to the satellite, not to a link. They keep running with no app attached,
//! and keep the newest output ([`history`], bounded by lines and bytes) so an app that attaches
//! again gets what it missed. Each attach is one lane on that app's link ([`serve`]): output
//! frames one way, input bytes the other, so a terminal flooding output waits on its own lane's
//! credit and never holds up the link's chat traffic. A terminal stops when an app closes it,
//! when its thread is deleted, or when the satellite stops.
//!
//! - [`history`]: bounded output with offsets, and the modes trimmed output had set.
//! - [`pty`]: the PTY, its threads, and stopping everything it started.
//! - [`serve`]: requests, and an attach's lane.

pub mod history;
pub mod pty;
pub mod serve;

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use ftll_backend::Backend;
use ftll_protocol::terminal::{
    HISTORY_BYTES, HISTORY_LINES, MAX_COMMAND, MAX_PER_THREAD, MAX_TERMINALS, Open, Size, Status, TerminalId,
    TerminalInfo,
};
use ftll_protocol::{ErrorCode, RpcError, ThreadId};
use tokio::sync::{OnceCell, mpsc, watch};

use crate::orchestrator::{Orchestrator, internal, not_found};
pub use pty::Shell;

/// Deleted threads remembered, so a terminal opening while its thread is deleted stops.
const GONE: usize = 4096;

#[derive(Debug, Clone)]
pub struct Config {
    pub shell: Shell,
    pub history_bytes: usize,
    pub history_lines: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            shell: Shell::Login,
            history_bytes: HISTORY_BYTES,
            history_lines: HISTORY_LINES,
        }
    }
}

/// What subscribers watch: everything about a terminal that changes, but its output's bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// The offset after the newest output byte.
    pub end: u64,
    pub size: Size,
    /// Counts resizes, so a subscriber can tell one happened.
    pub resized: u64,
    pub status: Status,
    /// The reader saw the PTY close.
    pub reader_done: bool,
    pub closed: bool,
}

/// One terminal.
pub struct Term {
    pub info: Mutex<TerminalInfo>,
    pub history: Mutex<history::History>,
    pub state: watch::Sender<State>,
    running: Mutex<Option<Running>>,
}

/// What a running terminal holds until it stops.
struct Running {
    master: Box<dyn portable_pty::MasterPty + Send>,
    killer: Box<dyn portable_pty::ChildKiller + Send + Sync>,
    pid: Option<u32>,
    input: mpsc::Sender<Vec<u8>>,
}

fn failed(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Term {
    fn new(info: TerminalInfo, config: &Config) -> Self {
        let size = info.size;
        Self {
            info: Mutex::new(info),
            history: Mutex::new(history::History::new(config.history_bytes, config.history_lines)),
            state: watch::Sender::new(State {
                end: 0,
                size,
                resized: 0,
                status: Status::Running,
                reader_done: false,
                closed: false,
            }),
            running: Mutex::new(None),
        }
    }

    /// New output from the PTY.
    pub(crate) fn output(&self, bytes: &[u8]) {
        let end = {
            let mut history = lock(&self.history);
            history.push(bytes);
            history.end()
        };
        self.state.send_modify(|state| state.end = end);
    }

    pub fn info(&self) -> TerminalInfo {
        self.snapshot().0
    }

    /// The size in an attach reply and the resize count it covers.
    fn snapshot(&self) -> (TerminalInfo, u64) {
        let mut info = lock(&self.info).clone();
        let state = self.state.borrow();
        info.status = state.status;
        info.size = state.size;
        (info, state.resized)
    }

    /// Where input goes, while the terminal runs.
    pub(crate) fn input(&self) -> Option<mpsc::Sender<Vec<u8>>> {
        lock(&self.running).as_ref().map(|running| running.input.clone())
    }

    pub fn pid(&self) -> Option<u32> {
        lock(&self.running).as_ref().and_then(|running| running.pid)
    }

    pub(crate) fn resize(&self, size: Size) -> Result<(), RpcError> {
        if !size.valid() {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                "that terminal size is out of range",
            ));
        }
        // Serialize the PTY change and its publication across competing clients.
        let mut info = lock(&self.info);
        if info.size == size {
            return Ok(());
        }
        if let Some(running) = lock(&self.running).as_ref() {
            pty::resize(running.master.as_ref(), size).map_err(failed)?;
        }
        info.size = size;
        self.state.send_modify(|state| {
            state.size = size;
            state.resized += 1;
        });
        Ok(())
    }

    /// Asks the program in front to draw itself again.
    pub(crate) fn redraw(&self) {
        let foreground = lock(&self.running)
            .as_ref()
            .and_then(|running| pty::foreground(running.master.as_ref()));
        pty::redraw(foreground);
    }

    /// Stops the terminal's processes. Subscribers hear [`ftll_protocol::terminal::Frame::Closed`].
    pub(crate) fn close(self: &Arc<Self>) {
        self.state.send_modify(|state| state.closed = true);
        if let Some(running) = lock(&self.running).take() {
            drop(running.input);
            pty::stop(running.pid, Some(running.master), running.killer, self.clone());
        }
    }
}

type Key = (ThreadId, TerminalId);
/// A terminal by key: set once its PTY started. Concurrent opens of one key share the start.
type Slot = Arc<OnceCell<Arc<Term>>>;

#[derive(Default)]
struct Map {
    slots: BTreeMap<Key, Slot>,
    gone: HashSet<ThreadId>,
    gone_order: VecDeque<ThreadId>,
}

impl Map {
    fn bury(&mut self, thread: &ThreadId) {
        if self.gone.insert(thread.clone()) {
            self.gone_order.push_back(thread.clone());
            while self.gone_order.len() > GONE {
                if let Some(old) = self.gone_order.pop_front() {
                    self.gone.remove(&old);
                }
            }
        }
    }
}

#[derive(Default)]
struct Inner {
    config: Mutex<Config>,
    map: Mutex<Map>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        let slots = std::mem::take(&mut lock(&self.map).slots);
        for term in slots.values().filter_map(|slot| slot.get()) {
            term.close();
        }
    }
}

/// Every terminal on this satellite.
#[derive(Clone, Default)]
pub struct Terminals {
    inner: Arc<Inner>,
}

impl Terminals {
    pub fn configure(&self, config: Config) {
        *lock(&self.inner.config) = config;
    }

    fn config(&self) -> Config {
        lock(&self.inner.config).clone()
    }

    /// The terminal `id` of `thread`, starting it with `open` in the folder `dir` resolves when
    /// there is none. Two opens of one id start one terminal.
    pub(crate) async fn get_or_open(
        &self,
        thread: &ThreadId,
        id: &TerminalId,
        open: Option<Open>,
        size: Size,
        dir: impl Future<Output = Result<PathBuf, RpcError>>,
    ) -> Result<Arc<Term>, RpcError> {
        if !size.valid() {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                "that terminal size is out of range",
            ));
        }
        if let Some(command) = open.as_ref().and_then(|open| open.command.as_ref())
            && (command.len() > MAX_COMMAND || command.contains('\0'))
        {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                format!("a terminal's command may be at most {MAX_COMMAND} bytes, with no NUL"),
            ));
        }
        let key = (thread.clone(), id.clone());
        let slot = {
            let mut map = lock(&self.inner.map);
            if map.gone.contains(thread) {
                return Err(not_found(format!("thread {thread}")));
            }
            match map.slots.get(&key) {
                Some(slot) => slot.clone(),
                None if open.is_none() => return Err(not_found(format!("terminal {id}"))),
                None => {
                    let here = map.slots.keys().filter(|(t, _)| t == thread).count();
                    if here >= MAX_PER_THREAD {
                        return Err(RpcError::new(
                            ErrorCode::Conflict,
                            format!("a thread may have at most {MAX_PER_THREAD} terminals"),
                        ));
                    }
                    if map.slots.len() >= MAX_TERMINALS {
                        return Err(RpcError::new(
                            ErrorCode::Conflict,
                            format!("this machine may have at most {MAX_TERMINALS} terminals"),
                        ));
                    }
                    let slot = Slot::default();
                    map.slots.insert(key.clone(), slot.clone());
                    slot
                }
            }
        };
        let config = self.config();
        let started = slot
            .get_or_try_init(|| async {
                let Some(open) = open else {
                    return Err(not_found(format!("terminal {id}")));
                };
                let dir = dir.await?;
                start(thread, id, open, size, dir, config).await
            })
            .await
            .cloned();
        let term = match started {
            Ok(term) => term,
            Err(error) => {
                let mut map = lock(&self.inner.map);
                if map
                    .slots
                    .get(&key)
                    .is_some_and(|s| Arc::ptr_eq(s, &slot) && s.get().is_none())
                {
                    map.slots.remove(&key);
                }
                return Err(error);
            }
        };
        // Closed, or its thread deleted, while it started: it must not outlive that.
        let kept = {
            let map = lock(&self.inner.map);
            !map.gone.contains(thread) && map.slots.get(&key).is_some_and(|s| Arc::ptr_eq(s, &slot))
        };
        if !kept {
            term.close();
            return Err(not_found(format!("terminal {id}")));
        }
        Ok(term)
    }

    pub(crate) fn get(&self, thread: &ThreadId, id: &TerminalId) -> Option<Arc<Term>> {
        let map = lock(&self.inner.map);
        map.slots.get(&(thread.clone(), id.clone()))?.get().cloned()
    }

    /// Stops and forgets one terminal. One already gone is fine.
    pub fn close(&self, thread: &ThreadId, id: &TerminalId) {
        let slot = lock(&self.inner.map).slots.remove(&(thread.clone(), id.clone()));
        if let Some(term) = slot.as_ref().and_then(|slot| slot.get()) {
            term.close();
        }
    }

    /// Commit a project move only while no terminal is running or even starting. A new
    /// open cannot slip in between the last check and retirement of the old thread id.
    pub(crate) fn retire_idle<T>(
        &self,
        thread: &ThreadId,
        commit: impl FnOnce() -> Result<T, RpcError>,
    ) -> Result<T, RpcError> {
        let mut map = lock(&self.inner.map);
        if map.slots.keys().any(|(owner, _)| owner == thread) {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                "Close this thread's terminals before moving it.",
            ));
        }
        let result = commit()?;
        map.bury(thread);
        Ok(result)
    }

    /// Stops every terminal of a deleted thread, and any that starts for it later.
    pub fn close_thread(&self, thread: &ThreadId) {
        let closing: Vec<Slot> = {
            let mut map = lock(&self.inner.map);
            map.bury(thread);
            let keys: Vec<Key> = map.slots.keys().filter(|(t, _)| t == thread).cloned().collect();
            keys.iter().filter_map(|key| map.slots.remove(key)).collect()
        };
        for term in closing.iter().filter_map(|slot| slot.get()) {
            term.close();
        }
    }

    /// The thread's terminals, oldest first.
    pub fn list(&self, thread: &ThreadId) -> Vec<TerminalInfo> {
        let map = lock(&self.inner.map);
        let mut terminals: Vec<TerminalInfo> = map
            .slots
            .iter()
            .filter(|((t, _), _)| t == thread)
            .filter_map(|(_, slot)| slot.get())
            .map(|term| term.info())
            .collect();
        terminals.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        terminals
    }

    /// How many terminals run, across threads.
    pub fn count(&self) -> usize {
        lock(&self.inner.map).slots.len()
    }
}

/// The longest label a tab gets from a command.
const LABEL: usize = 48;

async fn start(
    thread: &ThreadId,
    id: &TerminalId,
    open: Open,
    size: Size,
    dir: PathBuf,
    config: Config,
) -> Result<Arc<Term>, RpcError> {
    let label = open.command.as_deref().map(|command| {
        let line = command.lines().next().unwrap_or_default().trim();
        match line.char_indices().nth(LABEL) {
            Some((at, _)) => format!("{}…", &line[..at]),
            None => line.to_owned(),
        }
    });
    let info = TerminalInfo {
        thread: thread.clone(),
        id: id.clone(),
        label: label.clone().unwrap_or_default(),
        cwd: dir.to_string_lossy().into_owned(),
        size,
        status: Status::Running,
        command: open.command.clone(),
        created_at: crate::store::now(),
    };
    let term = Arc::new(Term::new(info, &config));
    let spawned = {
        let term = term.clone();
        let shell = config.shell.clone();
        tokio::task::spawn_blocking(move || pty::spawn(&shell, &dir, size, term))
            .await
            .map_err(failed)?
            .map_err(failed)?
    };
    if label.is_none() {
        lock(&term.info).label = spawned.label.clone();
    }
    if let Some(command) = &open.command {
        // Typed into the shell, which reads it once it has started.
        let _ = spawned.input.send(format!("{command}\r").into_bytes()).await;
    }
    *lock(&term.running) = Some(Running {
        master: spawned.master,
        killer: spawned.killer,
        pid: spawned.pid,
        input: spawned.input,
    });
    tracing::info!(%thread, terminal = %id, pid = ?term.pid(), "started a terminal");
    Ok(term)
}

impl<B: Backend> Orchestrator<B> {
    /// The folder a thread's terminals start in: its workspace, symlinks resolved, refused if a
    /// symlink was swapped in since the thread recorded it.
    pub(crate) async fn terminal_dir(&self, thread: &ThreadId) -> Result<PathBuf, RpcError> {
        let id = thread.clone();
        let (thread, project) = self
            .read(move |store| -> crate::store::Result<_> {
                let Some(thread) = store.thread(&id)? else {
                    return Ok(None);
                };
                let project = store.project(&thread.project)?;
                Ok(project.map(|p| (thread, p)))
            })
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found(format!("thread {thread}")))?;
        let (recorded, checked) = match &thread.workspace {
            Some(workspace) => (workspace.path.clone(), true),
            None => (project.path.clone(), false),
        };
        let gone = || RpcError::new(ErrorCode::NotFound, format!("The folder {recorded} is gone"));
        let dir = tokio::fs::canonicalize(&recorded).await.map_err(|_| gone())?;
        if checked && dir != Path::new(&recorded) {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                format!("{recorded} no longer resolves to itself; FTLL won't start a terminal there"),
            ));
        }
        if !tokio::fs::metadata(&dir).await.map_err(|_| gone())?.is_dir() {
            return Err(gone());
        }
        Ok(dir)
    }
}
