//! The right panel's Terminal tab: a thread's terminals, as tabs, each split into panes.
//!
//! Terminals run on the thread's machine (`ftll-satellite`'s `terminal`); here they are drawn
//! and typed into, through `ftll-client`. Nothing here touches this machine.
//!
//! - [`emulator`]: the VT emulator, and the rows, cursor and selection the view reads.
//! - [`session`]: one attached terminal: its parse thread and the screen snapshot.
//! - [`keys`]: keys, pastes and the mouse as the bytes programs read.
//! - [`view`]: the tab strip, the split panes and the cell grid.
//! - [`scenes`]: snapshots for `--snap`.
//!
//! ⌘J (Ctrl+J elsewhere) toggles the panel. In a terminal, use ⌘ on macOS and Ctrl+Shift
//! elsewhere with T or N for a tab, W to close, C to copy, V to paste and D to split beside.
//! Split below with ⇧⌘D or Ctrl+Shift+E. Cycle tabs with ⇧⌘[ and ⇧⌘] or Ctrl+Alt+[ and
//! Ctrl+Alt+]. Shift+PageUp and Shift+PageDown scroll through history.

use crate::i18n::Translate;
pub mod emulator;
pub mod keys;
pub mod scenes;
pub mod session;
pub mod view;

use std::collections::{BTreeMap, HashMap};

use ftll_client::TerminalSpec;
use ftll_protocol::terminal::{Open, Size, TerminalId, TerminalInfo};
use ftll_protocol::{RpcError, ThreadId};
use rune::Tx;

use crate::app::State;
use crate::git::Tab as PanelTab;
pub use session::Session;

/// The most of a terminal excerpt the composer takes, in characters.
pub const EXCERPT: usize = 8 * 1024;

/// A pane's id, unique in the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PaneId(pub u64);

/// How a split lays out its two sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dir {
    /// Side by side.
    Across,
    /// One above the other.
    Down,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Leaf(PaneId),
    Split {
        dir: Dir,
        first: Box<Node>,
        second: Box<Node>,
    },
}

impl Node {
    fn panes(&self, out: &mut Vec<PaneId>) {
        match self {
            Node::Leaf(pane) => out.push(*pane),
            Node::Split { first, second, .. } => {
                first.panes(out);
                second.panes(out);
            }
        }
    }

    /// Splits `pane` in two, `added` going after it.
    fn split(&mut self, pane: PaneId, dir: Dir, added: PaneId) -> bool {
        match self {
            Node::Leaf(at) if *at == pane => {
                *self = Node::Split {
                    dir,
                    first: Box::new(Node::Leaf(pane)),
                    second: Box::new(Node::Leaf(added)),
                };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { first, second, .. } => {
                first.split(pane, dir, added) || second.split(pane, dir, added)
            }
        }
    }

    /// Takes `pane` out, its sibling taking the split's place. `None` when nothing is left.
    fn remove(self, pane: PaneId) -> Option<Node> {
        match self {
            Node::Leaf(at) if at == pane => None,
            leaf @ Node::Leaf(_) => Some(leaf),
            Node::Split { dir, first, second } => match (first.remove(pane), second.remove(pane)) {
                (Some(first), Some(second)) => Some(Node::Split {
                    dir,
                    first: Box::new(first),
                    second: Box::new(second),
                }),
                (Some(one), None) | (None, Some(one)) => Some(one),
                (None, None) => None,
            },
        }
    }
}

/// One tab: panes in a split tree, one of them focused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermTab {
    /// The first pane's unique id stays with the tab even after that pane closes.
    id: PaneId,
    pub root: Node,
    pub focus: PaneId,
    /// Show the focused pane at full size without detaching any of its siblings.
    maximized: bool,
}

impl TermTab {
    /// The top strip doubles as the first visible pane's header.
    fn first_visible(&self) -> PaneId {
        if self.maximized {
            return self.focus;
        }
        let mut node = &self.root;
        loop {
            match node {
                Node::Leaf(id) => return *id,
                Node::Split { first, .. } => node = first,
            }
        }
    }

    pub fn panes(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        self.root.panes(&mut out);
        out
    }
}

