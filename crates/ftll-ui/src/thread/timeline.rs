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
    TurnHead { run: usize, open: bool },
    /// Every file a finished run changed, as one card with a row per file.
    Changes(usize),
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
    /// Changes whenever `keys` change other than by appending, for `virtual_rows_version`.
    pub version: u64,
    /// Items done inside a subagent, by the subagent item.
    pub children: HashMap<TurnItemId, Vec<usize>>,
    /// Each item's subagent, for revisions that reach a card from deep inside it.
    parent_of: HashMap<TurnItemId, TurnItemId>,
    /// Each item's place in the thread's items.
    pub index_of: HashMap<TurnItemId, usize>,
    /// The usage item of each run.
    pub usage: HashMap<RunId, usize>,
    /// Finished runs drawn with a head, by their place in the thread's runs.
    pub headed: HashSet<usize>,
    /// The row each drawn item is in.
    pub row_of: HashMap<usize, usize>,
    /// Calls folded out of sight, with the first call of their run (whose fold opens them).
    pub folded_in: HashMap<usize, usize>,
    statuses: HashMap<TurnItemId, ItemStatus>,
    /// Bumped each time an item or anything inside it changes, so rows rebuild only when what
    /// they show changed.
    revisions: HashMap<TurnItemId, u64>,
    /// Bumped by each snapshot, which may change any item without saying which.
    generation: u64,
    /// Bumped by every change to the thread's content, so find knows its hits are stale.
    pub content: u64,
    pub rebuilds: u64,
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
        ) {
            return;
        }
        self.content += 1;
        match item {
            StreamItem::Thread(_) => {
                self.dirty = true;
                self.generation += 1;
            }
            StreamItem::Git(_)
            | StreamItem::Fleet(_)
            | StreamItem::Hub(_)
            | StreamItem::Grep(_)
            | StreamItem::Automations(_)
            | StreamItem::Queue(_)
            | StreamItem::Board(_) => {}
            StreamItem::Event(record) => match &record.event {
                Event::ItemTextAppended { item, .. } => self.bump(item),
                Event::ItemUpserted { item } => {
                    // A parent added, corrected or dropped moves the item between cards.
                    let before = match &item.parent {
                        Some(parent) => self.parent_of.insert(item.id.clone(), parent.clone()),
                        None => self.parent_of.remove(&item.id),
                    };
                    if before.as_ref() != item.parent.as_ref() {
                        self.dirty = true;
                    }
                    self.bump(&item.id);
                    if self.statuses.insert(item.id.clone(), item.status) != Some(item.status) {
                        self.dirty = true;
                    }
                }
                Event::RunStarted { .. } | Event::RunFinished { .. } => self.dirty = true,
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
        }
    }

    pub fn mode(&self) -> ToolVisibility {
        self.mode
    }

    /// Asks the next [`Self::sync`] to rebuild, as after a fold or card opens or closes.
    pub fn invalidate(&mut self) {
        self.dirty = true;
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
        }
        if !self.dirty && thread == self.thread {
            return;
        }
        self.dirty = false;
        if thread != self.thread {
            self.statuses.clear();
            self.revisions.clear();
            self.version += 1;
        }
        self.thread = thread;
        let Some(view) = view else {
            self.rows.clear();
            self.keys.clear();
            return;
        };
        if self.statuses.is_empty() {
            self.statuses = view.items.iter().map(|i| (i.id.clone(), i.status)).collect();
        }
        let old = std::mem::take(&mut self.keys);
        self.build(view, expanded);
        if !self.keys.starts_with(&old) {
            self.version += 1;
        }
        self.rebuilds += 1;
    }

    fn build(&mut self, view: &ThreadView, expanded: &HashSet<String>) {
        self.children.clear();
        self.parent_of.clear();
        self.index_of.clear();
        self.usage.clear();
        self.headed.clear();
        self.row_of.clear();
        self.folded_in.clear();
        // Top-level items, split into turns by run.
        let mut turns: Vec<(Option<RunId>, Vec<usize>)> = Vec::new();
        for (index, item) in view.items.iter().enumerate() {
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
            if let TurnItemBody::Usage { .. } = item.body {
                if let Some(run) = &item.run {
                    self.usage.insert(run.clone(), index);
                }
                continue;
            }
            match turns.last_mut() {
                Some((run, items)) if *run == item.run => items.push(index),
                _ => turns.push((item.run.clone(), vec![index])),
            }
        }
        let mut rows = Vec::new();
        let mut folded = Vec::new();
        let mut headed = HashSet::new();
        for (run, items) in &turns {
            let finished = run.as_ref().and_then(|run| {
                view.runs
                    .iter()
                    .position(|r| &r.id == run && r.status != RunStatus::Running)
            });
            let Some(at) = finished else {
                self.emit(view, expanded, items, 0, &mut rows, &mut folded);
                continue;
            };
            let open = expanded.contains(&turn_key(&view.runs[at].id));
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
                .any(|&i| matches!(body(i), TurnItemBody::FileChange { .. }));
            let worked = rest.iter().any(|&i| Some(i) != last_reply && is_work(body(i)));
            let shown: Vec<usize> = rest
                .iter()
                .copied()
                .filter(|&i| !matches!(body(i), TurnItemBody::FileChange { .. }))
                .filter(|&i| open || Some(i) == last_reply || !is_work(body(i)))
                .collect();
            self.emit(view, expanded, asked, 0, &mut rows, &mut folded);
            if worked {
                headed.insert(at);
                rows.push(Row::TurnHead { run: at, open });
            }
            self.emit(view, expanded, &shown, 0, &mut rows, &mut folded);
            if changes {
                rows.push(Row::Changes(at));
            }
            rows.push(Row::TurnEnd(at));
        }
        self.keys = rows
            .iter()
            .map(|row| match *row {
                Row::Item { index, .. } | Row::Tool { index, .. } => format!("row-{}", view.items[index].id),
                Row::Fold { first, .. } => format!("fold-{}", view.items[first].id),
                Row::TurnEnd(run) => format!("end-{}", view.runs[run].id),
                Row::TurnHead { run, .. } => format!("head-{}", view.runs[run].id),
                Row::Changes(run) => format!("changes-{}", view.runs[run].id),
            })
            .collect();
        for (at, row) in rows.iter().enumerate() {
            match *row {
                Row::Item { index, .. } | Row::Tool { index, .. } => {
                    self.row_of.insert(index, at);
                }
                // A finished run's file changes are drawn in its changes card.
                Row::Changes(run) => {
                    let id = &view.runs[run].id;
                    for (index, item) in view.items.iter().enumerate() {
                        if item.run.as_ref() == Some(id)
                            && matches!(item.body, TurnItemBody::FileChange { .. })
                        {
                            self.row_of.insert(index, at);
                        }
                    }
                }
                _ => {}
            }
        }
        self.folded_in.extend(folded);
        self.headed = headed;
        self.rows = rows;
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
                self.revision(item).wrapping_mul(31).wrapping_add(steps)
            }
            Row::Fold { first, hidden, .. } => {
                self.revision(&view.items[first].id).wrapping_add(hidden as u64)
            }
            Row::TurnHead { run, open } => view.runs[run]
                .ended_at
                .unwrap_or(0)
                .unsigned_abs()
                .wrapping_add(u64::from(open)),
            Row::Changes(run) => {
                let id = &view.runs[run].id;
                view.items
                    .iter()
                    .filter(|i| {
                        i.run.as_ref() == Some(id) && matches!(i.body, TurnItemBody::FileChange { .. })
                    })
                    .fold(0u64, |h, i| h.wrapping_mul(31).wrapping_add(self.revision(&i.id)))
            }
            Row::TurnEnd(run) => view.runs[run].ended_at.unwrap_or(0).unsigned_abs().wrapping_add(
                self.usage
                    .get(&view.runs[run].id)
                    .map_or(0, |i| self.revision(&view.items[*i].id)),
            ),
        };
        own.wrapping_add(self.generation.wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }
}

