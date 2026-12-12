//! The command palette (⌘K): threads, projects, actions, settings, appearance, machines and
//! swarms in one list, fuzzy and keyboard-first, with recent picks first. `>` lists actions only.
//!
//! - [`index`]: the search, built when the palette opens and per keystroke allocation-free.
//! - [`view`]: the overlay, `ftll-design`'s palette glass.
//!
//! What it lists comes from the state (the shell's threads and projects, the fleet, the
//! swarms) and the action registry (`crate::keys`), filtered by each action's `when`.

pub mod index;
pub mod scenes;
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
            Section::Waiting => "Waiting on you",
            Section::Threads => "Threads",
            Section::Projects => "Projects",
            Section::Commands => "Commands",
            Section::Machines => "Machines",
            Section::Swarms => "Swarms",
            // Thread extras (U4)
            Section::Messages => "Messages",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Item {
    pub pick: Pick,
    pub label: String,
    /// What it is, to the right of its name: a thread's project, an action's group.
    /// Shared: every thread of a project names the same project.
    pub kind: std::rc::Rc<str>,
    pub status: Option<Status>,
    pub section: Section,
}

/// How many threads and commands the palette offers before anything is typed.
const OPENING_THREADS: usize = 8;
const OPENING_COMMANDS: usize = 8;