pub struct Pane {
    pub id: PaneId,
    pub terminal: TerminalId,
    pub session: Session,
    /// A press that may start a selection: where, in cells.
    pub(crate) pressed: Option<(usize, usize)>,
    /// Wheel travel not yet a whole line.
    pub(crate) wheel: f32,
}

/// One thread's terminals.
#[derive(Default)]
pub struct Group {
    pub tabs: Vec<TermTab>,
    active: Option<PaneId>,
    pub panes: BTreeMap<PaneId, Pane>,
    /// The machine's list of the thread's terminals, on its way.
    listing: Option<ftll_client::TerminalList>,
    /// The list came back (or there is no machine to ask).
    pub loaded: bool,
}

impl Group {
    pub fn tab(&self) -> Option<&TermTab> {
        let id = self.active?;
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn focused(&self) -> Option<&Pane> {
        self.panes.get(&self.tab()?.focus)
    }

    fn next_id(&self) -> TerminalId {
        let n = self
            .panes
            .values()
            .filter_map(|p| p.terminal.as_str().strip_prefix("term-")?.parse::<u32>().ok())
            .max()
            .unwrap_or(0);
        TerminalId::parse(&format!("term-{}", n + 1)).expect("a terminal id")
    }
}

/// Every thread's terminals the app holds.
#[derive(Default)]
pub struct Terminals {
    pub threads: HashMap<ThreadId, Group>,
    next_pane: u64,
    waker: Option<rune::Waker>,
    /// The size new terminals start at: the last pane's.
    pub size: Option<Size>,
    /// Polls that found something to draw, for tests that count them (S5): counted where they
    /// happen, since the app's poll and a test's can both poll in one frame.
    #[cfg(test)]
    pub(crate) changes: u64,
}

impl Terminals {
    pub fn set_waker(&mut self, waker: rune::Waker) {
        self.waker = Some(waker);
    }

    fn pane_id(&mut self) -> PaneId {
        self.next_pane += 1;
        PaneId(self.next_pane)
    }

    /// The pane with key `pane` in any thread.
    pub fn pane_mut(&mut self, pane: PaneId) -> Option<&mut Pane> {
        self.threads.values_mut().find_map(|g| g.panes.get_mut(&pane))
    }

    pub fn pane(&self, pane: PaneId) -> Option<&Pane> {
        self.threads.values().find_map(|g| g.panes.get(&pane))
    }

    /// Adds a pane fed by hand, for scenes and tests: a new tab, or a split of the focused pane.
    pub fn add_offline(&mut self, thread: &ThreadId, size: Size, split: Option<Dir>) -> PaneId {
        let id = self.pane_id();
        let group = self.threads.entry(thread.clone()).or_default();
        group.loaded = true;
        let terminal = group.next_id();
        let pane = Pane {
            id,
            terminal,
            session: Session::offline(size),
            pressed: None,
            wheel: 0.0,
        };
        group.panes.insert(id, pane);
        place(group, id, split);
        id
    }
}

/// Puts pane `id` in a new tab, or beside the focused pane.
fn place(group: &mut Group, id: PaneId, split: Option<Dir>) {
    if let Some(dir) = split
        && let Some(tab) = group.tabs.iter_mut().find(|t| Some(t.id) == group.active)
    {
        tab.maximized = false;
        tab.root.split(tab.focus, dir, id);
        tab.focus = id;
    } else {
        group.tabs.push(TermTab {
            id,
            root: Node::Leaf(id),
            focus: id,
            maximized: false,
        });
        group.active = Some(id);
    }
}

/// The view key of pane `pane`, for focus.
pub fn pane_key(pane: PaneId) -> String {
    format!("terminal-pane-{}", pane.0)
}

impl State {
    fn terminal_thread(&self) -> Option<ThreadId> {
        self.selected.clone()
    }

