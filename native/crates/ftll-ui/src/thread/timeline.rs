//! The transcript's rows: which turn items are drawn, in what groups, and where a turn ends.
//!
//! A [`Timeline`] is rebuilt only when the thread's structure changes (an item appears or changes
//! status, a run starts or ends, the visibility mode changes). A streamed delta only bumps the
//! revision of the item it grew, so a delta costs the rows on screen that show it, never the
//! transcript. The view windows these rows with `virtual_rows`, so only visible rows are built.

use std::collections::{HashMap, HashSet};

use ftll_client::ThreadView;
use ftll_protocol::{
    Event, ItemStatus, RunId, RunStatus, StreamItem, ThreadId, TurnItem, TurnItemBody, TurnItemId,
};

/// Which tool calls the activity log shows. File changes always show: they are the work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum ToolVisibility {
    #[default]
    All,
    /// Only calls still running or failed.
    HideSuccessful,
    None,
}

impl ToolVisibility {
    pub const ALL: [ToolVisibility; 3] = [
        ToolVisibility::All,
        ToolVisibility::HideSuccessful,
        ToolVisibility::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ToolVisibility::All => "All tools",
            ToolVisibility::HideSuccessful => "Hide successful",
            ToolVisibility::None => "Hide tools",
        }
    }

    pub fn shows(self, item: &TurnItem) -> bool {
        match self {
            ToolVisibility::All => true,
            ToolVisibility::HideSuccessful => item.status != ItemStatus::Completed,
            ToolVisibility::None => false,
        }
    }
}

/// A run of tool calls longer than this shows its last few and folds the rest.
pub const FOLD_OVER: usize = 6;
pub const FOLDED_SHOWS: usize = 3;

/// One virtual row. Everything that can be long (a run of tool calls, a subagent's work) is
/// flattened into rows of its own, so expanding it mounts only what is on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// One item drawn on its own (an index into the thread's items), `depth` subagents deep.
    Item { index: usize, depth: u8 },
    /// One tool call in a turn's activity log; `last` ends its run of calls.
    Tool { index: usize, depth: u8, last: bool },
    /// Folds a long run of tool calls starting at `first`: `hidden` earlier calls are folded
    /// away, or none while the run is open.
    Fold { first: usize, hidden: usize, depth: u8 },
    /// A finished run: how it ended, how long it took, what it cost.
    TurnEnd(usize),
    /// The head of a finished run's work: "Worked for 6m 34s", folding the run's tool calls,
    /// reasoning and interim replies away until it is opened.
    TurnHead { run: usize, open: bool, calls: usize },
    /// Every file a finished run changed, as one card with a row per file.
    Changes(usize),
}

// Hub finish (H11)
/// The tools by which an agent asks or tells the user something: a turn that called one is for
/// them.
const FOR_THE_USER: [&str; 2] = ["project_hub", "ask_user"];

/// Whether a finished turn of an orchestrator ran in the background: a wake with no person's
/// event in it started it, and it neither asked nor told the user anything.
pub fn background(view: &ThreadView, items: &[usize]) -> bool {
    let mut woke = false;
    for &i in items {
        match &view.items[i].body {
            TurnItemBody::UserMessage { text, .. } => match ftll_protocol::hub::parse_wake(text) {
                Some(wake) if !wake.human => woke = true,
                _ => return false,
            },
            TurnItemBody::Tool { name, input, .. } => {
                let asks = FOR_THE_USER.iter().any(|t| name.ends_with(t))
                    && (name.ends_with("ask_user")
                        || input.get("action").and_then(|a| a.as_str()) == Some("notify_user"));
                if asks {
                    return false;
                }
            }
            TurnItemBody::UserInputRequest { .. } | TurnItemBody::ApprovalRequest { .. } => return false,
            _ => {}
        }
    }
    woke
}

/// Tool calls the activity log groups; everything else gets its own row.
pub fn is_tool(body: &TurnItemBody) -> bool {
    // Agents' visuals (V1): a visual is drawn on its own, never in the activity log.
    !crate::visual::is_visual(body)
        && matches!(
            body,
            TurnItemBody::CommandExecution { .. } | TurnItemBody::Tool { .. }
        )
}

