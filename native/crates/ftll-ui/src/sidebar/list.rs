//! The sidebar's list, virtualised: with 10,000 threads an overlay frame took ~690 ms (U1),
//! because the sidebar built and drew every row whatever was open.
//!
//! [`Index`] flattens what [`Layout`] lists (headings, swarms, project headers, thread rows) into
//! one row per entry, with a key and a known height each. It is built once per change to what
//! the list holds ([`structure`]: the shell's seq, the folds, the grouping, the view) and shared
//! from there, so selecting, hovering or opening an overlay never re-sorts the threads. Rune's
//! `virtual_rows` builds only the rows in view and a margin, maps the scroll offset to rows from
//! the known heights, keeps the reader's row in place when rows come or go above it, and reveals
//! the selected row when the selection moves.

use crate::i18n::Translate;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use ftll_client::{Topic, Update};
use ftll_protocol::{Event, ProjectId, Shelf, StreamItem, Thread, ThreadId, ThreadStatus};
use rune::{El, GrowthSpec, col, memo};

use super::layout::{self, Fold, Grouping, Head, Layout};
use super::{Glance, Section, View, orchestrators, projects, threads};
use crate::app::State;
use crate::copy;
use crate::theme::{self, Theme, size, space, text};

/// One row of the list.
#[derive(Debug, Clone)]
pub enum Item {
    /// A section's heading (Swarms, Threads), `first` when nothing is above it.
    Heading {
        section: Section,
        count: usize,
        first: bool,
    },
    /// A swarm, by its place in `State::orchestrators`.
    Swarm(usize),
    /// "Press + to add a repo."
    NoProjects,
    /// A group's header, by its place in [`Index::heads`].
    Header { head: usize, first: bool },
    /// A thread, by its place in the shell's threads, and its place in its section (for
    /// dragging to reorder).
    Thread { at: usize, section: usize, index: usize },
    /// The Inbox's swarms heading. The Inbox lists everything waiting on you: swarms with steps
    /// that wait first, then the threads that wait on you or failed, under their projects'
    /// headers, newest first within each.
    InboxSwarms,
    /// The Inbox's header for a project's threads.
    InboxHeader { project: ProjectId, name: String },
    /// "Nothing waits on you."
    InboxEmpty,
    // Outbox and the decision queue: with a commander's queue, the Inbox lists its entries (the
    // catch-up brief first), then the threads that failed.
    /// The catch-up brief.
    QueueBrief,
    /// A decision, by its place in the queue's entries.
    QueueEntry(usize),
    /// The heading over the failed threads.
    InboxFailed,
}

/// The list, flattened: built from [`Layout`] once per change to what it holds.
#[derive(Debug, Default, Clone)]
pub struct Index {
    pub items: Vec<Item>,
    pub keys: Vec<String>,
    /// Each draggable section's thread ids, in order.
    pub sections: Vec<Rc<[ThreadId]>>,
    pub heads: Vec<layout::GroupHead>,
    /// A parent and its side chats move as a unit, never as a single sorted row.
    families: std::collections::HashSet<ThreadId>,
    /// Every listed thread in order, for keyboard steps and jump-to-N.
    pub order: Vec<ThreadId>,
    /// The threads waiting on you (an approval or an answer; not a failure), newest first, by place
    /// in the shell's threads: with the swarms that wait, the one count the rail's badge, the dock's
    /// badge and the home's headline show ([`waiting_on_you`]).
    pub waiting: Vec<usize>,
    /// The folds at the foot, by place in the shell's threads.
    pub snoozed: Vec<usize>,
    pub settled: Vec<usize>,
    pub(super) archived: usize,
    /// What it was built from ([`structure`]).
    pub version: u64,
    /// The last change to row keys. A row can gain a second line without moving.
    pub(super) keys_version: u64,
    /// The Inbox's decision rows change independently of the threads below them.
    queue_version: u64,
    /// Each thread row's height without a drag's drop line, found once when the list is built:
    /// Rune asks every row's height whenever the rows change, and a moved row keeps its own.
    pub heights: Vec<f32>,
}

/// Each row's height as [`Index::heights`] keeps it: a thread row's, 0 for the others.
fn heights(s: &State, items: &[Item]) -> Vec<f32> {
    items
        .iter()
        .map(|item| match *item {
            Item::Thread { at, .. } => s
                .store
                .shell
                .threads
                .get(at)
                .map_or(0.0, |t| threads::row_height(s, t)),
            _ => 0.0,
        })
        .collect()
}

/// The cached index and the structure it was built for, and a count of the shell's changes that
/// may move the list's rows ([`Keep`]).
#[derive(Debug, Default)]
pub struct Cache {
    index: RefCell<Option<Rc<Index>>>,
    changes: Cell<u64>,
    moves: Cell<u64>,
    /// Bound the work of finding and remapping positions between reads,
    /// then let the next reader build once for the rest of the burst.
    pending_moves: Cell<usize>,
    /// Whether the sidebar viewport most recently reported its top edge.
    pub(crate) at_top: Rc<Cell<bool>>,
}

impl Cache {
    /// How many shell changes have moved the list's structure so far.
    pub fn changes(&self) -> u64 {
        self.changes.get()
    }

    /// How many of those changes moved a thread's row in the list instead of building it again.
    pub fn moves(&self) -> u64 {
        self.moves.get()
    }
}