#[derive(Default)]
pub struct Palette {
    pub open: bool,
    pub query: TextEdit,
    /// The highlighted row of [`Palette::shown`].
    pub cursor: usize,
    pub items: Vec<Item>,
    index: index::Index,
    /// What the items were built from, so they're built again when it changes.
    built: Option<Source>,
    /// The query the results are for, and its folded bytes.
    filtered: Option<String>,
    folded: Vec<u8>,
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

/// What the item list is built from.
#[derive(Debug, Clone, PartialEq)]
struct Source {
    shell: Option<ftll_protocol::Seq>,
    threads: usize,
    projects: usize,
    swarms: usize,
    machines: usize,
    keys: u64,
    context: when::Context,
}

fn source(s: &State) -> Source {
    Source {
        shell: s.store.shell.seq,
        threads: s.store.shell.threads.len(),
        projects: s.store.shell.projects.len(),
        swarms: s.orchestrators.len(),
        machines: s.store.fleet.as_ref().map_or(0, |f| f.machines.len()),
        keys: s.keys.keymap.generation,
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

/// Every item the palette can show now, in its natural order.
pub fn items(s: &State) -> Vec<Item> {
    let shell = &s.store.shell;
    // Each project found once, not twice per thread by a scan, with its name shared by its threads.
    let mut projects: std::collections::HashMap<&ProjectId, (&ftll_protocol::Project, std::rc::Rc<str>)> =
        std::collections::HashMap::with_capacity(shell.projects.len());
    for p in &shell.projects {
        projects
            .entry(&p.id)
            .or_insert_with(|| (p, p.name.as_str().into()));
    }
    let no_project: std::rc::Rc<str> = "".into();
    let mut out = Vec::with_capacity(shell.threads.len() + shell.projects.len() + registry().len());
    for t in &shell.threads {
        let project = projects.get(&t.project);
        if t.sidebar.shelf == ftll_protocol::Shelf::Archived
            || project.is_some_and(|(p, _)| p.sidebar.archived)
        {
            continue;
        }
        let waits = Glance::of(t).is_some_and(Glance::waits);
        out.push(Item {
            pick: Pick::Thread(t.id.clone()),
            label: t.title.clone(),
            kind: project.map_or_else(|| no_project.clone(), |(_, name)| name.clone()),
            status: status(t),
            section: if waits { Section::Waiting } else { Section::Threads },
        });
    }
    for p in shell
        .projects
        .iter()
        .filter(|p| !p.sidebar.archived && !p.sidebar.scratch)
    {
        out.push(Item {
            pick: Pick::Project(p.id.clone()),
            label: format!("New thread in {}", p.name),
            kind: "Project".into(),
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
                label: a.title.into(),
                kind: a.group.title().into(),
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
                kind: "Machine".into(),
                status: Some(if online { Status::Online } else { Status::Offline }),
                section: Section::Machines,
            });
        }
    }
    for o in &s.orchestrators {
        out.push(Item {
            pick: Pick::Swarm(o.id.clone()),
            label: o.name.clone(),
            kind: "Swarm".into(),
            status: (o.waiting > 0)
                .then_some(Status::Waiting)
                .or(o.running.then_some(Status::Running)),
            section: Section::Swarms,
        });
    }
    out
}

impl Palette {
    fn rebuild(&mut self, items: Vec<Item>) {
        self.index.clear();
        // Resolve recent picks while scoring them. Threads can number in the tens of thousands,
        // so look their ids up once each, without parsing every saved key for every thread.
        let threads: std::collections::HashMap<_, _> = self
            .recents
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(at, key)| key.strip_prefix("thread:").map(|id| (id, at)))
            .collect();
        self.recent_rows.clear();
        self.recent_rows.resize(self.recents.len(), None);
        for (i, item) in items.iter().enumerate() {
            let recent = match &item.pick {
                Pick::Thread(id) => threads.get(id.as_str()).copied(),
                _ => self.recents.iter().position(|r| item.pick.is(r)),
            };
            if let Some(at) = recent {
                self.recent_rows[at].get_or_insert(i);
            }
            let lift = recent.map_or(0, |at| ((RECENTS - at) * 15) as u32)
                + if item.section == Section::Waiting { 40 } else { 0 };
            self.index.push(&item.label, &item.kind, lift);
        }
        self.items = items;
        self.filtered = None;
        // Thread extras (U4)
        self.own = self.items.len();
        self.messages = None;
    }

    /// The rows for the query as typed. Allocates nothing once the lists have grown. True when
    /// they changed.
    fn filter(&mut self) -> bool {
        let text = self.query.text.as_str();
        if self.filtered.as_deref() == Some(text) {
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
        if query.is_empty() {
            self.opening(commands_only);
            return true;
        }
        self.folded.clear();
        index::fold_into(&mut self.folded, query);
        self.index.search(&self.folded, &mut self.hits);
        if commands_only {
            let items = &self.items;
            self.hits
                .retain(|&(_, i)| matches!(items[i as usize].pick, Pick::Action(_)));
        }
        // Each section where its best match ranks, its items by score within it.
        let mut rank = [u8::MAX; 8];
        let mut next = 0;
        for &(_, i) in &self.hits {
            let section = self.items[i as usize].section as usize;
            if rank[section] == u8::MAX {
                rank[section] = next;
                next += 1;
            }
        }
        let items = &self.items;
        self.shown
            .extend(self.hits.iter().map(|&(_, i)| (items[i as usize].section, i)));
        self.shown.sort_by_key(|&(section, _)| rank[section as usize]);
        true
    }

    /// Before anything is typed: recent picks, what waits on you, the newest threads, then
    /// commands.
    fn opening(&mut self, commands_only: bool) {
        let mut taken = vec![false; self.items.len()];
        for &i in self.recent_rows.iter().flatten() {
            if !commands_only || matches!(self.items[i].pick, Pick::Action(_)) {
                taken[i] = true;
                self.shown.push((Section::Recent, i as u32));
            }
        }
        let mut threads = 0;
        let mut commands = 0;
        for (i, it) in self.items.iter().enumerate() {
            if taken[i] {
                continue;
            }
            let show = match it.section {
                Section::Waiting => !commands_only,
                Section::Threads if !commands_only && threads < OPENING_THREADS => {
                    threads += 1;
                    true
                }
                Section::Commands if commands_only || commands < OPENING_COMMANDS => {
                    commands += 1;
                    true
                }
                _ => false,
            };
            if show {
                self.shown.push((it.section, i as u32));
            }
        }
        // Headings in their order; a stable sort keeps recency and activity within each.
        self.shown.sort_by_key(|&(section, _)| section);
    }
}

impl State {
    pub fn open_palette(&mut self, tx: &mut Tx) {
        self.palette.open = true;
        self.palette.query = TextEdit::default();
        self.palette.cursor = 0;
        self.sidebar.menu = None;
        self.palette_refresh();
        tx.focus("palette-query", false);
    }

    pub fn close_palette(&mut self) {
        self.palette.open = false;
        self.palette.query = TextEdit::default();
    }

    pub fn toggle_palette(&mut self, tx: &mut Tx) {
        if self.palette.open {
            self.close_palette();
        } else {
            self.open_palette(tx);
        }
    }

    /// Builds the items again if what they come from changed, then filters. True when the rows
    /// changed.
    pub(crate) fn palette_refresh(&mut self) -> bool {
        let now = source(self);
        if self.palette.built.as_ref() != Some(&now) {
            let items = items(self);
            self.palette.rebuild(items);
            self.palette.built = Some(now);
        }
        let filtered = self.palette.filter();
        // Thread extras (U4): the commander's message hits, under the palette's own rows.
        let revision = self.search_ui.palette_revision;
        if !filtered && self.palette.messages == Some(revision) {
            return false;
        }
        let own = self.palette.own;
        self.palette.items.truncate(own);
        self.palette
            .shown
            .retain(|(section, _)| *section != Section::Messages);
        let hits = crate::search::palette_items(self);
        for n in 0..hits.len() {
            self.palette.shown.push((Section::Messages, (own + n) as u32));
        }
        self.palette.items.extend(hits);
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

    /// Runs the highlighted row, or row `at`.
    pub fn palette_run(&mut self, at: Option<usize>, tx: &mut Tx) {
        let at = at.unwrap_or(self.palette.cursor);
        let Some(&(_, i)) = self.palette.shown.get(at) else {
            return;
        };
        let pick = self.palette.items[i as usize].pick.clone();
        // Thread extras (U4): a message hit isn't kept as a recent.
        if !matches!(pick, Pick::Message(_)) {
            let key = pick.key();
            self.palette.recents.retain(|r| *r != key);
            self.palette.recents.insert(0, key);
            self.palette.recents.truncate(RECENTS);
            self.save_remembered();
        }
        self.close_palette();
        // The next open ranks with the new recents.
        self.palette.built = None;
        match pick {
            Pick::Thread(id) => self.open_thread(id),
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