/// The expansion key of the run of tool calls that starts with `first`.
pub fn fold_key(first: &TurnItemId) -> String {
    format!("group-{first}")
}

/// The expansion key of a finished run's work.
pub fn turn_key(run: &RunId) -> String {
    format!("turn-{run}")
}

/// What a finished run folds away behind its head: the work, not what it said last or what it
/// asked of you. File changes are collected into the run's changes card either way.
fn is_work(body: &TurnItemBody) -> bool {
    // Agents' visuals (V1): a visual stays when its run folds, like the run's last reply.
    !crate::visual::is_visual(body)
        && matches!(
            body,
            TurnItemBody::CommandExecution { .. }
                | TurnItemBody::Tool { .. }
                | TurnItemBody::Reasoning { .. }
                | TurnItemBody::Subagent { .. }
                | TurnItemBody::TodoList { .. }
                | TurnItemBody::AssistantMessage { .. }
        )
}

/// The expansion key of a subagent card.
pub fn card_key(card: &TurnItemId) -> String {
    format!("subagent-{card}")
}

#[derive(Debug, Default)]
pub struct Timeline {
    thread: Option<ThreadId>,
    mode: ToolVisibility,
    /// Composer: items of messages back in the queue, which show there, not here.
    queued: Vec<ftll_protocol::TurnItemId>,
    dirty: bool,
    pub rows: Vec<Row>,
    pub keys: Vec<String>,
    /// Leading rows copied from the source when a side conversation forked.
    pub(super) inherited_rows: usize,
    pub(super) goals: super::goal::Goals,
    /// Changes whenever `keys` change other than by appending, for `virtual_rows_version`.
    pub version: u64,
    /// Items done inside a subagent, by the subagent item.
    pub children: HashMap<TurnItemId, Vec<usize>>,
    /// Each item's subagent, for revisions that reach a card from deep inside it.
    parent_of: HashMap<TurnItemId, TurnItemId>,
    /// Each item's place in the thread's items.
    pub index_of: HashMap<TurnItemId, usize>,
    /// Only the final top-level error in the latest failed run offers recovery.
    pub(super) last_error: Option<(usize, bool)>,
    /// The usage item of each run.
    pub usage: HashMap<RunId, usize>,
    /// Finished runs drawn with a head, by their place in the thread's runs.
    pub headed: HashSet<usize>,
    /// The row each drawn item is in.
    pub row_of: HashMap<usize, usize>,
    /// Calls folded out of sight, with the first call of their run (whose fold opens them).
    pub folded_in: HashMap<usize, usize>,
    /// Each run's file changes, in transcript order, by the run's place in the thread's runs:
    /// its changes card and that card's revision read them without a pass over every item.
    pub changes: HashMap<usize, Vec<usize>>,
    statuses: HashMap<TurnItemId, ItemStatus>,
    // Hub finish (H11)
    /// "For me" in a swarm orchestrator's chat: a finished turn a wake started with no person's
    /// event in it, that asked nothing of the user, folds into its wake's card until opened.
    focus: bool,
    /// The runs folded that way at the last build, for the wake card that opens them.
    pub background: HashSet<RunId>,
    /// Bumped each time an item or anything inside it changes, so rows rebuild only when what
    /// they show changed.
    revisions: HashMap<TurnItemId, u64>,
    /// Bumped by each snapshot, which may change any item without saying which.
    generation: u64,
    /// Bumped by every change to the thread's content, so find knows its hits are stale.
    pub content: u64,
    /// How many turns drew a head for each run (a run split by another's items has two), so
    /// forgetting one keeps the run in `headed` while another still heads it.
    heads: HashMap<usize, usize>,
    /// Where each turn's scan and rows began at the last build, so a change inside the last
    /// turns rebuilds only them: a tool call in a 5,000-turn thread costs its turn, not the
    /// thread.
    turns: Vec<Turn>,
    /// The first turn of each run (`None` for items of no run).
    first_turn: HashMap<Option<RunId>, usize>,
    /// Each run's place in the thread's runs; the first run of an id wins.
    pub(super) run_at: HashMap<RunId, usize>,
    /// The thread's runs and items at the last build, with the id of the last of each: more of
    /// both since then, and the same last ones in place, means nothing moved.
    built_runs: usize,
    built_items: usize,
    last_run: Option<RunId>,
    last_item: Option<TurnItemId>,
    /// Since the last build: a change no turn holds alone (a snapshot, a mode, a fold, a
    /// parent), so every turn rebuilds.
    full: bool,
    /// Since the last build: items whose status changed, and runs that finished.
    touched_items: Vec<TurnItemId>,
    touched_runs: Vec<RunId>,
}

