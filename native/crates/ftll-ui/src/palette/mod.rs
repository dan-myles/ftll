//! The command palette (⌘K): threads, projects, actions, settings, appearance, machines and
//! swarms in one list, fuzzy and keyboard-first, with recent picks first. `>` lists actions only.
//!
//! - [`index`]: the search, warmed from the shell and reused across opens.
//! - [`view`]: the overlay, `ftll-design`'s palette glass.
//!
//! What it lists comes from the state (the shell's threads and projects, the fleet, the
//! swarms) and the action registry (`crate::keys`), filtered by each action's `when`.

use crate::i18n::Translate;
pub mod index;
pub mod scenes;
mod status_move;
pub(crate) use status_move::StatusMove;
pub mod view;

#[cfg(test)]
mod tests;

use ftll_protocol::{MachineId, ProjectId, ThreadId};
use rune::{Key, KeyEvent, TextEdit, Tx};

use crate::app::State;
use crate::keys::{RECENTS, registry, when};
use crate::sidebar::Glance;
use crate::theme::Status;
use crate::theme::glass::Admission;

/// What an item opens or runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pick {
    Thread(ThreadId),
    /// A new thread in it.
    Project(ProjectId),
    /// An action by its place in the registry.
    Action(usize),
    Machine(MachineId),
    Swarm(String),
    // Thread extras (U4)
    /// A message the commander's search found, by its place in its hits.
    Message(usize),
}

impl Pick {
    /// How recents remember it.
    pub fn key(&self) -> String {
        match self {
            Pick::Thread(id) => format!("thread:{id}"),
            Pick::Project(id) => format!("project:{id}"),
            Pick::Action(i) => format!("action:{}", registry()[*i].id),
            Pick::Machine(id) => format!("machine:{id}"),
            Pick::Swarm(id) => format!("swarm:{id}"),
            // Thread extras (U4): not kept as a recent; it names a hit of one search.
            Pick::Message(n) => format!("message:{n}"),
        }
    }

    /// Whether [`Self::key`] is `key`, without making the key: every item is checked against the
    /// recents each time the items are built.
    pub fn is(&self, key: &str) -> bool {
        let Some((kind, rest)) = key.split_once(':') else {
            return false;
        };
        match self {
            Pick::Thread(id) => kind == "thread" && rest == id.as_str(),
            Pick::Project(id) => kind == "project" && rest == id.as_str(),
            Pick::Action(i) => kind == "action" && rest == registry()[*i].id,
            Pick::Machine(id) => kind == "machine" && rest == id.as_str(),
            Pick::Swarm(id) => kind == "swarm" && rest == id.as_str(),
            Pick::Message(n) => kind == "message" && rest == n.to_string(),
        }
    }
}

/// The headings items sit under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    Recent,
    Waiting,
    Threads,
    Projects,
    Commands,
    Machines,
    Swarms,
    // Thread extras (U4)
    Messages,
}

impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Section::Recent => "Recent",
            Section::Waiting => "Needs you",
            Section::Threads => "Threads and branches",
            Section::Projects => "Projects",
            Section::Commands => "Commands",
            Section::Machines => "Machines",
            Section::Swarms => "Swarms",
            // Thread extras (U4)
            Section::Messages => "Messages",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub pick: Pick,
    pub label: String,
    /// What it is, to the right of its name: a thread's project, an action's group.
    /// Shared: every thread of a project names the same project.
    pub kind: std::rc::Rc<str>,
    pub status: Option<Status>,
    pub section: Section,
}

/// A searchable thread needs no owned title or id until it becomes a result. Its place in the
/// shell is valid only while the index matches the shell snapshot.
struct ThreadRow {
    at: usize,
    kind: std::rc::Rc<str>,
    section: Section,
}

/// How many threads and commands the palette offers before anything is typed.
const OPENING_THREADS: usize = 8;
const OPENING_COMMANDS: usize = 8;

/// A waiting thread ranks ahead of otherwise equal matches.
const WAITING_LIFT: u32 = 40;

fn recent_lift(at: usize) -> u32 {
    ((RECENTS - at) * 15) as u32
}