/// What decides the list's rows: everything but selection, hover, drags and overlays. O(1) in the
/// number of threads: the shell's changes count moves with every change that may move a row.
pub fn structure(s: &State) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let (shell, sidebar) = (&s.store.shell, &s.sidebar);
    sidebar.filtering().then_some(&sidebar.filter.text).hash(&mut h);
    (
        sidebar.list.changes.get(),
        sidebar.limit_revision,
        shell.threads.len(),
        shell.projects.len(),
    )
        .hash(&mut h);
    let mut collapsed: Vec<&ProjectId> = sidebar.collapsed.iter().collect();
    collapsed.sort();
    let mut folds: Vec<String> = sidebar.open_folds.iter().map(|f| format!("{f:?}")).collect();
    folds.sort();
    let mut folded: Vec<String> = sidebar.folded.iter().map(|f| format!("{f:?}")).collect();
    folded.sort();
    (
        collapsed,
        folds,
        folded,
        sidebar.grouping,
        // Working section (N1)
        sidebar.working,
        sidebar.view,
        sidebar.section_style,
        // Rows' heights are kept in the list.
        sidebar.bare,
    )
        .hash(&mut h);
    // By time, the groups move as the clock does: a minute is fine enough.
    if sidebar.grouping == Grouping::Time {
        (sidebar.now() / 60_000).hash(&mut h);
    }
    for o in &s.orchestrators {
        (&o.id, o.waits()).hash(&mut h);
    }
    // The first snapshot replaces the fallback Inbox. Later snapshots only replace its decisions.
    if sidebar.view == View::Inbox {
        s.store.queue.is_some().hash(&mut h);
    }
    // Hub core: a swarm's orchestrator threads show as its Swarms row, not in the list.
    let mut hidden: Vec<&ThreadId> = sidebar.hidden.iter().collect();
    hidden.sort();
    hidden.hash(&mut h);
    h.finish()
}

/// One thread's shell event, as the list sees the thread, taken before the store applies it: a run
/// starting or finishing, a status, a title, a PR. When the event leaves the thread where the list
/// has it, the list keeps its index and only the thread's row redraws: no re-sort of the threads,
/// and the virtual rows keep their keys. Most status changes are of the thread already on top.
pub struct Keep {
    thread: ThreadId,
    at: usize,
    threads: usize,
    updated_at: i64,
    shape: Shape,
    index: Rc<Index>,
}

/// What the list's layout reads of a thread, but its time and its place.
#[derive(Debug, PartialEq)]
struct Shape {
    project: ProjectId,
    shelf: Shelf,
    rank: Option<u32>,
    needs_you: bool,
    waits: bool,
    hidden: bool,
    height: u32,
    when: Option<layout::When>,
    // Working section (N1): a thread starting or ending work moves between it and its project.
    working: bool,
}

impl Shape {
    /// Whether the thread sits where it did in the list, waiting on you or not: only whether it
    /// waits (or failed) and with it its row's height changed.
    fn alike(&self, other: &Shape) -> bool {
        // Working section (N1): starting to wait on you takes a thread out of Working.
        (
            &self.project,
            self.shelf,
            self.rank,
            self.hidden,
            self.when,
            self.working,
        ) == (
            &other.project,
            other.shelf,
            other.rank,
            other.hidden,
            other.when,
            other.working,
        )
    }
}

/// Each listed project's place in the sidebar's order, as [`Layout`] reads it: pinned first, and
/// scratch and archived folders after every one.
fn project_places(s: &State) -> std::collections::HashMap<&ProjectId, usize> {
    let mut projects: Vec<&ftll_protocol::Project> = s
        .store
        .shell
        .projects
        .iter()
        .filter(|p| !p.sidebar.archived && !p.sidebar.scratch)
        .collect();
    projects.sort_by_key(|p| !p.sidebar.pinned);
    let mut places = std::collections::HashMap::with_capacity(projects.len());
    for (at, p) in projects.iter().enumerate() {
        places.entry(&p.id).or_insert(at);
    }
    places
}

fn shape(s: &State, t: &Thread) -> Shape {
    let glance = s.sidebar.glance(t);
    Shape {
        project: t.project.clone(),
        shelf: t.sidebar.shelf,
        rank: t.sidebar.rank,
        needs_you: glance.is_some_and(Glance::needs_you),
        waits: glance.is_some_and(Glance::waits),
        hidden: s.sidebar.hidden.contains(&t.id),
        height: threads::row_height(s, t).to_bits(),
        when: (s.sidebar.grouping == Grouping::Time).then(|| layout::When::of(s.sidebar.now(), t.updated_at)),
        working: layout::working(&s.sidebar, t),
    }
}

impl Keep {
    /// The palette follows the same shell move. Reuse the thread lookup.
    pub(crate) fn position(&self) -> usize {
        self.at
    }

