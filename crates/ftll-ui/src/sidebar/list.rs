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

use std::borrow::Cow;
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use ftll_protocol::{ProjectId, Thread, ThreadId, ThreadStatus};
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
    /// "Press + to add a project folder."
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
#[derive(Debug, Default)]
pub struct Index {
    pub items: Vec<Item>,
    pub keys: Vec<String>,
    /// Each draggable section's thread ids, in order.
    pub sections: Vec<Rc<[ThreadId]>>,
    pub heads: Vec<layout::GroupHead>,
    /// Every listed thread in order, for keyboard steps and jump-to-N.
    pub order: Vec<ThreadId>,
    /// The threads waiting on you (an approval or an answer; not a failure), newest first, by place
    /// in the shell's threads: with the swarms that wait, the one count the rail's badge, the dock's
    /// badge and the home's headline show ([`waiting_on_you`]).
    pub waiting: Vec<usize>,
    /// The folds at the foot, by place in the shell's threads.
    pub snoozed: Vec<usize>,
    pub settled: Vec<usize>,
    /// What it was built from ([`structure`]).
    pub version: u64,
}

/// The cached index and the structure it was built for.
#[derive(Debug, Default)]
pub struct Cache(RefCell<Option<Rc<Index>>>);

/// What decides the list's rows: everything but selection, hover, drags and overlays. O(1) in the
/// number of threads: the shell's seq moves with every change to a thread.
pub fn structure(s: &State) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let (shell, sidebar) = (&s.store.shell, &s.sidebar);
    (shell.seq, shell.threads.len(), shell.projects.len()).hash(&mut h);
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
        sidebar.view,
        sidebar.section_style,
    )
        .hash(&mut h);
    // By time, the groups move as the clock does: a minute is fine enough.
    if sidebar.grouping == Grouping::Time {
        (sidebar.now() / 60_000).hash(&mut h);
    }
    for o in &s.orchestrators {
        (&o.id, o.waits()).hash(&mut h);
    }
    // Outbox and the decision queue: every snapshot moves it.
    s.queue.version.hash(&mut h);
    // Hub core: a swarm's orchestrator threads show as its Swarms row, not in the list.
    let mut hidden: Vec<&ThreadId> = sidebar.hidden.iter().collect();
    hidden.sort();
    hidden.hash(&mut h);
    h.finish()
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
    if let Some(index) = cache.0.borrow().as_ref().filter(|i| i.version == version) {
        return Rc::clone(index);
    }
    let index = Rc::new(build(s, version));
    *cache.0.borrow_mut() = Some(Rc::clone(&index));
    index
}