#[cfg(test)]
mod tests {
    use ftll_protocol::{EventRecord, Run, Seq, Thread, ThreadSnapshot, ThreadStatus, TokenUsage};

    use super::*;

    fn item(id: &str, run: &str, status: ItemStatus, body: TurnItemBody) -> TurnItem {
        TurnItem {
            id: id.into(),
            thread: "t".into(),
            run: Some(run.into()),
            ordinal: 0,
            status,
            body,
            parent: None,
            started_at: None,
            ended_at: None,
        }
    }

    fn tool(id: &str, status: ItemStatus) -> TurnItem {
        item(
            id,
            "r1",
            status,
            TurnItemBody::Tool {
                name: "read".into(),
                input: serde_json::Value::Null,
                output: None,
                images: vec![],
                metadata: serde_json::Value::Null,
            },
        )
    }

    fn text(id: &str, run: &str) -> TurnItem {
        item(
            id,
            run,
            ItemStatus::Completed,
            TurnItemBody::AssistantMessage {
                text: "hi".into(),
                streaming: false,
            },
        )
    }

    fn view(items: Vec<TurnItem>, runs: &[(&str, RunStatus)]) -> ThreadView {
        let mut items = items;
        for (n, item) in items.iter_mut().enumerate() {
            item.ordinal = n as u64;
        }
        ThreadView::from_snapshot(ThreadSnapshot {
            seq: Seq(1),
            thread: Thread {
                runtime_mode: Default::default(),
                grants: Vec::new(),
                project_config: true,
                id: "t".into(),
                project: "p".into(),
                title: String::new(),
                backend: "opencode".into(),
                model: None,
                variant: None,
                status: ThreadStatus::Idle,
                created_at: 0,
                updated_at: 0,
                sidebar: Default::default(),
                workspace: None,
                pr: None,
                machine: None,
                forked_from: None,
            },
            runs: runs
                .iter()
                .map(|(id, status)| Run {
                    id: (*id).into(),
                    thread: "t".into(),
                    status: *status,
                    started_at: 0,
                    ended_at: Some(1000),
                })
                .collect(),
            items,
            log: None,
            queue: Vec::new(),
            usage: None,
            session_from: None,
            undelivered: Vec::new(),
        })
    }