    /// The event's thread now, when the event names one thread and the list's index is current.
    pub fn before(s: &State, update: &Update) -> Option<Keep> {
        // A rename can add or remove a filter match.
        if s.sidebar.filtering() {
            return None;
        }
        let Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(record),
        } = update
        else {
            return None;
        };
        let thread = match &record.event {
            Event::RunStarted { run } => &run.thread,
            Event::RunFinished { thread, .. }
            | Event::ThreadSlotWait { thread, .. }
            | Event::ThreadStatusChanged { thread, .. }
            | Event::ThreadRenamed { thread, .. }
            | Event::ThreadTitled { thread, .. }
            | Event::ThreadUnreadSet { thread, .. }
            | Event::ThreadRuntimeModeSet { thread, .. }
            | Event::ThreadPermissionsGranted { thread, .. }
            | Event::ThreadPermissionRevoked { thread, .. }
            | Event::ThreadPrLinked { thread, .. }
            | Event::ThreadPrUpdated { thread, .. }
            | Event::ThreadPrUnlinked { thread }
            // Issues (N3)
            | Event::ThreadIssueSet { thread, .. }
            // Cleanup (N3)
            | Event::ThreadWorktreeParked { thread, .. } => thread,
            _ => return None,
        };
        // At 50k rows one rebuild costs about 100 position remaps. Leave
        // room for the frame itself and stop remapping long before then.
        if s.sidebar.list.pending_moves.get() >= 32 {
            return None;
        }
        let index = cached(s).filter(|i| i.version == structure(s))?;
        let shell = &s.store.shell;
        // The thread at work is most often on top already.
        let at = if shell.threads.first().is_some_and(|t| &t.id == thread) {
            0
        } else {
            shell.threads.iter().position(|t| &t.id == thread)?
        };
        let t = &shell.threads[at];
        Some(Keep {
            thread: thread.clone(),
            at,
            threads: shell.threads.len(),
            updated_at: t.updated_at,
            shape: shape(s, t),
            index,
        })
    }

    /// Whether the list's rows are where they were after the store applied the event: the thread
    /// is in its place, the layout reads the same of it, and if its time moved on (which lifts it
    /// within each list it is in) it was first in each already.
    fn holds(&self, s: &State) -> bool {
        let shell = &s.store.shell;
        let Some(t) = shell.threads.get(self.at).filter(|t| t.id == self.thread) else {
            return false;
        };
        if shell.threads.len() != self.threads || shape(s, t) != self.shape {
            return false;
        }
        if t.updated_at == self.updated_at {
            return true;
        }
        if t.updated_at < self.updated_at {
            return false;
        }
        let index = &self.index;
        let first_row = index.items.iter().all(|item| match *item {
            Item::Thread { at, index, .. } => at != self.at || index == 0,
            _ => true,
        });
        let first_in = |places: &[usize]| places.iter().position(|&p| p == self.at).is_none_or(|i| i == 0);
        // Waiting is in the Inbox's order: by project, then newest.
        let first_waiting = match index.waiting.iter().position(|&p| p == self.at) {
            None | Some(0) => true,
            Some(i) => shell
                .threads
                .get(index.waiting[i - 1])
                .is_none_or(|above| above.project != t.project),
        };
        first_row && first_in(&index.snoozed) && first_in(&index.settled) && first_waiting
    }

    /// The list after the event moved a thread in a closed fold (Snoozed, Settled) to the top of
    /// the shell: it has no row, so no row or key changes. Every place it passed shifts by one and
    /// it leads its fold, in the list kept, whose version stays: Rune keeps every row's key, and
    /// nothing is built again (Q2). A long-lived swarm settles thousands of threads, and a PR or an
    /// unread mark still moves one. `Err` gives the event back when it isn't such a move.
    fn refolded(self, s: &State) -> Result<(), Keep> {
        let shell = &s.store.shell;
        let p = self.at;
        let fits = shell.threads.first().is_some_and(|t| {
            t.id == self.thread && shape(s, t) == self.shape && t.updated_at >= self.updated_at
        }) && p != 0
            && shell.threads.len() == self.threads
            && !self.index.waiting.contains(&p)
            && !self
                .index
                .items
                .iter()
                .any(|item| matches!(*item, Item::Thread { at, .. } if at == p));
        // An open fold's threads are in `order` and its own list, by key: those move.
        let fold = [&self.index.snoozed, &self.index.settled]
            .into_iter()
            .position(|places| places.contains(&p))
            .filter(|&fold| {
                let fold = if fold == 0 { Fold::Snoozed } else { Fold::Settled };
                !s.sidebar.open_folds.contains(&fold)
            });
        let Some(fold) = fold.filter(|_| fits) else {
            return Err(self);
        };
        // A place before the event, as it is after: the thread went to the top, and every thread
        // above it went down one.
        let place = |q: usize| match q.cmp(&p) {
            std::cmp::Ordering::Less => q + 1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => q,
        };
        // It is the newest in its fold (the folds are newest first, ties in the shell's order).
        let t = &shell.threads[0];
        let places = if fold == 0 {
            &self.index.snoozed
        } else {
            &self.index.settled
        };
        let leads = places
            .iter()
            .filter(|&&q| q != p)
            .filter_map(|&q| shell.threads.get(place(q)))
            .all(|other| other.updated_at <= t.updated_at);
        if !leads {
            return Err(self);
        }
        // The list is changed in place when nothing else holds it; otherwise it is built again,
        // with the same rows, when next asked for.
        let cached = s.sidebar.list.index.borrow_mut().take();
        drop(cached);
        let Ok(mut index) = Rc::try_unwrap(self.index) else {
            return Ok(());
        };
        for item in &mut index.items {
            if let Item::Thread { at, .. } = item {
                *at = place(*at);
            }
        }
        for places in [&mut index.waiting, &mut index.snoozed, &mut index.settled] {
            for q in places.iter_mut() {
                *q = place(*q);
            }
        }
        let places = if fold == 0 {
            &mut index.snoozed
        } else {
            &mut index.settled
        };
        if let Some(i) = places.iter().position(|&q| q == 0) {
            places[..=i].rotate_right(1);
        }
        s.sidebar.list.moves.set(s.sidebar.list.moves.get() + 1);
        *s.sidebar.list.index.borrow_mut() = Some(Rc::new(index));
        Ok(())
    }

    /// Move a shell row within its section. Replayed events can sort below their
    /// peers even though the shell puts the last touched thread first.
    fn moved(self, s: &mut State) -> Option<Index> {
        let shell = &s.store.shell;
        let t = shell.threads.first().filter(|t| t.id == self.thread)?;
        let p = self.at;
        // Starting or stopping to wait on you (an approval asked, answered) changes the row and
        // the counts, not where it sits, outside the Inbox (where waiting threads are its rows).
        let now = shape(s, t);
        let reshaped = now != self.shape;
        if reshaped && (s.sidebar.view == View::Inbox || !self.shape.alike(&now)) {
            return None;
        }
        if shell.threads.len() != self.threads
            || (s.sidebar.view == View::Inbox && s.store.queue.is_some())
            || self.index.snoozed.contains(&p)
            || self.index.settled.contains(&p)
        {
            return None;
        }
        // A place before the event, as it is after: the thread went to the top, and every thread
        // above it went down one.
        let place = |q: usize| match q.cmp(&p) {
            std::cmp::Ordering::Less => q + 1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => q,
        };
        let by_project = s.sidebar.view != View::Inbox && s.sidebar.grouping == Grouping::Project;
        if by_project && (t.sidebar.rank.is_some() || self.index.families.contains(&t.id)) {
            return None;
        }
        // A collapsed section has no row. The Inbox can interleave several
        // scratch projects under the same sort key, across separate headers.
        let row = self
            .index
            .items
            .iter()
            .position(|item| matches!(*item, Item::Thread { at, .. } if at == p))?;
        let Item::Thread {
            index: n, section, ..
        } = self.index.items[row]
        else {
            unreachable!("a thread's row")
        };
        let top = row - n;
        let ahead = |item: &Item| {
            let Item::Thread { at, .. } = *item else {
                return false;
            };
            let other = &shell.threads[place(at)];
            (!by_project || now.working || other.sidebar.rank.is_none()) && other.updated_at > t.updated_at
        };
        // Compare the two sorted slices on either side of the old row. The
        // touched thread wins ties because it now leads the shell.
        let items = &self.index.items;
        let target = if s.sidebar.view == View::Inbox {
            if !project_places(s).contains_key(&t.project) {
                return None;
            }
            let below = items[row + 1..]
                .iter()
                .take_while(|i| matches!(i, Item::Thread { .. }));
            top + items[top..row]
                .iter()
                .chain(below)
                .take_while(|i| ahead(i))
                .count()
        } else if by_project && !self.index.families.is_empty() {
            // A child follows its parent regardless of time. Only a move
            // above the first parent is safe without inspecting the family.
            if row == top || ahead(&items[top]) {
                return None;
            }
            top
        } else if let above = items[top..row].partition_point(ahead)
            && above < n
        {
            top + above
        } else {
            row + items[row + 1..].partition_point(|item| {
                matches!(*item, Item::Thread { section: id, .. } if id == section) && ahead(item)
            })
        };
        // Its group's header counts the threads in it that wait.
        let head = if now.waits == self.shape.waits {
            None
        } else {
            let head = self.index.items[..top]
                .iter()
                .rev()
                .find_map(|item| match *item {
                    Item::Header { head, .. } => Some(head),
                    _ => None,
                })?;
            Some(head)
        };
        // The list is changed in place when nothing else holds it.
        let cached = s.sidebar.list.index.borrow_mut().take();
        drop(cached);
        let mut index = Rc::try_unwrap(self.index).ok()?;
        index.version = structure(s);
        if p != 0 {
            for item in &mut index.items {
                if let Item::Thread { at, .. } = item {
                    *at = place(*at);
                }
            }
            for places in [&mut index.waiting, &mut index.snoozed, &mut index.settled] {
                for q in places.iter_mut() {
                    *q = place(*q);
                }
            }
        }
        // The badge and keyboard order use the Inbox's project order even
        // in Threads. Remove the old position before searching for a new one.
        if self.shape.waits
            && let Some(i) = index.waiting.iter().position(|&w| w == 0)
        {
            index.waiting.remove(i);
        }
        if now.waits {
            let places = project_places(s);
            let key = |t: &Thread| {
                (
                    places.get(&t.project).copied().unwrap_or(shell.projects.len()),
                    std::cmp::Reverse(t.updated_at),
                )
            };
            let mine = key(t);
            let i = index.waiting.partition_point(|&w| key(&shell.threads[w]) < mine);
            index.waiting.insert(i, 0);
        }
        if let Some(head) = head
            && let Some(head) = index.heads.get_mut(head)
        {
            if now.waits {
                head.waiting += 1;
            } else {
                head.waiting = head.waiting.saturating_sub(1);
            }
        }
        index.heights[row] = threads::row_height(s, t);
        if row != target {
            // The sort already found both slots. Only lift the row that crosses
            // its neighbors, never one whose status changed in place.
            s.motion.lift(self.thread);
            index.keys_version = index.version;
            let start = row.min(target);
            let end = row.max(target);
            let order = index.items[..start]
                .iter()
                .filter(|item| matches!(item, Item::Thread { .. }))
                .count();
            let shift = if target < row { 1 } else { end - start };
            index.order[order..=order + end - start].rotate_right(shift);
            index.items[start..=end].rotate_right(shift);
            index.keys[start..=end].rotate_right(shift);
            index.heights[start..=end].rotate_right(shift);
            for (i, item) in index.items[start..=end].iter_mut().enumerate() {
                if let Item::Thread { index, .. } = item {
                    *index = start - top + i;
                }
            }
            let ids = &mut index.sections[section];
            if !ids.is_empty() {
                Rc::make_mut(ids)[start - top..=end - top].rotate_right(shift);
            }
        }
        Some(index)
    }

    /// After the store applied `update`: a shell that changed in a way [`Keep`] can't vouch for
    /// moves the list's structure. A thread that moved within its section is moved in the
    /// list ([`Self::moved`]); otherwise the list is built again when next asked for.
    pub fn after(s: &mut State, keep: Option<Keep>, changed: bool) {
        if !changed {
            return;
        }
        let keep = match keep {
            Some(keep) if keep.holds(s) => return,
            Some(keep) => {
                let pending = &s.sidebar.list.pending_moves;
                pending.set(pending.get() + 1);
                match keep.refolded(s) {
                    Ok(()) => return,
                    Err(keep) => Some(keep),
                }
            }
            None => None,
        };
        let count = &s.sidebar.list.changes;
        count.set(count.get() + 1);
        if let Some(index) = keep.and_then(|k| k.moved(s)) {
            s.sidebar.list.moves.set(s.sidebar.list.moves.get() + 1);
            *s.sidebar.list.index.borrow_mut() = Some(Rc::new(index));
        }
    }
}