/// Where one turn began at the last build.
#[derive(Debug, Clone)]
struct Turn {
    run: Option<RunId>,
    /// The first item the turn's scan read: one past the last turn's last top-level item, so
    /// the subagent work and usage between two turns rescan with the later one.
    scan: usize,
    /// Its first row.
    row: usize,
    /// Its run's place in the thread's runs, when the run had finished and the turn drew a
    /// head for it.
    headed: Option<usize>,
}

impl Timeline {
    /// Notes what a stream item changes. Call before the store applies it.
    pub fn observe(&mut self, item: &StreamItem) {
        // git: a workspace status changes nothing in the transcript.
        if matches!(
            item,
            StreamItem::Git(_)
                | StreamItem::Fleet(_)
                | StreamItem::Hub(_)
                | StreamItem::Grep(_)
                | StreamItem::Automations(_)
                | StreamItem::Queue(_)
                | StreamItem::Board(_)
                // The fleet map (V2): link samples have nothing to do with a transcript.
                | StreamItem::Flows(_)
                // The generative canvas (G1): nor does the canvas.
                | StreamItem::Canvas(_)
        ) {
            return;
        }
        self.content += 1;
        match item {
            StreamItem::Thread(_) => {
                self.dirty = true;
                self.full = true;
                self.generation += 1;
            }
            StreamItem::Git(_)
            | StreamItem::Fleet(_)
            | StreamItem::Hub(_)
            | StreamItem::Grep(_)
            | StreamItem::Automations(_)
            | StreamItem::Queue(_)
            | StreamItem::Board(_)
            | StreamItem::Flows(_)
            | StreamItem::Canvas(_) => {}
            StreamItem::Event(record) => match &record.event {
                Event::ItemTextAppended { item, .. } => self.bump(item),
                Event::ItemUpserted { item } => {
                    // A parent added, corrected or dropped moves the item between cards. A new
                    // item only joins one, which rebuilding from its turn covers.
                    let known = self.statuses.contains_key(&item.id);
                    // Older satellites reused a usage item across runs. A replay can
                    // move it without changing its status or position in the transcript.
                    if known
                        && matches!(item.body, TurnItemBody::Usage { .. })
                        && self.index_of.get(&item.id)
                            != item.run.as_ref().and_then(|run| self.usage.get(run))
                    {
                        self.invalidate();
                    }
                    let before = match &item.parent {
                        Some(parent) => self.parent_of.insert(item.id.clone(), parent.clone()),
                        None => self.parent_of.remove(&item.id),
                    };
                    if before.as_ref() != item.parent.as_ref() {
                        self.dirty = true;
                        self.full |= known;
                    }
                    self.bump(&item.id);
                    if self.statuses.insert(item.id.clone(), item.status) != Some(item.status) {
                        self.dirty = true;
                        self.touched_items.push(item.id.clone());
                    }
                }
                // A new run has no items yet: its first item rebuilds the last turn.
                Event::RunStarted { .. } => self.dirty = true,
                Event::RunFinished { run, .. } => {
                    self.dirty = true;
                    self.touched_runs.push(run.clone());
                }
                _ => {}
            },
            StreamItem::Shell(_) => {}
        }
    }

    /// Bumps `item` and every subagent it sits in.
    fn bump(&mut self, item: &TurnItemId) {
        let mut at = Some(item.clone());
        // Bounded, so a cycle in bad data can't hang the UI.
        for _ in 0..64 {
            let Some(id) = at else { break };
            *self.revisions.entry(id.clone()).or_default() += 1;
            at = self.parent_of.get(&id).cloned();
        }
    }