#[derive(Default)]
pub struct Palette {
    pub open: bool,
    pub query: TextEdit,
    /// The highlighted row of [`Palette::shown`].
    pub cursor: usize,
    /// Non-thread items, then the thread results for this query, then message hits.
    pub items: Vec<Item>,
    /// The search index holds threads first, then the non-thread items in their natural order.
    threads: Vec<ThreadRow>,
    /// Thread indices currently shown in the waiting section, in row order.
    waiting_rows: Vec<usize>,
    index: index::Index,
    /// The shell the thread prefix belongs to, independent of available actions.
    indexed: Option<ThreadSource>,
    /// Index positions for the owned thread results, in materialization order.
    result_rows: Vec<usize>,
    /// What the items were built from, so they're built again when it changes.
    built: Option<Source>,
    /// The query the results are for, and its folded bytes.
    filtered: Option<String>,
    /// A status event updated the index and may have changed visible rows.
    reordered: bool,
    folded: Vec<u8>,
    /// The visible matches and at most one displaced by a promotion.
    hits: Vec<(u32, u32)>,
    /// The rows drawn, in order: their heading and item.
    pub shown: Vec<(Section, u32)>,
    /// Changes when the result rows or their section headings can change, not on cursor moves.
    rows_version: u64,
    /// Recent picks' keys, newest first.
    pub recents: Vec<String>,
    /// The corresponding rows in the current index. A saved pick can be absent or unavailable.
    recent_rows: Vec<Option<usize>>,
    /// Its glass's share of the window's one blur.
    pub admission: Admission,
    // Thread extras (U4)
    /// How many items are the palette's own; the commander's message hits follow them.
    own: usize,
    /// The search revision the message rows were built from.
    messages: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ThreadSource {
    shell: Option<ftll_protocol::Seq>,
    // A replacement snapshot can reorder the threads even at the same sequence number.
    layout: u64,
    threads: usize,
    projects: usize,
}

/// What the item list is built from.
#[derive(Debug, Clone, PartialEq)]
struct Source {
    threads: ThreadSource,
    swarms: usize,
    machines: usize,
    keys: u64,
    language: crate::theme::Language,
    context: when::Context,
}

fn thread_source(s: &State) -> ThreadSource {
    ThreadSource {
        shell: s.store.shell.seq,
        layout: s.sidebar.list.changes(),
        threads: s.store.shell.threads.len(),
        projects: s.store.shell.projects.len(),
    }
}

/// Reuse warm titles when the palette covers the requested project or the whole shell.
/// Non-ASCII queries need contextual lowercasing, unlike the palette's per-character fold.
pub(crate) fn matching_titles<'a>(
    s: &'a State,
    project: Option<&'a ProjectId>,
    query: &'a str,
) -> Option<impl Iterator<Item = &'a ftll_protocol::Thread> + 'a> {
    let p = &s.palette;
    let shell = &s.store.shell;
    if query.is_empty()
        || query.len() > 16
        || !query.is_ascii()
        || p.indexed != Some(thread_source(s))
        || shell
            .projects
            .iter()
            .any(|item| item.sidebar.archived && project.is_none_or(|id| &item.id == id))
    {
        return None;
    }
    Some(
        p.index
            .matching_names(p.threads.len(), query)
            .map(|i| &shell.threads[p.threads[i].at])
            .filter(move |t| project.is_none_or(|id| &t.project == id)),
    )
}

fn source(s: &State) -> Source {
    Source {
        threads: thread_source(s),
        swarms: s.orchestrators.len(),
        machines: s.store.fleet.as_ref().map_or(0, |f| f.machines.len()),
        keys: s.keys.keymap.generation,
        language: s.language(),
        context: when::Context::of(s),
    }
}

fn status(thread: &ftll_protocol::Thread) -> Option<Status> {
    match Glance::of(thread)? {
        Glance::NeedsApproval | Glance::NeedsInput => Some(Status::Waiting),
        Glance::Running => Some(Status::Running),
        Glance::Failed => Some(Status::Failed),
        _ => None,
    }
}