    fn item_row(index: usize) -> Row {
        Row::Item { index, depth: 0 }
    }

    fn tool_row(index: usize, last: bool) -> Row {
        Row::Tool {
            index,
            depth: 0,
            last,
        }
    }

    fn rows(view: &ThreadView, mode: ToolVisibility) -> Vec<Row> {
        let mut timeline = Timeline::default();
        timeline.set_mode(mode);
        timeline.sync(Some(view), &HashSet::new());
        timeline.rows
    }

    #[test]
    fn consecutive_tool_calls_group_and_finished_turns_end() {
        let mut child = tool("c1", ItemStatus::Completed);
        child.parent = Some("sub".into());
        let usage = item(
            "u",
            "r1",
            ItemStatus::Completed,
            TurnItemBody::Usage {
                usage: TokenUsage::default(),
            },
        );
        let v = view(
            vec![
                tool("a", ItemStatus::Completed),
                tool("b", ItemStatus::Failed),
                child,
                text("m", "r1"),
                usage,
                tool("c", ItemStatus::Running),
                text("n", "r2"),
            ],
            &[("r1", RunStatus::Completed), ("r2", RunStatus::Running)],
        );
        let mut timeline = Timeline::default();
        let open: HashSet<String> = [turn_key(&RunId::from("r1"))].into();
        timeline.sync(Some(&v), &open);
        assert_eq!(
            timeline.rows,
            [
                Row::TurnHead { run: 0, open: true },
                tool_row(0, false),
                tool_row(1, true),
                item_row(3),
                tool_row(5, true),
                Row::TurnEnd(0),
                item_row(6),
            ]
        );
        assert_eq!(timeline.children[&TurnItemId::from("sub")], [2]);
        assert_eq!(timeline.usage[&RunId::from("r1")], 4);
        assert_eq!(timeline.keys[0], "head-r1");
        assert_eq!(timeline.keys[5], "end-r1");
    }