    pub fn revision(&self, item: &TurnItemId) -> u64 {
        self.revisions.get(item).copied().unwrap_or(0)
    }

    pub fn set_mode(&mut self, mode: ToolVisibility) {
        if self.mode != mode {
            self.mode = mode;
            self.dirty = true;
            self.full = true;
        }
    }

    pub fn mode(&self) -> ToolVisibility {
        self.mode
    }

    // Hub finish (H11)
    /// Folds background turns away ("For me") or shows every turn ("All activity").
    pub fn set_focus(&mut self, focus: bool) {
        if self.focus != focus {
            self.focus = focus;
            self.dirty = true;
            self.full = true;
        }
    }

    pub fn focus(&self) -> bool {
        self.focus
    }

    /// Asks the next [`Self::sync`] to rebuild, as after a fold or card opens or closes.
    pub fn invalidate(&mut self) {
        self.dirty = true;
        self.full = true;
    }

    /// Rebuilds the rows if anything structural changed since the last call. `expanded` holds
    /// the open folds and cards.
    pub fn sync(&mut self, view: Option<&ThreadView>, expanded: &HashSet<String>) {
        let thread = view.map(|v| v.thread.id.clone());
        let queued: Vec<ftll_protocol::TurnItemId> = view
            .into_iter()
            .flat_map(|v| v.queue.iter().filter_map(|m| m.item.clone()))
            .collect();
        if queued != self.queued {
            self.queued = queued;
            self.dirty = true;
            self.full = true;
        }
        if !self.dirty && thread == self.thread {
            return;
        }
        self.dirty = false;
        if thread != self.thread {
            self.statuses.clear();
            self.revisions.clear();
            self.version += 1;
            self.full = true;
        }
        self.thread = thread;
        let Some(view) = view else {
            self.rows.clear();
            self.keys.clear();
            self.full = true;
            return;
        };
        if self.statuses.is_empty() {
            self.statuses = view.items.iter().map(|i| (i.id.clone(), i.status)).collect();
        }
        let from = if self.full {
            None
        } else {
            self.changed_from(view, expanded)
        };
        // Hub finish (H11): a full rebuild can change rows mid-list (a folded turn opening), so
        // it compares against the rows it replaces too.
        let replaced = from.is_none().then(|| std::mem::take(&mut self.keys));
        let start = match from {
            Some(turn) => self.forget_from(view, turn),
            None => {
                self.clear();
                0
            }
        };
        let from_row = self.rows.len();
        let old = self.keys.split_off(from_row);
        self.full = false;
        self.touched_items.clear();
        self.touched_runs.clear();
        self.scan(view, expanded, start);
        if !self.keys[from_row..].starts_with(&old)
            || replaced.is_some_and(|before| !self.keys.starts_with(&before))
        {
            self.version += 1;
        }
        #[cfg(debug_assertions)]
        if from.is_some() {
            self.check_against_a_full_build(view, expanded);
        }
    }

    /// The first turn a change since the last build can reach, when the turns before it are
    /// untouched: no item moved, and nothing in or after that turn reaches back into an
    /// earlier one (a subagent card's work, a run's changes, a turn's usage). `None` rebuilds
    /// every turn.
    fn changed_from(&self, view: &ThreadView, expanded: &HashSet<String>) -> Option<usize> {
        let (items, runs) = (self.built_items, self.built_runs);
        if self.turns.is_empty()
            || view.items.len() < items
            || view.runs.len() < runs
            || items.checked_sub(1).map(|i| &view.items[i].id) != self.last_item.as_ref()
            || runs.checked_sub(1).map(|r| &view.runs[r].id) != self.last_run.as_ref()
        {
            return None;
        }
        // The earliest item a change touched: a new item is past the old ones.
        let mut from = items;
        for id in &self.touched_items {
            from = from.min(self.index_of.get(id).copied().unwrap_or(items));
        }
        let mut turn = self.turns.partition_point(|t| t.scan <= from).saturating_sub(1);
        for run in &self.touched_runs {
            if let Some(&at) = self.first_turn.get(&Some(run.clone())) {
                turn = turn.min(at);
            }
        }
        let start = self.turns[turn].scan;
        for (index, item) in view.items.iter().enumerate().skip(start) {
            // A file change of a run met in an earlier turn joins that turn's changes card.
            if matches!(item.body, TurnItemBody::FileChange { .. })
                && self.first_turn.get(&item.run).is_some_and(|&t| t < turn)
            {
                return None;
            }
            // Subagent work across the line: an earlier card that is open draws it, or it sits
            // earlier than its card.
            if let Some(parent) = &item.parent
                && self.index_of.get(parent).is_some_and(|&p| p < start)
                && expanded.contains(&card_key(parent))
            {
                return None;
            }
            if index < items
                && self
                    .children
                    .get(&item.id)
                    .is_some_and(|work| work.iter().any(|&w| w < start))
            {
                return None;
            }
        }
        Some(turn)
    }