/// How many things wait on you: threads asking for an approval or an answer, and swarms with an
/// agent asking or a brake tripped. The one number behind the rail's badge, the dock's badge and
/// the home's headline. A failed thread isn't waiting on you. When the commander's decision queue
/// (H4) is in the store, this counts its entries.
pub fn waiting_on_you(s: &State) -> usize {
    // Outbox and the decision queue: with a commander's queue, the count is its total: approvals,
    // questions, swarm notices, alerts, and (Board) review rounds and questions only you can settle.
    if let Some(total) = crate::queue::total(s) {
        return total;
    }
    // Board: without one, a swarm counts each thing in it that waits on you (its row says the same
    // number); a tripped brake with nothing else waiting counts once.
    index(s).waiting.len()
        + s.orchestrators
            .iter()
            .map(|o| {
                if o.waiting > 0 {
                    o.waiting as usize
                } else {
                    usize::from(o.paused)
                }
            })
            .sum::<usize>()
}

/// The list for the sidebar's state, built if what it holds changed since the last call.
pub fn index(s: &State) -> Rc<Index> {
    let version = structure(s);
    let cache = &s.sidebar.list;
    cache.pending_moves.set(0);
    if let Some(index) = cache.index.borrow_mut().as_mut().filter(|i| i.version == version) {
        if s.sidebar.view == View::Inbox
            && let Some(queue) = &s.store.queue
            && index.queue_version != s.queue.version
        {
            Rc::make_mut(index).replace_decisions(queue, s.queue.version);
        }
        return Rc::clone(index);
    }
    let previous = cache.index.borrow().clone();
    let mut built = build(s, version, previous.as_deref());
    built.heights = heights(s, &built.items);
    let index = Rc::new(built);
    *cache.index.borrow_mut() = Some(Rc::clone(&index));
    index
}

