//! One attached terminal in the app: its emulator, the thread that feeds it, and the snapshot
//! the view draws.
//!
//! Parsing runs on a thread of its own, never on the UI thread: a `cat` of a large file is
//! megabytes to parse, and a frame has 2 ms. The thread takes the attach's events, feeds the
//! emulator in slices of [`SLICE`] bytes under its lock (so the UI never waits on more than one
//! slice), sends the program's replies back, and wakes the app at most every [`WAKE`] while it
//! works. On the UI thread, [`Session::refresh`] copies only the rows the emulator says changed
//! into [`Screen`], which the view draws without touching the emulator.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ftll_client::{TerminalEvent, TerminalEvents, TerminalHandle};
use ftll_protocol::terminal::Size;

use super::emulator::{Cursor, Damage, Emulator, Modes, Row, Status};

/// Bytes parsed per hold of the emulator's lock.
pub const SLICE: usize = 16 * 1024;
/// How often a busy parse thread wakes the app.
const WAKE: Duration = Duration::from_millis(4);

/// What the view draws of one terminal, copied out of the emulator.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub size: Size,
    pub rows: Vec<Arc<Row>>,
    pub cursor: Option<Cursor>,
    pub selection: Vec<(u16, u16, u16)>,
    pub modes: Modes,
    pub status: Status,
    pub title: Option<String>,
    /// The tab's name from the machine: the command, or the shell.
    pub label: String,
    /// Lines scrolled back into history.
    pub offset: usize,
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            size: Size::new(0, 0),
            rows: Vec::new(),
            cursor: None,
            selection: Vec::new(),
            modes: Modes::default(),
            status: Status::default(),
            title: None,
            label: String::new(),
            offset: 0,
        }
    }
}

impl Screen {
    /// Takes what changed from `emu`. True when anything the view draws changed.
    fn update(&mut self, emu: &mut Emulator) -> bool {
        let damage = emu.damage();
        let size = emu.size();
        let mut changed = false;
        if size != self.size || self.rows.len() != size.rows as usize || damage == Damage::All {
            self.size = size;
            let rows: Vec<Arc<Row>> = (0..size.rows as usize).map(|r| Arc::new(emu.row(r))).collect();
            changed |= rows.iter().map(|r| r.hash).ne(self.rows.iter().map(|r| r.hash));
            self.rows = rows;
        } else if let Damage::Rows(lines) = damage {
            for line in lines {
                if line >= self.rows.len() {
                    continue;
                }
                let row = emu.row(line);
                if row.hash != self.rows[line].hash {
                    self.rows[line] = Arc::new(row);
                    changed = true;
                }
            }
        }
        let label = emu
            .info
            .as_ref()
            .map(|info| info.label.clone())
            .unwrap_or_default();
        let next = (
            emu.cursor(),
            emu.selection_spans(),
            emu.modes(),
            emu.status.clone(),
            emu.title.clone(),
            label,
            emu.offset(),
        );
        let now = (
            self.cursor,
            std::mem::take(&mut self.selection),
            self.modes,
            std::mem::take(&mut self.status),
            self.title.take(),
            std::mem::take(&mut self.label),
            self.offset,
        );
        changed |= next != now;
        (
            self.cursor,
            self.selection,
            self.modes,
            self.status,
            self.title,
            self.label,
            self.offset,
        ) = next;
        changed
    }
}

pub struct Session {
    emu: Arc<Mutex<Emulator>>,
    handle: Option<TerminalHandle>,
    /// Bumped by the parse thread after it fed something.
    fed: Arc<AtomicU64>,
    seen: u64,
    pub screen: Screen,
}