/// The smaller lists that follow the threads in the index.
fn other_items(s: &State) -> Vec<Item> {
    let shell = &s.store.shell;
    let mut out = Vec::with_capacity(shell.projects.len() + registry().len());
    for p in shell
        .projects
        .iter()
        .filter(|p| !p.sidebar.archived && !p.sidebar.scratch)
    {
        out.push(Item {
            pick: Pick::Project(p.id.clone()),
            label: localized!(s, "New thread in {}", "Nuevo hilo en {}", p.name),
            kind: s.tr("Project").into(),
            status: None,
            section: Section::Projects,
        });
    }
    let context = when::Context::of(s);
    for (i, a) in registry().iter().enumerate() {
        let applies = a
            .when
            .is_none_or(|w| when::When::parse(w).is_ok_and(|w| w.holds(context)));
        if a.palette && applies {
            out.push(Item {
                pick: Pick::Action(i),
                label: s.tr(a.title).into(),
                kind: s.tr(a.group.title()).into(),
                status: None,
                section: Section::Commands,
            });
        }
    }
    if let Some(fleet) = &s.store.fleet {
        for m in &fleet.machines {
            let online = m.machine.status != ftll_protocol::machine::MachineStatus::Offline;
            out.push(Item {
                pick: Pick::Machine(m.machine.id.clone()),
                label: m.machine.display_name().to_owned(),
                kind: s.tr("Machine").into(),
                status: Some(if online { Status::Online } else { Status::Offline }),
                section: Section::Machines,
            });
        }
    }
    for o in &s.orchestrators {
        out.push(Item {
            pick: Pick::Swarm(o.id.clone()),
            label: o.name.clone(),
            kind: s.tr("Swarm").into(),
            status: (o.waiting > 0)
                .then_some(Status::Waiting)
                .or(o.running.then_some(Status::Running)),
            section: Section::Swarms,
        });
    }
    out
}

impl Palette {
    /// Loading saved picks can change every recent score, even on a warm shell.
    pub(crate) fn restore_recents(&mut self, recents: &[String]) {
        self.recents = recents.to_vec();
        self.recent_rows.clear();
        self.recent_rows.resize(recents.len(), None);
        self.indexed = None;
        self.built = None;
    }

    /// Number of threads in the index, including those outside the current results.
    pub fn indexed_threads(&self) -> usize {
        self.threads.len()
    }

