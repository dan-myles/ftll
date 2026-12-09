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
}

/// Tool calls the activity log groups; everything else gets its own row.
pub fn is_tool(body: &TurnItemBody) -> bool {
    matches!(
        body,
        TurnItemBody::CommandExecution { .. } | TurnItemBody::Tool { .. }
    )
}

/// The expansion key of the run of tool calls that starts with `first`.
pub fn fold_key(first: &TurnItemId) -> String {
    format!("group-{first}")
}

/// The expansion key of a subagent card.
pub fn card_key(card: &TurnItemId) -> String {
    format!("subagent-{card}")
}

#[derive(Debug, Default)]
pub struct Timeline {
    thread: Option<ThreadId>,
    mode: ToolVisibility,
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
        if matches!(item, StreamItem::Git(_)) {
            return;
        }
        self.content += 1;
        match item {
            StreamItem::Thread(_) => {
                self.dirty = true;
                self.generation += 1;
            }
            StreamItem::Git(_) => {}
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
        self.row_of.clear();
        self.folded_in.clear();
        // Top-level items, split into turns by run.
        let mut turns: Vec<(Option<RunId>, Vec<usize>)> = Vec::new();
        for (index, item) in view.items.iter().enumerate() {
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
        for (run, items) in &turns {
            self.emit(view, expanded, items, 0, &mut rows, &mut folded);
            let finished = run.as_ref().and_then(|run| {
                view.runs
                    .iter()
                    .position(|r| &r.id == run && r.status != RunStatus::Running)
            });
            if let Some(run) = finished {
                rows.push(Row::TurnEnd(run));
            }
        }
        self.keys = rows
            .iter()
            .map(|row| match *row {
                Row::Item { index, .. } | Row::Tool { index, .. } => format!("row-{}", view.items[index].id),
                Row::Fold { first, .. } => format!("fold-{}", view.items[first].id),
                Row::TurnEnd(run) => format!("end-{}", view.runs[run].id),
            })
            .collect();
        for (at, row) in rows.iter().enumerate() {
            if let Row::Item { index, .. } | Row::Tool { index, .. } = *row {
                self.row_of.insert(index, at);
            }
        }
        self.folded_in.extend(folded);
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
                id: "t".into(),
                project: "p".into(),
                title: String::new(),
                backend: "opencode".into(),
                model: None,
                status: ThreadStatus::Idle,
                created_at: 0,
                updated_at: 0,
                sidebar: Default::default(),
                workspace: None,
                machine: None,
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
        timeline.sync(Some(&v), &HashSet::new());
        assert_eq!(
            timeline.rows,
            [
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
        assert_eq!(timeline.keys[4], "end-r1");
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