    /// A finished run folds its work behind its head: what it said last, what it asked and what
    /// went wrong stay; its file changes move into one changes card before its end.
    #[test]
    fn a_finished_turn_folds_its_work_and_collects_its_changes() {
        let file = item(
            "f",
            "r1",
            ItemStatus::Completed,
            TurnItemBody::FileChange {
                path: "a.rs".into(),
                diffs: vec![],
            },
        );
        let error = item(
            "e",
            "r1",
            ItemStatus::Completed,
            TurnItemBody::Error {
                message: "boom".into(),
            },
        );
        let ask = item(
            "q",
            "r1",
            ItemStatus::Completed,
            TurnItemBody::UserMessage {
                text: "go".into(),
                attachments: Vec::new(),
            },
        );
        let v = view(
            vec![
                ask,
                text("early", "r1"),
                tool("a", ItemStatus::Completed),
                file,
                error,
                text("last", "r1"),
                tool("b", ItemStatus::Running),
            ],
            &[("r1", RunStatus::Completed)],
        );
        let mut timeline = Timeline::default();
        timeline.sync(Some(&v), &HashSet::new());
        assert_eq!(
            timeline.rows,
            [
                item_row(0),
                Row::TurnHead { run: 0, open: false },
                item_row(4),
                item_row(5),
                Row::Changes(0),
                Row::TurnEnd(0),
            ]
        );
        assert!(timeline.headed.contains(&0));
        assert_eq!(
            timeline.row_of[&3], 4,
            "find and file links land on the changes card"
        );

        // A run with nothing to fold has no head.
        let v = view(vec![text("only", "r1")], &[("r1", RunStatus::Completed)]);
        timeline = Timeline::default();
        timeline.sync(Some(&v), &HashSet::new());
        assert_eq!(timeline.rows, [item_row(0), Row::TurnEnd(0)]);
    }

    #[test]
    fn visibility_modes_hide_tool_calls() {
        let v = view(
            vec![
                tool("a", ItemStatus::Completed),
                tool("b", ItemStatus::Failed),
                text("m", "r1"),
            ],
            &[("r1", RunStatus::Running)],
        );
        assert_eq!(
            rows(&v, ToolVisibility::All),
            [tool_row(0, false), tool_row(1, true), item_row(2)]
        );
        assert_eq!(
            rows(&v, ToolVisibility::HideSuccessful),
            [tool_row(1, true), item_row(2)]
        );
        assert_eq!(rows(&v, ToolVisibility::None), [item_row(2)]);
    }

    #[test]
    fn a_delta_rebuilds_nothing_and_a_new_item_appends() {
        let mut v = view(vec![text("m", "r1")], &[("r1", RunStatus::Running)]);
        let mut timeline = Timeline::default();
        timeline.sync(Some(&v), &HashSet::new());
        let (rebuilds, version) = (timeline.rebuilds, timeline.version);
        let record = |seq, event| {
            StreamItem::Event(EventRecord {
                seq: Seq(seq),
                at: 0,
                event,
            })
        };
        let delta = record(
            2,
            Event::ItemTextAppended {
                thread: "t".into(),
                item: "m".into(),
                text: " there".into(),
            },
        );
        timeline.observe(&delta);
        timeline.sync(Some(&v), &HashSet::new());
        assert_eq!(timeline.rebuilds, rebuilds, "a delta is not structural");
        assert_eq!(timeline.revision(&"m".into()), 1);

        let mut next = text("n", "r1");
        next.ordinal = 1;
        let upsert = record(3, Event::ItemUpserted { item: next });
        timeline.observe(&upsert);
        if let StreamItem::Event(r) = &upsert {
            v.apply(r);
        }
        timeline.sync(Some(&v), &HashSet::new());
        assert_eq!(timeline.rebuilds, rebuilds + 1);
        assert_eq!(timeline.version, version, "appending keeps the keys' version");
        assert_eq!(timeline.rows.len(), 2);
    }