    /// Forgets what turns `turn` on put in the maps, rows and keys, leaving the state the build
    /// had just before it reached that turn. [`Self::changed_from`] made sure nothing before the
    /// turn depends on what follows.
    fn forget_from(&mut self, view: &ThreadView, turn: usize) -> usize {
        let start = self.turns[turn].scan;
        let row = self.turns[turn].row;
        for row in &self.rows[row..] {
            match *row {
                Row::Item { index, .. } | Row::Tool { index, .. } => {
                    self.row_of.remove(&index);
                }
                Row::Changes(run) => {
                    for index in self.changes.get(&run).into_iter().flatten() {
                        self.row_of.remove(index);
                    }
                }
                Row::Fold { .. } | Row::TurnEnd(_) | Row::TurnHead { .. } => {}
            }
        }
        self.rows.truncate(row);
        let mut runs = HashSet::new();
        for (index, item) in view.items.iter().enumerate().take(self.built_items).skip(start) {
            self.folded_in.remove(&index);
            if let Some(parent) = &item.parent
                && let Some(work) = self.children.get_mut(parent)
            {
                work.retain(|&index| index < start);
            }
            if let (Some(run), TurnItemBody::FileChange { .. }) = (&item.run, &item.body)
                && let Some(&at) = self.run_at.get(run)
            {
                runs.insert(at);
            }
        }
        for at in runs {
            if let Some(changes) = self.changes.get_mut(&at) {
                changes.retain(|&index| index < start);
            }
        }
        for (n, gone) in self.turns.drain(turn..).enumerate() {
            if let Some(at) = gone.headed
                && let Some(heads) = self.heads.get_mut(&at)
            {
                *heads -= 1;
                if *heads == 0 {
                    self.heads.remove(&at);
                    self.headed.remove(&at);
                }
            }
            if self.first_turn.get(&gone.run) == Some(&(turn + n)) {
                self.first_turn.remove(&gone.run);
            }
        }
        start
    }

    /// Forgets every turn, for a build from the first.
    fn clear(&mut self) {
        // Hub finish (H11)
        self.background.clear();
        self.children.clear();
        self.parent_of.clear();
        self.index_of.clear();
        self.usage.clear();
        self.headed.clear();
        self.heads.clear();
        self.row_of.clear();
        self.folded_in.clear();
        self.changes.clear();
        self.rows.clear();
        self.keys.clear();
        self.turns.clear();
        self.first_turn.clear();
        self.run_at.clear();
        self.built_runs = 0;
        self.last_run = None;
    }