    /// Attaches pane after pane: a new terminal (`open`), or one the machine already has.
    fn terminal_attach(
        &mut self,
        thread: &ThreadId,
        terminal: Option<TerminalId>,
        split: Option<Dir>,
    ) -> Option<PaneId> {
        let outbox = self.outbox.clone()?;
        let size = self.terminal.size.unwrap_or(Size::new(80, 24));
        let group = self.terminal.threads.entry(thread.clone()).or_default();
        let (id, open) = match terminal {
            Some(id) => (id, None),
            None => (group.next_id(), Some(Open::default())),
        };
        let (handle, events) = outbox.terminal(TerminalSpec {
            thread: thread.clone(),
            id: id.clone(),
            size,
            open,
        })?;
        let waker = self.terminal.waker.clone();
        let pane = self.terminal.pane_id();
        let group = self.terminal.threads.get_mut(thread).expect("made above");
        group.panes.insert(
            pane,
            Pane {
                id: pane,
                terminal: id,
                session: Session::attach(handle, events, size, waker),
                pressed: None,
                wheel: 0.0,
            },
        );
        place(group, pane, split);
        Some(pane)
    }

    /// A new terminal in a new tab of the selected thread.
    pub fn terminal_new(&mut self, tx: &mut Tx) {
        self.terminal_open(None, tx);
    }

    /// A new terminal beside the focused one.
    pub fn terminal_split(&mut self, dir: Dir, tx: &mut Tx) {
        self.terminal_open(Some(dir), tx);
    }

    fn terminal_open(&mut self, split: Option<Dir>, tx: &mut Tx) {
        let Some(thread) = self.terminal_thread() else {
            return;
        };
        if self.outbox.is_none() {
            self.notice = Some(self.tr("Not connected to this machine yet.").into());
            return;
        }
        let split = split.filter(|_| {
            self.terminal
                .threads
                .get(&thread)
                .is_some_and(|g| g.tab().is_some())
        });
        if let Some(pane) = self.terminal_attach(&thread, None, split) {
            if split.is_none() {
                tx.scroll_into_view(format!("terminal-tab-{}", pane.0));
            }
            tx.focus(pane_key(pane), false);
        }
    }

    /// Closes the focused pane, stopping its terminal on the machine.
    pub fn terminal_close(&mut self, tx: &mut Tx) {
        let Some(thread) = self.terminal_thread() else {
            return;
        };
        let Some(group) = self.terminal.threads.get_mut(&thread) else {
            return;
        };
        let Some(pane) = group.tab().map(|t| t.focus) else {
            return;
        };
        if let Some(p) = group.panes.get(&pane) {
            p.session.close();
        }
        drop_pane(group, pane);
        if let Some(focus) = group.tab().map(|t| t.focus) {
            tx.focus(pane_key(focus), false);
        }
    }

    /// The next (`1`) or previous (`-1`) tab.
    pub fn terminal_cycle(&mut self, step: isize, tx: &mut Tx) {
        let Some(thread) = self.terminal_thread() else {
            return;
        };
        let Some(group) = self.terminal.threads.get_mut(&thread) else {
            return;
        };
        let Some(index) = group.tabs.iter().position(|tab| Some(tab.id) == group.active) else {
            return;
        };
        let next = (index as isize + step).rem_euclid(group.tabs.len() as isize) as usize;
        let tab = &group.tabs[next];
        group.active = Some(tab.id);
        tx.scroll_into_view(format!("terminal-tab-{}", tab.id.0));
        tx.focus(pane_key(tab.focus), false);
    }

    fn terminal_show_tab(&mut self, id: PaneId, tx: &mut Tx) {
        if let Some(thread) = &self.selected
            && let Some(group) = self.terminal.threads.get_mut(thread)
            && let Some(tab) = group.tabs.iter().find(|t| t.id == id)
        {
            group.active = Some(id);
            tx.scroll_into_view(format!("terminal-tab-{}", tab.id.0));
            tx.focus(pane_key(tab.focus), false);
        }
    }

    /// Shows the Terminal tab focused, or hides the panel when it is showing.
    pub fn terminal_toggle(&mut self, tx: &mut Tx) {
        if self.selected.is_none() {
            return;
        }
        if self.git.open && self.git.tab == PanelTab::Terminal {
            self.git.open = false;
            return;
        }
        self.git.open = true;
        self.git.tab = PanelTab::Terminal;
        let focus = self
            .terminal_thread()
            .and_then(|t| self.terminal.threads.get(&t))
            .and_then(|g| g.tab().map(|t| t.focus));
        if let Some(focus) = focus {
            tx.focus(pane_key(focus), false);
        }
    }