fn build(s: &State, version: u64, previous: Option<&Index>) -> Index {
    let shell = &s.store.shell;
    let layout = Layout::new(shell, &s.sidebar);
    // A thread's place in the shell, so a row finds its thread without a search: the layout's
    // threads are the shell's own, so a place is where one sits in the shell's slice.
    let (base, size) = (
        shell.threads.as_ptr() as usize,
        std::mem::size_of::<Thread>().max(1),
    );
    let at = |t: &Thread| {
        let at = (std::ptr::from_ref(t) as usize - base) / size;
        debug_assert!(shell.threads[at].id == t.id, "a layout thread is the shell's");
        at
    };
    let mut index = Index {
        version,
        keys_version: version,
        order: layout.order.iter().map(|id| (*id).clone()).collect(),
        waiting: layout
            .inbox
            .iter()
            .filter(|t| Glance::of(t).is_some_and(Glance::waits))
            .map(|t| at(t))
            .collect(),
        snoozed: layout.snoozed.iter().map(|t| at(t)).collect(),
        settled: layout.settled.iter().map(|t| at(t)).collect(),
        archived: layout.archived,
        ..Index::default()
    };
    // A row's key is its content's key under `row-`: the row and what it draws are two elements.
    // Each key is formatted once, with its prefix.
    let push = |index: &mut Index, item: Item, key: String| {
        index.items.push(item);
        index.keys.push(key);
    };
    if s.sidebar.view == View::Inbox
        && let Some(queue) = &s.store.queue
    {
        let failed: Vec<&Thread> = layout
            .inbox
            .iter()
            .filter(|t| !matches!(t.status, ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput))
            .copied()
            .collect();
        if !failed.is_empty() {
            push(&mut index, Item::InboxFailed, "row-inbox-failed".into());
            let section = index.sections.len();
            index.sections.push(Rc::from([]));
            for (i, thread) in failed.into_iter().enumerate() {
                push(
                    &mut index,
                    Item::Thread {
                        at: at(thread),
                        section,
                        index: i,
                    },
                    format!("row-thread-{}", thread.id),
                );
            }
        }
        index.replace_decisions(queue, s.queue.version);
        return index;
    }
    if s.sidebar.view == View::Inbox {
        let swarms: Vec<usize> = (0..s.orchestrators.len())
            .filter(|&i| s.orchestrators[i].waits())
            .collect();
        if swarms.is_empty() && layout.inbox.is_empty() {
            push(&mut index, Item::InboxEmpty, "row-inbox-empty".into());
            return index;
        }
        if !swarms.is_empty() {
            push(&mut index, Item::InboxSwarms, "row-inbox-swarms".into());
            for i in swarms {
                push(
                    &mut index,
                    Item::Swarm(i),
                    format!("row-orchestrator-{}", s.orchestrators[i].id),
                );
            }
        }
        // A section per project, in the Layout's order; rows aren't dragged here.
        let section = index.sections.len();
        index.sections.push(Rc::from([]));
        let mut run = 0;
        for (i, thread) in layout.inbox.iter().enumerate() {
            if i == 0 || layout.inbox[i - 1].project != thread.project {
                let name = shell
                    .projects
                    .iter()
                    .find(|p| p.id == thread.project && !p.sidebar.scratch)
                    .map_or_else(|| s.tr("Scratch").to_owned(), |p| p.name.clone());
                push(
                    &mut index,
                    Item::InboxHeader {
                        project: thread.project.clone(),
                        name,
                    },
                    format!("row-inbox-header-{}", thread.project),
                );
                run = 0;
            }
            push(
                &mut index,
                Item::Thread {
                    at: at(thread),
                    section,
                    index: run,
                },
                format!("row-thread-{}", thread.id),
            );
            run += 1;
        }
        return index;
    }
    let filtering = s.sidebar.filtering();
    if !filtering {
        let swarms = !s.orchestrators.is_empty();
        if swarms {
            push(
                &mut index,
                Item::Heading {
                    section: Section::Swarms,
                    count: s.orchestrators.len(),
                    first: true,
                },
                "row-swarms-heading".into(),
            );
            if !s.sidebar.folded.contains(&Section::Swarms) {
                for (i, o) in s.orchestrators.iter().enumerate() {
                    push(&mut index, Item::Swarm(i), format!("row-orchestrator-{}", o.id));
                }
            }
        }
        if shell.seq.is_none() {
            return index;
        }
        push(
            &mut index,
            Item::Heading {
                section: Section::Threads,
                count: layout.groups.iter().map(layout::Group::len).sum(),
                first: !swarms,
            },
            "row-projects-heading".into(),
        );
        if s.sidebar.folded.contains(&Section::Threads) {
            return index;
        }
        if layout.projects.is_empty() {
            push(&mut index, Item::NoProjects, "row-no-projects".into());
        }
    }
    let drags = |head: &layout::GroupHead| !matches!(head.of, Head::When(_) | Head::Working | Head::Named(_));
    for (g, group) in layout.groups.iter().enumerate() {
        let head = group.head();
        let collapsed = !filtering && head.id().is_some_and(|id| s.sidebar.collapsed.contains(&id));
        let draggable = !filtering && drags(&head);
        let slot = index.heads.len();
        push(
            &mut index,
            Item::Header {
                head: slot,
                first: g == 0,
            },
            format!("row-{}", head.key()),
        );
        index.heads.push(head);
        if collapsed {
            continue;
        }
        for threads in [&group.pinned, &group.threads] {
            if s.sidebar.grouping == Grouping::Project {
                for t in threads {
                    if let Some(parent) = layout::side_parent(t) {
                        index.families.insert(parent.clone());
                        index.families.insert(t.id.clone());
                    }
                }
            }
            let section = index.sections.len();
            // A section that didn't change keeps its ids: an event moves one thread, in one.
            let kept = previous.and_then(|p| p.sections.get(section)).filter(|ids| {
                ids.len() == threads.len() && ids.iter().zip(threads.iter()).all(|(id, t)| *id == t.id)
            });
            index.sections.push(match kept {
                Some(ids) if draggable => Rc::clone(ids),
                _ if draggable => threads.iter().map(|t| t.id.clone()).collect(),
                _ => Rc::from([]),
            });
            for (i, thread) in threads.iter().enumerate() {
                push(
                    &mut index,
                    Item::Thread {
                        at: at(thread),
                        section,
                        index: i,
                    },
                    format!("row-thread-{}", thread.id),
                );
            }
        }
    }
    index
}