    /// Builds the turns from item `start` on, after the ones already built.
    fn scan(&mut self, view: &ThreadView, expanded: &HashSet<String>, start: usize) {
        // Each run's place, found once: a lookup per turn or per item would make a long thread's
        // rebuild quadratic. The first run of an id wins, as a scan from the front would find.
        for (at, run) in view.runs.iter().enumerate().skip(self.built_runs) {
            self.run_at.entry(run.id.clone()).or_insert(at);
        }
        self.built_runs = view.runs.len();
        self.last_run = view.runs.last().map(|r| r.id.clone());
        self.built_items = view.items.len();
        self.last_item = view.items.last().map(|i| i.id.clone());
        let run_at = std::mem::take(&mut self.run_at);
        // Top-level items, split into turns by run, each with where its scan began.
        let mut turns: Vec<(Option<RunId>, Vec<usize>, usize)> = Vec::new();
        self.last_error = self.last_error.filter(|&(index, _)| index < start);
        self.goals.rewind(start);
        let mut scan = start;
        for (index, item) in view.items.iter().enumerate().skip(start) {
            // A run's changes card shows every file change of the run, even one in a subagent's
            // work or a queued message's.
            if let (Some(run), TurnItemBody::FileChange { .. }) = (&item.run, &item.body)
                && let Some(&at) = run_at.get(run)
            {
                self.changes.entry(at).or_default().push(index);
            }
            // Composer: a message back in the queue shows there while it waits.
            if self.queued.contains(&item.id) {
                continue;
            }
            self.index_of.insert(item.id.clone(), index);
            if let Some(parent) = &item.parent {
                self.children.entry(parent.clone()).or_default().push(index);
                self.parent_of.insert(item.id.clone(), parent.clone());
                continue;
            }
            if matches!(
                item.body,
                TurnItemBody::UserMessage { .. } | TurnItemBody::TodoList { .. }
            ) && item
                .run
                .as_ref()
                .and_then(|id| run_at.get(id))
                .is_some_and(|&at| matches!(view.runs[at].status, RunStatus::Running | RunStatus::Completed))
            {
                self.goals.observe(index, &item.body);
            }
            if let TurnItemBody::Error { message } = &item.body {
                self.last_error = Some((index, super::recovery::is_limit(message)));
            }
            if let TurnItemBody::Usage { .. } = item.body {
                if let Some(run) = &item.run {
                    self.usage.insert(run.clone(), index);
                }
                continue;
            }
            // OpenCode's question tool asks with no run of its own (a form names no work), so a
            // question between a run's items would split the run in two, each with its own head
            // and footer. A request with no run stays in the turn it was asked in.
            let request = matches!(
                item.body,
                TurnItemBody::UserInputRequest { .. } | TurnItemBody::ApprovalRequest { .. }
            );
            match turns.last_mut() {
                Some((run, items, _))
                    if *run == item.run || (request && item.run.is_none() && run.is_some()) =>
                {
                    items.push(index)
                }
                _ => turns.push((item.run.clone(), vec![index], scan)),
            }
            scan = index + 1;
        }
        let from_row = self.rows.len();
        // A fork copies the items with fresh run IDs, but only the new conversation
        // has RunStarted records. Keep this boundary with the virtual rows so typing
        // or streaming in the fork never has to walk the copied history.
        let mut inherited =
            view.thread.forked_from.as_ref().is_some_and(|o| o.side_chat) && self.inherited_rows >= from_row;
        self.inherited_rows = self.inherited_rows.min(from_row);
        let mut rows = std::mem::take(&mut self.rows);
        let mut folded = Vec::new();
        for (run, items, scan) in &turns {
            inherited = inherited
                && match run {
                    Some(id) => !run_at.contains_key(id),
                    None => view.items[items[0]]
                        .started_at
                        .is_some_and(|at| at < view.thread.created_at),
                };
            let finished = run
                .as_ref()
                .and_then(|run| run_at.get(run).copied())
                .filter(|&at| view.runs[at].status != RunStatus::Running);
            self.first_turn.entry(run.clone()).or_insert(self.turns.len());
            self.turns.push(Turn {
                run: run.clone(),
                scan: *scan,
                row: rows.len(),
                headed: None,
            });
            let Some(at) = finished else {
                self.emit(view, expanded, items, 0, &mut rows, &mut folded);
                if inherited {
                    self.inherited_rows = rows.len();
                }
                continue;
            };
            let open = expanded.contains(&turn_key(&view.runs[at].id));
            // Hub finish (H11): "For me" keeps only the wake of a turn that was not for the user.
            if self.focus && background(view, items) {
                self.background.insert(view.runs[at].id.clone());
                if !open {
                    let wake = items
                        .iter()
                        .copied()
                        .filter(|&i| matches!(view.items[i].body, TurnItemBody::UserMessage { .. }))
                        .collect::<Vec<_>>();
                    self.emit(view, expanded, &wake, 0, &mut rows, &mut folded);
                    continue;
                }
            }
            // The last thing the agent said stays in view; so does anything that isn't work.
            let last_reply = items
                .iter()
                .rev()
                .copied()
                .find(|&i| matches!(view.items[i].body, TurnItemBody::AssistantMessage { .. }));
            let body = |i: usize| &view.items[i].body;
            let head = items
                .iter()
                .position(|&i| !matches!(body(i), TurnItemBody::UserMessage { .. }))
                .unwrap_or(items.len());
            let (asked, rest) = items.split_at(head);
            let changes = rest
                .iter()
                .filter(|&&i| matches!(body(i), TurnItemBody::FileChange { .. }))
                .count();
            // Keep short sequences of calls in the conversation. Longer turns,
            // reasoning and intermediate replies still have a disclosure.
            let calls = rest.iter().filter(|&&i| is_tool(body(i))).count();
            let worked = calls > FOLD_OVER
                || rest
                    .iter()
                    .any(|&i| Some(i) != last_reply && is_work(body(i)) && !is_tool(body(i)));
            let shown: Vec<usize> = rest
                .iter()
                .copied()
                // Keep edits in the short activity log as well as the file
                // summary. Long runs only need the summary until expanded.
                .filter(|&i| {
                    !matches!(body(i), TurnItemBody::FileChange { .. })
                        || open
                        || (!worked && calls + changes <= FOLD_OVER)
                })
                .filter(|&i| !worked || open || Some(i) == last_reply || !is_work(body(i)))
                .collect();
            self.emit(view, expanded, asked, 0, &mut rows, &mut folded);
            if worked {
                if let Some(turn) = self.turns.last_mut() {
                    turn.headed = Some(at);
                }
                *self.heads.entry(at).or_default() += 1;
                self.headed.insert(at);
                rows.push(Row::TurnHead { run: at, open, calls });
            }
            self.emit(view, expanded, &shown, 0, &mut rows, &mut folded);
            if changes > 0 {
                rows.push(Row::Changes(at));
            }
            // A background summary has no reply to copy, fork or undo.
            if !matches!(items.as_slice(), [i] if matches!(body(*i), TurnItemBody::Compaction { reason, .. } if reason == "idle"))
            {
                rows.push(Row::TurnEnd(at));
            }
        }
        self.run_at = run_at;
        self.keys.extend(rows[from_row..].iter().map(|row| match *row {
            Row::Item { index, .. } | Row::Tool { index, .. } => format!("row-{}", view.items[index].id),
            Row::Fold { first, .. } => format!("fold-{}", view.items[first].id),
            Row::TurnEnd(run) => format!("end-{}", view.runs[run].id),
            Row::TurnHead { run, .. } => format!("head-{}", view.runs[run].id),
            Row::Changes(run) => format!("changes-{}", view.runs[run].id),
        }));
        for (at, row) in rows.iter().enumerate().skip(from_row) {
            match *row {
                Row::Item { index, .. } | Row::Tool { index, .. } => {
                    self.row_of.insert(index, at);
                }
                // A finished run's file changes are drawn in its changes card.
                Row::Changes(run) => {
                    for &index in self.changes.get(&run).into_iter().flatten() {
                        self.row_of.insert(index, at);
                    }
                }
                _ => {}
            }
        }
        self.folded_in.extend(folded);
        self.rows = rows;
    }