    fn subagent(id: &str) -> TurnItem {
        item(
            id,
            "r1",
            ItemStatus::Running,
            TurnItemBody::Subagent {
                session: "s".into(),
                agent: "explore".into(),
                description: "d".into(),
                prompt: "p".into(),
                result: None,
            },
        )
    }

    fn child(mut item: TurnItem, parent: &str) -> TurnItem {
        item.parent = Some(parent.into());
        item
    }

    /// Review item 13: opening a long run of calls adds rows, never one row holding them all.
    #[test]
    fn a_long_run_of_calls_folds_into_rows_and_opens_into_more_rows() {
        let calls: Vec<TurnItem> = (0..2000)
            .map(|n| tool(&format!("t{n}"), ItemStatus::Completed))
            .collect();
        let v = view(calls, &[("r1", RunStatus::Running)]);
        let mut timeline = Timeline::default();
        timeline.sync(Some(&v), &HashSet::new());
        assert_eq!(
            timeline.rows,
            [
                Row::Fold {
                    first: 0,
                    hidden: 1997,
                    depth: 0
                },
                tool_row(1997, false),
                tool_row(1998, false),
                tool_row(1999, true),
            ]
        );
        timeline.invalidate();
        timeline.sync(Some(&v), &HashSet::from([fold_key(&"t0".into())]));
        assert_eq!(
            timeline.rows.len(),
            2001,
            "one row per call, so only those on screen mount"
        );
        assert_eq!(timeline.row_of[&0], 1);
    }

    #[test]
    fn an_open_card_is_followed_by_its_work_one_level_deeper() {
        let v = view(
            vec![
                subagent("card"),
                child(subagent("inner"), "card"),
                child(text("deep", "r1"), "inner"),
                child(tool("read", ItemStatus::Completed), "card"),
                text("after", "r1"),
            ],
            &[("r1", RunStatus::Running)],
        );
        let mut timeline = Timeline::default();
        timeline.sync(Some(&v), &HashSet::new());
        assert_eq!(
            timeline.rows,
            [item_row(0), item_row(4)],
            "closed cards hide their work"
        );
        timeline.invalidate();
        let open = HashSet::from([card_key(&"card".into()), card_key(&"inner".into())]);
        timeline.sync(Some(&v), &open);
        assert_eq!(
            timeline.rows,
            [
                item_row(0),
                Row::Item { index: 1, depth: 1 },
                Row::Item { index: 2, depth: 2 },
                Row::Tool {
                    index: 3,
                    depth: 1,
                    last: true
                },
                item_row(4),
            ]
        );
    }

    /// Review item 7: a delta deep inside open cards changes every card it sits in.
    #[test]
    fn a_grandchild_delta_reaches_every_card_above_it() {
        let v = view(
            vec![
                subagent("card"),
                child(subagent("inner"), "card"),
                child(text("deep", "r1"), "inner"),
            ],
            &[("r1", RunStatus::Running)],
        );
        let mut timeline = Timeline::default();
        timeline.sync(Some(&v), &HashSet::new());
        let before = [
            timeline.revision(&"card".into()),
            timeline.revision(&"inner".into()),
        ];
        timeline.observe(&StreamItem::Event(EventRecord {
            seq: Seq(2),
            at: 0,
            event: Event::ItemTextAppended {
                thread: "t".into(),
                item: "deep".into(),
                text: " more".into(),
            },
        }));
        let after = [
            timeline.revision(&"card".into()),
            timeline.revision(&"inner".into()),
        ];
        assert!(
            after[0] > before[0] && after[1] > before[1],
            "{before:?} -> {after:?}"
        );
    }
}