impl Index {
    /// Keep the failed threads, keyboard order and folds. Only the brief and decisions precede
    /// Failed. An empty Inbox has one placeholder in their place.
    fn replace_decisions(&mut self, queue: &ftll_protocol::queue::Queue, version: u64) {
        let end = self
            .items
            .iter()
            .position(|i| matches!(i, Item::InboxFailed))
            .unwrap_or(self.items.len());
        let mut rows = Vec::with_capacity(queue.entries.len() + 1);
        if queue.brief.is_some() {
            rows.push((Item::QueueBrief, "row-queue-brief".to_owned()));
        }
        for (i, e) in queue.entries.iter().enumerate() {
            rows.push((Item::QueueEntry(i), format!("row-queue-{}", e.key)));
        }
        if rows.is_empty() && end == self.items.len() {
            rows.push((Item::InboxEmpty, "row-inbox-empty".to_owned()));
        }
        // Thread heights are filled after the initial build. On an update shift them with the rows.
        if !self.heights.is_empty() {
            self.heights.splice(..end, std::iter::repeat_n(0.0, rows.len()));
        }
        self.items
            .splice(..end, rows.iter().map(|(item, _)| item.clone()));
        self.keys.splice(..end, rows.into_iter().map(|(_, key)| key));
        self.queue_version = version;
    }