fn lock(emu: &Mutex<Emulator>) -> MutexGuard<'_, Emulator> {
    emu.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Session {
    /// A terminal fed by hand: scenes and tests.
    pub fn offline(size: Size) -> Self {
        let mut emu = Emulator::new(size);
        emu.status = Status::Running;
        let mut session = Self {
            emu: Arc::new(Mutex::new(emu)),
            handle: None,
            fed: Arc::default(),
            seen: 0,
            screen: Screen::default(),
        };
        session.refresh_now();
        session
    }

    /// An attached terminal: its events are parsed on a thread of its own, which calls `wake`
    /// when there is something new to draw.
    pub fn attach(
        handle: TerminalHandle,
        events: TerminalEvents,
        size: Size,
        wake: Option<rune::Waker>,
    ) -> Self {
        let emu = Arc::new(Mutex::new(Emulator::new(size)));
        let fed = Arc::new(AtomicU64::new(0));
        {
            let (emu, fed, replies) = (emu.clone(), fed.clone(), handle.clone());
            let _ = std::thread::Builder::new()
                .name("ftll-terminal".into())
                .spawn(move || parse(emu, events, replies, fed, wake));
        }
        let mut session = Self {
            emu,
            handle: Some(handle),
            fed,
            seen: 0,
            screen: Screen::default(),
        };
        session.refresh_now();
        session
    }

    /// Feeds output directly, as the parse thread would. For scenes and tests.
    pub fn feed(&mut self, bytes: &[u8]) {
        lock(&self.emu).feed(bytes);
        self.fed.fetch_add(1, Ordering::SeqCst);
    }

    /// Copies what changed into [`Session::screen`]. True when the view needs to draw again.
    pub fn refresh(&mut self) -> bool {
        let fed = self.fed.load(Ordering::SeqCst);
        if fed == self.seen {
            return false;
        }
        self.seen = fed;
        self.refresh_now()
    }

    /// As [`Session::refresh`], after a change made here (a selection, a scroll).
    pub fn refresh_now(&mut self) -> bool {
        let mut emu = lock(&self.emu);
        self.screen.update(&mut emu)
    }

    /// Runs `f` on the emulator, then refreshes the screen.
    pub fn with<T>(&mut self, f: impl FnOnce(&mut Emulator) -> T) -> T {
        let out = f(&mut lock(&self.emu));
        self.refresh_now();
        out
    }

    /// Sends input to the program, and brings the view back to the present.
    pub fn write(&mut self, bytes: Vec<u8>) {
        if self.screen.offset != 0 {
            self.with(Emulator::scroll_to_bottom);
        }
        if let Some(handle) = &self.handle {
            handle.write(bytes);
        }
    }

    /// Resizes the emulator here and the PTY on the machine.
    pub fn resize(&mut self, size: Size) {
        let changed = self.with(|emu| emu.resize(size));
        if changed && let Some(handle) = &self.handle {
            handle.resize(size);
        }
    }

    /// Stops the terminal on the machine.
    pub fn close(&self) {
        if let Some(handle) = &self.handle {
            handle.close();
        }
    }

    pub fn is_live(&self) -> bool {
        self.handle.is_some()
    }
}

fn parse(
    emu: Arc<Mutex<Emulator>>,
    mut events: TerminalEvents,
    handle: TerminalHandle,
    fed: Arc<AtomicU64>,
    wake: Option<rune::Waker>,
) {
    let notify = || {
        fed.fetch_add(1, Ordering::SeqCst);
        if let Some(wake) = &wake {
            wake();
        }
    };
    while let Some(first) = events.blocking_recv() {
        let mut woke = Instant::now();
        let mut next = Some(first);
        while let Some(event) = next.take() {
            apply(&emu, event, &handle);
            if woke.elapsed() >= WAKE {
                notify();
                woke = Instant::now();
            }
            next = events.try_recv().ok();
        }
        notify();
    }
}

fn apply(emu: &Mutex<Emulator>, event: TerminalEvent, handle: &TerminalHandle) {
    match event {
        TerminalEvent::Output(bytes) => {
            for slice in bytes.chunks(SLICE) {
                let replies = {
                    let mut emu = lock(emu);
                    emu.feed(slice);
                    emu.take_replies()
                };
                handle.write(replies);
            }
        }
        TerminalEvent::Reset { preamble } => {
            let mut emu = lock(emu);
            emu.reset();
            emu.feed(&preamble);
            // Replies to a replayed history's queries were answered long ago.
            emu.take_replies();
        }
        TerminalEvent::Attached(info) => {
            let mut emu = lock(emu);
            emu.status = match info.status {
                ftll_protocol::terminal::Status::Running => Status::Running,
                ftll_protocol::terminal::Status::Exited { code } => Status::Exited(code),
            };
            emu.info = Some(info);
        }
        TerminalEvent::Resized(size) => {
            lock(emu).resize(size);
        }
        TerminalEvent::Exited { code } => lock(emu).status = Status::Exited(code),
        TerminalEvent::Closed => lock(emu).status = Status::Closed,
        TerminalEvent::Failed(error) => lock(emu).status = Status::Failed(error.message),
        TerminalEvent::Detached => lock(emu).status = Status::Detached,
    }
}