    /// Brings the focused pane's selection along with the next message, as a context chip (U6).
    pub fn terminal_excerpt(&mut self) {
        let Some(thread) = self.terminal_thread() else {
            return;
        };
        let Some(group) = self.terminal.threads.get_mut(&thread) else {
            return;
        };
        let Some(focus) = group.tab().map(|t| t.focus) else {
            return;
        };
        let Some(pane) = group.panes.get_mut(&focus) else {
            return;
        };
        let Some(text) = pane.session.with(|e| e.selection_text()) else {
            return;
        };
        let excerpt: String = text.chars().take(EXCERPT).collect();
        pane.session.with(|e| e.clear_selection());
        self.add_context(crate::composer::context::Source::Terminal, excerpt);
    }

    fn terminal_maximize(&mut self, pane: PaneId, tx: &mut Tx) {
        if let Some(group) = self
            .selected
            .as_ref()
            .and_then(|thread| self.terminal.threads.get_mut(thread))
            && let Some(tab) = group.tabs.iter_mut().find(|t| Some(t.id) == group.active)
            && matches!(tab.root, Node::Split { .. })
            && tab.panes().contains(&pane)
        {
            tab.focus = pane;
            tab.maximized = !tab.maximized;
            tx.focus(pane_key(pane), false);
        }
    }

    pub fn terminal_focus(&mut self, pane: PaneId) {
        for group in self.terminal.threads.values_mut() {
            if let Some(tab) = group.tabs.iter_mut().find(|t| t.panes().contains(&pane)) {
                tab.focus = pane;
            }
        }
    }

    /// A late list or script reply may add tabs while the user is typing.
    /// Preserve an existing selection. A fresh list still opens on its last tab.
    fn attach_in_background(&mut self, thread: &ThreadId, terminals: impl IntoIterator<Item = TerminalId>) {
        let selected = self.terminal.threads.get(thread).and_then(|g| g.active);
        for terminal in terminals {
            self.terminal_attach(thread, Some(terminal), None);
        }
        if let Some(id) = selected
            && let Some(group) = self.terminal.threads.get_mut(thread)
        {
            group.active = Some(id);
        }
    }

    /// Takes what the machine said: the thread's terminals to attach, or none (open one).
    fn terminal_listed(&mut self, thread: ThreadId, listed: Result<Vec<TerminalInfo>, RpcError>) {
        let held: Vec<TerminalId> = self
            .terminal
            .threads
            .get(&thread)
            .map(|g| g.panes.values().map(|p| p.terminal.clone()).collect())
            .unwrap_or_default();
        let missing = listed
            .unwrap_or_default()
            .into_iter()
            .map(|info| info.id)
            .filter(|id| !held.contains(id));
        self.attach_in_background(&thread, missing);
        let empty = self
            .terminal
            .threads
            .get(&thread)
            .is_none_or(|g| g.tabs.is_empty());
        if empty {
            self.terminal_attach(&thread, None, None);
        }
    }
}

// Projects and scripts
impl State {
    /// Attach an existing script PTY for the output above the composer. Keep
    /// the user's current pane and let the Terminal tab list other PTYs later.
    pub(crate) fn terminal_adopt(&mut self, thread: &ThreadId, terminal: &TerminalId) {
        if let Some(group) = self.terminal.threads.get_mut(thread)
            && let Some(pane) = group.panes.values().find(|p| &p.terminal == terminal)
        {
            if !matches!(
                pane.session.screen.status,
                emulator::Status::Exited(_) | emulator::Status::Closed | emulator::Status::Failed(_)
            ) {
                return;
            }
            // Running the same script again reuses its terminal ID.
            let id = pane.id;
            drop_pane(group, id);
        }
        self.attach_in_background(thread, [terminal.clone()]);
    }