    fn index_threads(&mut self, shell: &ftll_client::Shell, now: ThreadSource) {
        if self.indexed == Some(now) {
            return;
        }
        self.indexed = Some(now);
        self.built = None;
        self.index.clear();
        // Resolve recent picks while scoring them. Threads can number in the tens of thousands,
        // so look their ids up once each, without parsing every saved key for every thread.
        let recent_threads: std::collections::HashMap<_, _> = self
            .recents
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(at, key)| key.strip_prefix("thread:").map(|id| (id, at)))
            .collect();
        self.recent_rows.clear();
        self.recent_rows.resize(self.recents.len(), None);
        // Each project found once, not twice per thread by a scan, with its name shared by its threads.
        let mut projects: std::collections::HashMap<&ProjectId, (&ftll_protocol::Project, std::rc::Rc<str>)> =
            std::collections::HashMap::with_capacity(shell.projects.len());
        for p in &shell.projects {
            projects
                .entry(&p.id)
                .or_insert_with(|| (p, p.name.as_str().into()));
        }
        let no_project: std::rc::Rc<str> = "".into();
        self.threads.clear();
        self.waiting_rows.clear();
        self.threads.reserve(shell.threads.len());
        for (at, t) in shell.threads.iter().enumerate() {
            let project = projects.get(&t.project);
            if t.sidebar.shelf == ftll_protocol::Shelf::Archived
                || project.is_some_and(|(p, _)| p.sidebar.archived)
            {
                continue;
            }
            let waits = Glance::of(t).is_some_and(Glance::waits);
            let kind = project.map_or_else(|| no_project.clone(), |(_, name)| name.clone());
            let recent = recent_threads.get(t.id.as_str()).map_or(0, |&at| {
                self.recent_rows[at].get_or_insert(self.index.len());
                recent_lift(at)
            });
            self.index
                .push(&t.title, &kind, recent + if waits { WAITING_LIFT } else { 0 });
            self.threads.push(ThreadRow {
                at,
                kind,
                section: if waits { Section::Waiting } else { Section::Threads },
            });
            if waits {
                self.waiting_rows.push(self.threads.len() - 1);
            }
        }
    }

    fn other_rows(&mut self, items: Vec<Item>) {
        // Thread entries can move, but the smaller lists always follow them in the text buffer.
        self.index.truncate(self.threads.len());
        for row in &mut self.recent_rows {
            if row.is_some_and(|i| i >= self.threads.len()) {
                *row = None;
            }
        }
        for item in &items {
            let recent = self.recents.iter().position(|r| item.pick.is(r)).map_or(0, |at| {
                self.recent_rows[at].get_or_insert(self.index.len());
                recent_lift(at)
            });
            self.index.push(&item.label, &item.kind, recent);
        }
        self.items = items;
        self.filtered = None;
        // Thread extras (U4)
        self.messages = None;
    }

    /// Only hits need owned titles and ids. Save the picks before a shell update can move
    /// the threads under a press.
    fn materialize(&mut self, shell: &ftll_client::Shell) {
        self.result_rows.clear();
        for (_, i) in &mut self.shown {
            if let Some(row) = self.threads.get(*i as usize) {
                self.result_rows.push(*i as usize);
                let t = &shell.threads[row.at];
                *i = self.items.len() as u32;
                self.items.push(Item {
                    pick: Pick::Thread(t.id.clone()),
                    label: t.title.clone(),
                    kind: row.kind.clone(),
                    status: status(t),
                    section: row.section,
                });
            } else {
                *i -= self.threads.len() as u32;
            }
        }
        self.own = self.items.len();
    }

    /// Rank the next open without folding all the thread titles again.
    fn remember_pick(&mut self, item: usize, key: String) {
        let others = self.index.len() - self.threads.len();
        let row = item
            .checked_sub(others)
            .and_then(|i| self.result_rows.get(i))
            .copied();
        // A status event can move the displayed pick before its press arrives.
        // Use the stable pick and let the next open resolve its new position.
        if self.reordered {
            self.indexed = None;
        }
        self.update_recent_lifts(false);
        for i in (0..self.recents.len()).rev() {
            if self.recents[i] == key {
                self.recents.remove(i);
                self.recent_rows.remove(i);
            }
        }
        self.recents.insert(0, key);
        self.recent_rows.insert(0, row);
        self.recents.truncate(RECENTS);
        self.recent_rows.truncate(RECENTS);
        self.update_recent_lifts(true);
    }

    fn update_recent_lifts(&mut self, add: bool) {
        for (at, &row) in self.recent_rows.iter().enumerate() {
            if let Some(i) = row
                && let Some(thread) = self.threads.get(i)
            {
                let waiting = thread.section == Section::Waiting;
                let recent = if add { recent_lift(at) } else { 0 };
                self.index
                    .set_lift(i, recent + if waiting { WAITING_LIFT } else { 0 });
            }
        }
    }

    fn filter(&mut self, shell: &ftll_client::Shell) -> bool {
        let text = self.query.text.as_str();
        let same_query = self.filtered.as_deref() == Some(text);
        let reordered = std::mem::take(&mut self.reordered);
        if same_query && !reordered {
            return false;
        }
        match &mut self.filtered {
            Some(f) => {
                f.clear();
                f.push_str(text);
            }
            None => self.filtered = Some(text.to_owned()),
        }
        self.cursor = 0;
        self.shown.clear();
        let (commands_only, query) = match text.trim_start().strip_prefix('>') {
            Some(rest) => (true, rest.trim()),
            None => (false, text.trim()),
        };
        self.items.truncate(self.index.len() - self.threads.len());
        if query.is_empty() {
            self.folded.clear();
            self.opening(commands_only);
        } else {
            if !same_query {
                self.folded.clear();
                index::fold_into(&mut self.folded, query);
                if commands_only {
                    let commands = self
                        .items
                        .iter()
                        .enumerate()
                        .filter(|(_, item)| item.section == Section::Commands)
                        .map(|(i, _)| self.threads.len() + i);
                    self.index.search_in(&self.folded, commands, &mut self.hits);
                    // Thread promotions cannot change a command-only result.
                    self.folded.clear();
                } else {
                    self.index.search(&self.folded, &mut self.hits);
                }
            }
            // Each section where its best match ranks, its items by score within it.
            let mut rank = [u8::MAX; 8];
            let mut next = 0;
            for &(_, i) in self.hits.iter().take(index::LIMIT) {
                let section = self.section(i as usize);
                if rank[section as usize] == u8::MAX {
                    rank[section as usize] = next;
                    next += 1;
                }
                self.shown.push((section, i));
            }
            self.shown.sort_by_key(|&(section, _)| rank[section as usize]);
        }
        self.materialize(shell);
        true
    }

    fn section(&self, i: usize) -> Section {
        match self.threads.get(i) {
            Some(row) => row.section,
            None => self.items[i - self.threads.len()].section,
        }
    }

    /// Keep commands within reach after recent picks and requests for attention.
    fn opening(&mut self, commands_only: bool) {
        let recent = |i| self.recent_rows.contains(&Some(i));
        for &i in self.recent_rows.iter().flatten() {
            if !commands_only || self.section(i) == Section::Commands {
                self.shown.push((Section::Recent, i as u32));
            }
        }
        if !commands_only {
            self.shown.extend(
                self.waiting_rows
                    .iter()
                    .copied()
                    .filter(|&i| !recent(i))
                    .map(|i| (Section::Waiting, i as u32)),
            );
        }
        let offset = self.threads.len();
        let commands = self.items.iter().enumerate().filter_map(|(i, item)| {
            let Pick::Action(action) = item.pick else {
                return None;
            };
            (!recent(offset + i)).then_some((registry()[action].id, (offset + i) as u32))
        });
        if commands_only {
            self.shown.extend(commands.map(|(_, i)| (Section::Commands, i)));
            return;
        }
        // These two start the short list even when a new action moves up the registry.
        let first = ["thread.new", "sidebar.toggle"];
        let pinned = first
            .iter()
            .filter_map(|id| commands.clone().find(|(name, _)| name == id));
        self.shown.extend(
            pinned
                .chain(commands.clone().filter(|(id, _)| !first.contains(id)))
                .take(OPENING_COMMANDS)
                .map(|(_, i)| (Section::Commands, i)),
        );
        self.shown.extend(
            self.threads
                .iter()
                .enumerate()
                .filter(|(i, row)| row.section == Section::Threads && !recent(*i))
                .take(OPENING_THREADS)
                .map(|(i, _)| (Section::Threads, i as u32)),
        );
    }
}