    /// Debug builds hold every partial build to a full one from scratch: the same rows, keys and
    /// maps, or the partial build missed a dependency.
    #[cfg(debug_assertions)]
    fn check_against_a_full_build(&self, view: &ThreadView, expanded: &HashSet<String>) {
        let mut full = Timeline {
            mode: self.mode,
            queued: self.queued.clone(),
            ..Timeline::default()
        };
        full.focus = self.focus;
        full.scan(view, expanded, 0);
        assert_eq!(self.rows, full.rows, "a partial rebuild drew other rows");
        assert_eq!(self.keys, full.keys);
        assert_eq!(self.row_of, full.row_of);
        assert_eq!(self.folded_in, full.folded_in);
        assert_eq!(self.headed, full.headed);
        assert_eq!(self.index_of, full.index_of);
        assert_eq!(self.children, full.children);
        assert_eq!(self.usage, full.usage);
        assert_eq!(self.last_error, full.last_error);
        assert_eq!(
            self.changes
                .iter()
                .filter(|(_, c)| !c.is_empty())
                .collect::<HashMap<_, _>>(),
            full.changes.iter().collect::<HashMap<_, _>>()
        );
        assert_eq!(self.first_turn, full.first_turn);
    }

    /// Rows for `items` at `depth`: runs of tool calls folded when long, and open subagent
    /// cards followed by their own work, one level deeper.
    fn emit(
        &self,
        view: &ThreadView,
        expanded: &HashSet<String>,
        items: &[usize],
        depth: u8,
        rows: &mut Vec<Row>,
        folded: &mut Vec<(usize, usize)>,
    ) {
        let mut calls: Vec<usize> = Vec::new();
        let flush = |calls: &mut Vec<usize>, rows: &mut Vec<Row>, folded: &mut Vec<(usize, usize)>| {
            if calls.is_empty() {
                return;
            }
            let first = calls[0];
            let mut shown: &[usize] = calls;
            if calls.len() > FOLD_OVER {
                let open = expanded.contains(&fold_key(&view.items[first].id));
                let hidden = if open { 0 } else { calls.len() - FOLDED_SHOWS };
                rows.push(Row::Fold { first, hidden, depth });
                folded.extend(calls[..hidden].iter().map(|&index| (index, first)));
                shown = &calls[hidden..];
            }
            let last = shown.len() - 1;
            for (n, &index) in shown.iter().enumerate() {
                rows.push(Row::Tool {
                    index,
                    depth,
                    last: n == last,
                });
            }
            calls.clear();
        };
        for &index in items {
            let item = &view.items[index];
            if is_tool(&item.body) {
                if self.mode.shows(item) {
                    calls.push(index);
                }
                continue;
            }
            flush(&mut calls, rows, folded);
            rows.push(Row::Item { index, depth });
            if matches!(item.body, TurnItemBody::Subagent { .. })
                && depth < 8
                && expanded.contains(&card_key(&item.id))
                && let Some(work) = self.children.get(&item.id)
            {
                self.emit(view, expanded, work, depth + 1, rows, folded);
            }
        }
        flush(&mut calls, rows, folded);
    }