    /// Shows `terminal`'s tab focused, attaching it first when this app hasn't yet.
    pub(crate) fn terminal_reveal(&mut self, thread: &ThreadId, terminal: &TerminalId, tx: &mut Tx) {
        let pane = self
            .terminal
            .threads
            .get(thread)
            .and_then(|g| g.panes.values().find(|p| &p.terminal == terminal))
            .map(|p| p.id)
            .or_else(|| self.terminal_attach(thread, Some(terminal.clone()), None));
        let (Some(pane), Some(group)) = (pane, self.terminal.threads.get_mut(thread)) else {
            return;
        };
        if let Some(tab) = group.tabs.iter_mut().find(|t| t.panes().contains(&pane)) {
            group.active = Some(tab.id);
            tab.focus = pane;
            tx.focus(pane_key(pane), false);
        }
    }
}

/// Takes `pane` out of its tab (and the tab out, when it was the last).
fn drop_pane(group: &mut Group, pane: PaneId) {
    group.panes.remove(&pane);
    let Some(index) = group.tabs.iter().position(|t| t.panes().contains(&pane)) else {
        return;
    };
    let tab = group.tabs.remove(index);
    if let Some(root) = tab.root.remove(pane) {
        let focus = if tab.focus == pane {
            let mut left = Vec::new();
            root.panes(&mut left);
            left[0]
        } else {
            tab.focus
        };
        let maximized = tab.maximized && tab.focus != pane && matches!(root, Node::Split { .. });
        group.tabs.insert(
            index,
            TermTab {
                root,
                focus,
                maximized,
                ..tab
            },
        );
    } else if group.active == Some(tab.id) {
        // Only closing the selected tab chooses a neighbour.
        group.active = group.tabs.get(index).or_else(|| group.tabs.last()).map(|t| t.id);
    }
}

/// Starts loading the selected thread's terminals once its Terminal tab shows, takes finished
/// lists, refreshes screens with something new, and lets go of terminals that closed and of
/// threads that are gone. True when anything drawn changed.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = false;
    // The Terminal tab showing a thread whose terminals aren't loaded: ask the machine.
    if s.git.open
        && s.git.tab == PanelTab::Terminal
        && let Some(thread) = s.selected.clone()
    {
        let group = s.terminal.threads.entry(thread.clone()).or_default();
        if !group.loaded && group.listing.is_none() {
            match s.outbox.as_ref().and_then(|o| o.terminals(thread.clone())) {
                Some(listing) => group.listing = Some(listing),
                None => group.loaded = true,
            }
        }
    }
    let mut answered = Vec::new();
    for (thread, group) in &mut s.terminal.threads {
        if let Some(listing) = &mut group.listing {
            match listing.try_recv() {
                Ok(listed) => {
                    group.listing = None;
                    group.loaded = true;
                    answered.push((thread.clone(), listed));
                }
                Err(ftll_client::terminal::TryRecvError::Empty) => {}
                Err(ftll_client::terminal::TryRecvError::Closed) => {
                    group.listing = None;
                    group.loaded = true;
                    answered.push((thread.clone(), Ok(Vec::new())));
                }
            }
        }
    }
    for (thread, listed) in answered {
        let initial = s.terminal.threads[&thread].active.is_none();
        s.terminal_listed(thread.clone(), listed);
        // A delayed list mustn't take focus back from the draft or a script.
        if initial
            && s.git.open
            && s.git.tab == PanelTab::Terminal
            && s.selected.as_ref() == Some(&thread)
            && let Some(focus) = s
                .terminal
                .threads
                .get(&thread)
                .and_then(|g| g.tab().map(|t| t.focus))
        {
            tx.focus(pane_key(focus), false);
        }
        changed = true;
    }
    for (thread, group) in &mut s.terminal.threads {
        let mut closed = Vec::new();
        for pane in group.panes.values_mut() {
            changed |= pane.session.refresh();
            if pane.session.screen.status == emulator::Status::Closed {
                closed.push(pane.id);
            }
        }
        let tabs = group.tabs.len();
        for pane in closed {
            drop_pane(group, pane);
            changed = true;
        }
        if group.tabs.len() < tabs
            && s.git.open
            && s.git.tab == PanelTab::Terminal
            && s.selected.as_ref() == Some(thread)
        {
            tx.animated();
        }
    }
    // A deleted thread's terminals stopped on the machine; their panes go too.
    if s.store.shell.seq.is_some() && !s.terminal.threads.is_empty() {
        let before = s.terminal.threads.len();
        let shell = &s.store.shell;
        s.terminal
            .threads
            .retain(|thread, _| shell.thread(thread).is_some());
        changed |= s.terminal.threads.len() != before;
    }
    #[cfg(test)]
    {
        s.terminal.changes += u64::from(changed);
    }
    changed
}

#[cfg(test)]
mod tests;