impl State {
    pub fn open_palette(&mut self, tx: &mut Tx) {
        // The palette outranks every other transient surface: it holds the blur, and the app
        // draws the rest solid while it is open (Q2). A surface drawn frosted over its rows would
        // blur again on every frame they change.
        self.appearance.blur.take(crate::palette::view::PALETTE_GLASS);
        self.palette.admission = crate::theme::glass::Admission::Pending;
        self.palette.open = true;
        self.palette.query = TextEdit::default();
        self.palette.cursor = 0;
        // Invoking the palette dismisses the popovers, as on macOS: an anchored one draws over
        // everything, the palette included (Q2).
        self.sidebar.menu = None;
        self.git.menu = None;
        self.git.actions.menu = false;
        self.git.picker = None;
        self.files.open_in = false;
        self.approvals.picker_open = false;
        self.composer.picker = None;
        self.machines.picker = None;
        self.machines.host_menu = false;
        self.scripts.menu = false;
        self.pulls.choose_swarm = false;
        self.palette_refresh();
        tx.focus("palette-query", false);
    }

    /// Whether a modal sheet holds the screen: ⌘K does nothing then, as on a macOS sheet. Menus,
    /// popovers and pages still open the palette.
    pub fn modal_sheet(&self) -> bool {
        self.machines_dialog()
            || self.scripts.dialog()
            || self.create.dialog()
            || self.organize.dialog()
            || self.hub.captains.create.is_some()
            || self.hub.batches.start.is_some()
            || self.sidebar.confirm_delete.is_some()
            || self.git.remove.is_some()
            || self.git.actions.sheet.is_some()
            || self.git.actions.work.is_some()
            || self.settings.providers.sign_in.is_some()
            || self.settings.tools.form.is_some()
            || self.settings.accounts.sheet.is_some()
    }

    pub fn close_palette(&mut self) {
        self.palette.open = false;
        self.palette.folded.clear();
        self.palette.built = None;
        self.palette.query = TextEdit::default();
    }

    pub fn toggle_palette(&mut self, tx: &mut Tx) {
        if self.palette.open {
            self.close_palette();
        } else if !self.modal_sheet() {
            self.open_palette(tx);
        }
    }