    /// The thread `step` rows from `from` in the list's order: the first or last with none.
    pub fn step(&self, from: Option<&ThreadId>, step: isize) -> Option<ThreadId> {
        let last = self.order.len().checked_sub(1)?;
        let at = match from.and_then(|id| self.order.iter().position(|t| t == id)) {
            Some(at) => at.saturating_add_signed(step).min(last),
            None if step < 0 => last,
            None => 0,
        };
        self.order.get(at).cloned()
    }

    /// Row `i`'s height, when it is known without laying it out.
    pub fn height(&self, s: &State, i: usize) -> Option<f32> {
        // Thread heights are contiguous. A full rekey asks for all of them, even offscreen.
        let mut base = *self.heights.get(i)?;
        if let Item::Thread { at, .. } = self.items[i]
            && let Some(thread) = s.store.shell.threads.get(at)
            && threads::selected_branch(s, thread).is_some()
        {
            base = ftll_design::theme::code::ROW_PITCH;
        }
        if base > 0.0 && s.sidebar.drag.is_none() {
            return Some(base);
        }
        Some(match &self.items[i] {
            Item::Heading { first, .. } => super::heading_height(s.sidebar.section_style, *first),
            Item::Swarm(_) => size::THREAD_TWO,
            // Outbox and the decision queue
            Item::QueueEntry(_) => size::INBOX_ROW,
            Item::Header { .. } if s.sidebar.filtering() => 39.,
            Item::Header { head, first } => {
                let top = if *first { 0.0 } else { space::X6 };
                top + match self.heads[*head].of {
                    Head::When(_) | Head::Working | Head::Named(_) => size::ROW,
                    _ => projects::HEADER,
                }
            }
            Item::Thread { section, index, .. } => {
                let drop =
                    |at: usize| threads::drop_line_at(s, &self.sections[*section], at).then_some(size::PIXEL);
                let last = *index + 1 == self.sections[*section].len();
                base + drop(*index).unwrap_or(0.0)
                    + if last {
                        drop(*index + 1).unwrap_or(0.0)
                    } else {
                        0.0
                    }
            }
            // Wrapped prose: laid out to measure.
            Item::NoProjects
            | Item::InboxSwarms
            | Item::InboxHeader { .. }
            | Item::InboxEmpty
            | Item::QueueBrief
            | Item::InboxFailed => {
                return None;
            }
        })
    }
}

/// The list as a virtual column, `key`ed, inside the sidebar's scroll.
pub fn view(s: &State, th: &Theme, key: &'static str) -> El {
    let index = index(s);
    let theme = *th;
    // A selected thread the list doesn't hold names no row, which reveals nothing.
    let selected = super::filter::selected(s).map(|id| format!("row-thread-{id}"));
    // The rows' heights move with the drag's drop line and the rows' second lines.
    let rows = (index.keys_version, index.queue_version);
    let heights = (
        index.version,
        s.git_status()
            .and_then(|git| git.branch.as_ref())
            .and(s.selected.as_ref())
            .cloned(),
        index.queue_version,
        s.sidebar.drag.as_ref().map(threads::Dragging::position),
        s.sidebar.bare,
    );
    col()
        .key(key)
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            index.items.len(),
            size::THREAD_TWO,
            |s: &State, i| match s.sidebar.list.index.borrow().as_ref() {
                Some(index) => Cow::Owned(index.keys.get(i).cloned().unwrap_or_default()),
                None => Cow::Borrowed(""),
            },
            move |s: &State, i| row(s, &theme, i),
        )
        // An expanding fold shortens the viewport before the clip edge has
        // moved. Keep the covered rows mounted while it travels.
        .virtual_overscan(if s.sidebar.open_folds.is_empty() { 0.5 } else { 1.5 }, 0.25)
        .virtual_rows_version(rows)
        .virtual_row_heights(|s: &State, i| s.sidebar.list.index.borrow().as_ref()?.height(s, i))
        .virtual_row_heights_version(heights)
        .reveal_selected(true)
        .virtual_selected_row(selected.as_deref())
}