fn build(s: &State, version: u64) -> Index {
    let shell = &s.store.shell;
    let layout = Layout::new(shell, &s.sidebar);
    // Threads by place in the shell, so a row finds its thread without a search.
    let place: std::collections::HashMap<&ThreadId, usize> = shell
        .threads
        .iter()
        .enumerate()
        .map(|(i, t)| (&t.id, i))
        .collect();
    let at = |t: &Thread| place[&t.id];
    let mut index = Index {
        version,
        order: layout.order.iter().map(|id| (*id).clone()).collect(),
        waiting: layout
            .inbox
            .iter()
            .filter(|t| Glance::of(t).is_some_and(Glance::waits))
            .map(|t| at(t))
            .collect(),
        snoozed: layout.snoozed.iter().map(|t| at(t)).collect(),
        settled: layout.settled.iter().map(|t| at(t)).collect(),
        ..Index::default()
    };
    // A row's key is its content's key under `row-`: the row and what it draws are two elements.
    let push = |index: &mut Index, item: Item, key: String| {
        index.items.push(item);
        index.keys.push(format!("row-{key}"));
    };
    if s.sidebar.view == View::Inbox
        && let Some(queue) = &s.store.queue
    {
        // Outbox and the decision queue
        if queue.brief.is_some() {
            push(&mut index, Item::QueueBrief, "queue-brief".into());
        }
        for (i, e) in queue.entries.iter().enumerate() {
            push(&mut index, Item::QueueEntry(i), format!("queue-{}", e.key));
        }
        let failed: Vec<&Thread> = layout
            .inbox
            .iter()
            .filter(|t| !matches!(t.status, ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput))
            .copied()
            .collect();
        if !failed.is_empty() {
            push(&mut index, Item::InboxFailed, "inbox-failed".into());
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
                    format!("thread-{}", thread.id),
                );
            }
        }
        if index.items.is_empty() {
            push(&mut index, Item::InboxEmpty, "inbox-empty".into());
        }
        return index;
    }
    if s.sidebar.view == View::Inbox {
        let swarms: Vec<usize> = (0..s.orchestrators.len())
            .filter(|&i| s.orchestrators[i].waits())
            .collect();
        if swarms.is_empty() && layout.inbox.is_empty() {
            push(&mut index, Item::InboxEmpty, "inbox-empty".into());
            return index;
        }
        if !swarms.is_empty() {
            push(&mut index, Item::InboxSwarms, "inbox-swarms".into());
            for i in swarms {
                push(
                    &mut index,
                    Item::Swarm(i),
                    format!("orchestrator-{}", s.orchestrators[i].id),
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
                    .map_or_else(|| "Scratch".to_owned(), |p| p.name.clone());
                push(
                    &mut index,
                    Item::InboxHeader {
                        project: thread.project.clone(),
                        name,
                    },
                    format!("inbox-header-{}", thread.project),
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
                format!("thread-{}", thread.id),
            );
            run += 1;
        }
        return index;
    }
    let swarms = !s.orchestrators.is_empty();
    if swarms {
        push(
            &mut index,
            Item::Heading {
                section: Section::Swarms,
                count: s.orchestrators.len(),
                first: true,
            },
            "swarms-heading".into(),
        );
        if !s.sidebar.folded.contains(&Section::Swarms) {
            for (i, o) in s.orchestrators.iter().enumerate() {
                push(&mut index, Item::Swarm(i), format!("orchestrator-{}", o.id));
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
        "projects-heading".into(),
    );
    if s.sidebar.folded.contains(&Section::Threads) {
        return index;
    }
    if layout.projects.is_empty() {
        push(&mut index, Item::NoProjects, "no-projects".into());
    }
    let drags = |head: &layout::GroupHead| !matches!(head.of, Head::When(_));
    for (g, group) in layout.groups.iter().enumerate() {
        let head = group.head();
        let collapsed = head.id().is_some_and(|id| s.sidebar.collapsed.contains(&id));
        let draggable = drags(&head);
        let slot = index.heads.len();
        push(
            &mut index,
            Item::Header {
                head: slot,
                first: g == 0,
            },
            head.key(),
        );
        index.heads.push(head);
        if collapsed {
            continue;
        }
        for threads in [&group.pinned, &group.threads] {
            let section = index.sections.len();
            index.sections.push(if draggable {
                threads.iter().map(|t| t.id.clone()).collect()
            } else {
                Rc::from([])
            });
            for (i, thread) in threads.iter().enumerate() {
                push(
                    &mut index,
                    Item::Thread {
                        at: at(thread),
                        section,
                        index: i,
                    },
                    format!("thread-{}", thread.id),
                );
            }
        }
    }
    index
}

impl Index {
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
        Some(match &self.items[i] {
            Item::Heading { first, .. } => super::heading_height(s.sidebar.section_style, *first),
            Item::Swarm(_) => size::THREAD_TWO,
            // Outbox and the decision queue
            Item::QueueEntry(_) => size::THREAD_TWO,
            Item::Header { head, first } => {
                let top = if *first { 0.0 } else { space::X4 };
                top + match self.heads[*head].of {
                    Head::When(_) => size::ROW,
                    _ => projects::HEADER,
                }
            }
            Item::Thread { at, section, index } => {
                let thread = s.store.shell.threads.get(*at)?;
                let drop =
                    |at: usize| threads::drop_line_at(s, &self.sections[*section], at).then_some(size::PIXEL);
                let last = *index + 1 == self.sections[*section].len();
                threads::row_height(s, thread)
                    + drop(*index).unwrap_or(0.0)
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
    let selected = s.selected.as_ref().map(|id| format!("row-thread-{id}"));
    // The rows' heights move with the drag's drop line and the rows' second lines.
    let heights = (index.version, format!("{:?}", s.sidebar.drag), s.sidebar.bare);
    col()
        .key(key)
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            index.items.len(),
            size::THREAD_TWO,
            |s: &State, i| match s.sidebar.list.0.borrow().as_ref() {
                Some(index) => Cow::Owned(index.keys.get(i).cloned().unwrap_or_default()),
                None => Cow::Borrowed(""),
            },
            move |s: &State, i| row(s, &theme, i),
        )
        .virtual_rows_version(index.version)
        .virtual_row_heights(|s: &State, i| index_of(s).and_then(|x| x.height(s, i)))
        .virtual_row_heights_version(heights)
        .reveal_selected(true)
        .virtual_selected_row(selected.as_deref())
}

fn index_of(s: &State) -> Option<Rc<Index>> {
    s.sidebar.list.0.borrow().clone()
}

/// Row `i`: its content in a plain column, since the list keys the row itself (`row-…`) and the
/// content keeps its own key.
fn row(s: &State, th: &Theme, i: usize) -> El {
    col().w_full().child(content(s, th, i))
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
            let selected = s.selected.as_ref() == Some(&thread.id);
            let renaming = s.sidebar.renaming.as_ref() == Some(&thread.id);
            let version = (
                s.store.shell.seq,
                selected,
                renaming.then(|| s.sidebar.rename.clone()),
                format!("{:?}", s.sidebar.drag),
                s.sidebar.clock,
                s.sidebar.bare,
                theme::key(th),
            );
            let last = *n + 1 == ids.len();
            memo(key, version, || {
                col()
                    .w_full()
                    .children(threads::drop_line(s, th, ids, *n))
                    .child(threads::row_for(s, th, thread, ids, *n))
                    .children(last.then(|| threads::drop_line(s, th, ids, *n + 1)).flatten())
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
        Item::NoProjects => text::para(th, "Press + to add a project folder.", text::UI)
            .key("no-projects")
            .color(th.ink3)
            .px(space::X2)
            .pt(space::X1),
        Item::Header { head, first } => col()
            .w_full()
            .pt(if *first { 0.0 } else { space::X4 })
            .child(projects::header(s, th, &index.heads[*head])),
        Item::InboxSwarms => orchestrators::heading(th, copy::ORCHESTRATORS_TITLE),
        Item::InboxHeader { project, name } => col().w_full().pt(space::X3).child(projects::section_header(
            th,
            &format!("inbox-header-{project}"),
            name,
            0,
        )),
        Item::InboxEmpty => text::para(th, "Nothing waits on you.", text::UI)
            .key("inbox-empty")
            .color(th.ink3)
            .px(space::X2)
            .pt(space::X2),
        // Outbox and the decision queue
        Item::QueueBrief => crate::queue::view::brief_row(s, th),
        Item::QueueEntry(i) => crate::queue::view::row_at(s, th, *i),
        Item::InboxFailed => orchestrators::heading(th, "Failed"),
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