    /// Builds the items again if what they come from changed, then filters. True when the rows
    /// changed.
    pub(crate) fn palette_refresh(&mut self) -> bool {
        let now = source(self);
        if self.palette.built.as_ref() != Some(&now) {
            let items = other_items(self);
            self.palette.index_threads(&self.store.shell, now.threads);
            self.palette.other_rows(items);
            self.palette.built = Some(now);
        }
        let filtered = self.palette.filter(&self.store.shell);
        // Thread extras (U4): the commander's message hits, under the palette's own rows.
        let revision = self.search_ui.palette_revision;
        if !filtered && self.palette.messages == Some(revision) {
            return false;
        }
        let own = self.palette.own;
        // A late fleet answer can insert a branch ahead of a highlighted command.
        // Keep Return on the same local item, regardless of how the sections grew.
        let selected = (!filtered)
            .then(|| self.palette.shown.get(self.palette.cursor).copied())
            .flatten();
        self.palette.items.truncate(own);
        self.palette.shown.retain(|&(_, i)| (i as usize) < own);
        let hits = crate::search::palette_items(self);
        for (n, hit) in hits.iter().enumerate() {
            let shown = &mut self.palette.shown;
            let at = if hit.section == Section::Threads {
                shown
                    .iter()
                    .rposition(|&(section, _)| section == Section::Threads)
                    .map(|last| last + 1)
                    .or_else(|| {
                        shown
                            .iter()
                            .position(|&(section, _)| section == Section::Messages)
                    })
                    .unwrap_or(shown.len())
            } else {
                shown.len()
            };
            shown.insert(at, (hit.section, (own + n) as u32));
        }
        self.palette.items.extend(hits);
        if let Some(row) = selected
            && (row.1 as usize) < own
            && let Some(at) = self.palette.shown.iter().position(|r| *r == row)
        {
            self.palette.cursor = at;
        }
        self.palette.messages = Some(revision);
        self.palette.rows_version = self.palette.rows_version.wrapping_add(1);
        self.palette.cursor = self
            .palette
            .cursor
            .min(self.palette.shown.len().saturating_sub(1));
        true
    }

    pub fn palette_move(&mut self, by: isize) {
        let last = self.palette.shown.len().saturating_sub(1);
        self.palette.cursor = self.palette.cursor.saturating_add_signed(by).min(last);
    }

    /// Only a finished search can offer a draft. The view and Return share
    /// this check so neither can create a thread while hits are still coming.
    fn palette_draft(&self) -> Option<&str> {
        let query = self.palette.query.text.trim();
        (self.palette.open
            && self.palette.shown.is_empty()
            && !query.is_empty()
            && !query.starts_with('>')
            && self.search_ui.palette_result == crate::search::Lookup::Answered
            && query == self.search_ui.palette_sent
            && self.search_ui.palette_hits.is_empty()
            && self
                .store
                .shell
                .projects
                .iter()
                .any(|p| !p.sidebar.archived && !p.sidebar.scratch))
        .then_some(query)
    }

    /// Runs the highlighted row, or row `at`.
    pub fn palette_run(&mut self, at: Option<usize>, tx: &mut Tx) {
        if let Some(query) = self.palette_draft() {
            let prompt = query.to_owned();
            self.close_palette();
            // The user just typed this text and chose New thread.
            if let Some(project) = self.new_thread_destination() {
                self.start_draft(project, prompt);
            }
            return;
        }
        let at = at.unwrap_or(self.palette.cursor);
        let Some(&(_, i)) = self.palette.shown.get(at) else {
            return;
        };
        let pick = self.palette.items[i as usize].pick.clone();
        // Thread extras (U4): a message hit isn't kept as a recent.
        if !matches!(pick, Pick::Message(_)) {
            self.palette.remember_pick(i as usize, pick.key());
            self.save_remembered();
        }
        self.close_palette();

        match pick {
            Pick::Thread(id) => self.open_search_thread(id),
            Pick::Project(id) => self.new_thread(id),
            Pick::Action(index) => {
                self.run_action(index, tx);
            }
            Pick::Machine(_) => self.open_machines(),
            Pick::Swarm(_) => {
                self.sidebar.closed = false;
                self.show_view(crate::sidebar::View::Threads, tx);
            }
            // Thread extras (U4)
            Pick::Message(n) => {
                if let Some(hit) = self.search_ui.palette_hits.get(n).cloned() {
                    self.open_hit(&hit);
                }
            }
        }
    }
}

/// Every frame while open: the items again if the state under them changed, and the rows for
/// the query.
pub fn poll(s: &mut State) -> bool {
    if !s.palette.open {
        // Warm once as the first shell arrives. No wake or view update is needed.
        if s.palette.indexed.is_none() && s.store.shell.seq.is_some() {
            s.palette.index_threads(&s.store.shell, thread_source(s));
        }
        return false;
    }
    s.palette_refresh()
}

/// The query field's keys: arrows choose, return runs, escape closes.
pub fn on_input_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    match key.key {
        Key::Down => s.palette_move(1),
        Key::Up => s.palette_move(-1),
        Key::Enter => s.palette_run(None, tx),
        Key::Escape => s.close_palette(),
        _ => return false,
    }
    true
}