    /// What a row's drawing depends on: its item, or for a card, also everything inside it.
    pub fn row_revision(&self, view: &ThreadView, row: &Row) -> u64 {
        let own = match *row {
            Row::Item { index, .. } | Row::Tool { index, .. } => {
                let item = &view.items[index].id;
                let steps = self.children.get(item).map_or(0, Vec::len) as u64;
                // Hub finish (H11): a wake's card reads whether its turn is folded.
                let folded = view.items[index]
                    .run
                    .as_ref()
                    .is_some_and(|run| self.focus && self.background.contains(run));
                self.revision(item)
                    .wrapping_mul(31)
                    .wrapping_add(steps)
                    .wrapping_add(u64::from(folded) << 40)
            }
            Row::Fold { first, hidden, .. } => {
                self.revision(&view.items[first].id).wrapping_add(hidden as u64)
            }
            Row::TurnHead { run, open, calls } => view.runs[run]
                .ended_at
                .unwrap_or(0)
                .unsigned_abs()
                .wrapping_mul(31)
                .wrapping_add((calls as u64) * 2 + u64::from(open)),
            Row::Changes(run) => self.changes.get(&run).into_iter().flatten().fold(0u64, |h, &i| {
                h.wrapping_mul(31).wrapping_add(self.revision(&view.items[i].id))
            }),
            Row::TurnEnd(run) => view.runs[run].ended_at.unwrap_or(0).unsigned_abs().wrapping_add(
                self.usage
                    .get(&view.runs[run].id)
                    .map_or(0, |i| self.revision(&view.items[*i].id)),
            ),
        };
        own.wrapping_add(self.generation.wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }
}