fn index_of(s: &State) -> Option<Rc<Index>> {
    s.sidebar.list.index.borrow().clone()
}

/// Row `i`: its content in a plain column, since the list keys the row itself (`row-…`) and the
/// content keeps its own key.
fn row(s: &State, th: &Theme, i: usize) -> El {
    // Start closing as soon as a replacement opens. Holding the old
    // height through its fade would push the rows below down and back.
    let row = theme::motion::enter(col().w_full())
        .fold_glide(theme::motion::SNAP)
        .child(content(s, th, i));
    // A thread changing position flies over the rows it passes.
    let crossed = index_of(s).is_some_and(|index| match index.items.get(i) {
        Some(Item::Thread { at, .. }) => s
            .store
            .shell
            .threads
            .get(*at)
            .is_some_and(|t| s.motion.crossing(&t.id)),
        _ => false,
    });
    if crossed { row.paint_order(1) } else { row }
}

/// What row `i` shows, rebuilt only when that changed.
fn content(s: &State, th: &Theme, i: usize) -> El {
    let Some(index) = index_of(s) else { return col() };
    let Some(item) = index.items.get(i) else {
        return col();
    };
    let key = index.keys[i].clone();
    match item {
        Item::Thread {
            at,
            section,
            index: n,
        } => {
            let Some(thread) = s.store.shell.threads.get(*at) else {
                return col();
            };
            let ids = &index.sections[*section];
            let selected = super::filter::selected(s) == Some(&thread.id);
            let renaming = s.sidebar.renaming.as_ref() == Some(&thread.id);
            let version = (
                s.store.shell.seq,
                s.sidebar.limit_revision,
                crate::git::autopilot::status(s, &thread.id).map(|v| (v.number, v.state as u8)),
                (selected, threads::selected_branch(s, thread).map(str::to_owned)),
                renaming.then(|| s.sidebar.rename.clone()),
                s.sidebar.drag.as_ref().map(threads::Dragging::position),
                s.sidebar.clock,
                s.sidebar.bare,
                (
                    theme::key(th),
                    th.row_ground.a.to_bits(),
                    s.appearance.selection,
                    s.appearance.look,
                ),
                // Working section and thread groups (N1): their rows say their project.
                (
                    layout::away_from_project(&s.sidebar, thread),
                    s.sidebar.filtering(),
                    thread.machine.as_ref().map(|id| {
                        (
                            crate::machines::name_of(s, id),
                            crate::machines::is_offline(s, id),
                        )
                    }),
                ),
                // Motion (A1): lifted while it crosses another row.
                s.motion.crossing(&thread.id),
            );
            let last = *n + 1 == ids.len();
            memo(key, version, || {
                col()
                    .w_full()
                    .children(threads::drop_line(s, th, ids, *n))
                    .child(threads::row_for(s, th, thread, ids, *n))
                    .children(last.then(|| threads::drop_line(s, th, ids, *n + 1)).flatten())
                    .children(
                        (!th.reduced_motion && s.motion.crossing(&thread.id))
                            .then(|| threads::backing(th, &thread.id)),
                    )
            })
        }
        Item::Heading {
            section,
            count,
            first,
        } => {
            let actions = if *section == Section::Threads {
                super::threads_actions(s, th)
            } else {
                Vec::new()
            };
            super::section_heading(s, th, *section, *count, *first, actions)
        }
        Item::Swarm(o) => orchestrators::row(s, th, &s.orchestrators[*o]),
        Item::NoProjects => text::para(th, th.tr("Press + to add a repo."), text::UI)
            .key("no-projects")
            .color(th.ink3)
            .px(space::X2)
            .pt(space::X1),
        Item::Header { head, .. } if s.sidebar.filtering() => rune::col()
            .w_full()
            .pb(3.)
            .child(crate::search::view::heading(th, &index.heads[*head].title())),
        Item::Header { head, first } => col()
            .w_full()
            .pt(if *first { 0.0 } else { space::X6 })
            .child(projects::header(s, th, &index.heads[*head])),
        Item::InboxSwarms => orchestrators::heading(th, th.tr(copy::ORCHESTRATORS_TITLE)),
        Item::InboxHeader { project, name } => col().w_full().pt(space::X3).child(projects::section_header(
            th,
            &format!("inbox-header-{project}"),
            name,
            0,
        )),
        Item::InboxEmpty => text::para(
            th,
            localized!(th, "Nothing waiting", "Nada pendiente"),
            text::LIST_TITLE,
        )
        .key("inbox-empty")
        .color(th.ink3)
        .px(space::X2)
        .pt(space::X2),
        // Outbox and the decision queue
        Item::QueueBrief => crate::queue::view::brief_row(s, th),
        Item::QueueEntry(i) => crate::queue::view::row_at(s, th, *i),
        Item::InboxFailed => orchestrators::heading(th, th.tr("Failed")),
    }
}

impl Index {
    /// The places in the shell's threads of `fold`'s threads, in order.
    pub fn fold_places(&self, fold: Fold) -> &[usize] {
        match fold {
            Fold::Snoozed => &self.snoozed,
            Fold::Settled => &self.settled,
        }
    }
}

/// The index last built, without checking it is current: for rows the list builds after
/// [`index`] has run this frame.
pub fn cached(s: &State) -> Option<Rc<Index>> {
    index_of(s)
}
