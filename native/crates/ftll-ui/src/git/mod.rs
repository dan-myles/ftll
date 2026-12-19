//! Source control in the app: the right panel and its Diff tab, the workspace and branch controls
//! in the thread's bar, and asking before a thread's worktree goes with it.
//!
//! Git never runs here. Everything is a `git.*` command to the satellite, and the thread's status
//! arrives on its subscription. Every reply is bound to the thread and the diff generation that
//! asked; a reply for anything else is dropped.
//!
//! - [`panel`]: the right panel's tabs; the diff pane with its kinds, unified or split, find and
//!   the commit list.
//! - [`workspace`]: the workspace and branch controls, and the worktree question on delete.
//! - [`scenes`]: snapshots of each state, for `--snap`.
//! - [`actions`] and [`actions_view`]: commit, push and pull requests, with the message sheet,
//!   the Pull request tab and Work on a pull request; [`actions_scenes`] snapshots them.

pub mod actions;
pub mod actions_scenes;
pub mod actions_view;
// Autopilot (AP1)
pub mod autopilot;
mod branches;
mod inspector;
pub mod panel;
mod preview;
pub mod repositories;
pub(crate) mod review_push;
pub mod scenes;
pub mod workspace;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex};

use ftll_client::Update;
use ftll_protocol::git::{
    Commit, DIRTY_WORKTREE, Diff, DiffKind, GitRef, GitStatus, WorkspaceChoice, WorktreeInfo,
};
use ftll_protocol::{
    Command, ErrorCode, ProjectId, Reply, RequestId, RunId, StreamItem, ThreadId, TurnItemBody,
};
use rune::{Key, KeyEvent, TextEdit, Tx};
use rune_kit::diff::{DiffLine, DiffMode, DiffState, FileDiff, LineRef, Mark, Side};

use crate::app::State;

/// The right panel's tabs. Terminal and Files are placeholders other units fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Tab {
    #[default]
    Diff,
    Terminal,
    Files,
    Plan,
    // Git actions
    Pr,
    // Thread extras (U4)
    Details,
    // Build hosts and device mirrors (F1)
    Device,
    // Builds (F2): the thread's builds and their logs.
    Builds,
    // Baku (B1): the thread's 3D scene, live.
    Scene,
}

impl Tab {
    pub fn name(self) -> &'static str {
        match self {
            Tab::Diff => "Diff",
            Tab::Terminal => "Terminal",
            Tab::Files => "Files",
            Tab::Plan => "Plan",
            Tab::Pr => "Pull request",
            // Thread extras (U4)
            Tab::Details => "Details",
            // Build hosts and device mirrors (F1)
            Tab::Device => "Device",
            // Builds (F2)
            Tab::Builds => "Builds",
            // Baku (B1)
            Tab::Scene => "3D",
        }
    }
}

/// What the user picked to diff. `None` in [`GitState::chosen`] is the default: the latest turn,
/// or uncommitted changes in a thread with none.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Choice {
    Turn(RunId),
    Uncommitted,
    Branch,
    /// The branch's commits, as a list.
    Commits,
    Commit {
        sha: String,
        subject: String,
    },
}

/// Where the diff is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Load {
    #[default]
    Idle,
    Loading,
    /// A large diff's patch is coming on a lane.
    Fetching,
    Shown,
    Failed(String),
}

/// What the diff on screen is of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// A later status invalidates the line counts even when the panel was closed.
    status_at: Option<ftll_protocol::Millis>,
    pub thread: ThreadId,
    pub kind: DiffKind,
    pub from: String,
    pub to: String,
    pub files: usize,
    pub additions: u32,
    pub deletions: u32,
    /// Paths too large to show, by file index.
    pub too_large: Vec<usize>,
}

/// Match ranges on one line, each with the index of its hit.
type Marks = Vec<(Range<usize>, usize)>;

/// Find in the diff.
#[derive(Debug, Default)]
pub struct DiffFind {
    pub query: TextEdit,
    pub hits: Vec<(usize, LineRef)>,
    /// Match ranges per line, with the index of their hit.
    by_line: HashMap<(usize, Side, u32), Marks>,
    pub current: usize,
    /// The query the hits are for, and the diff generation then.
    pub searched: Option<(String, u64)>,
}

/// The branch picker.
#[derive(Debug, Default)]
pub struct Picker {
    pub query: TextEdit,
    pub draft: Option<branches::Draft>,
    pub choosing_base: bool,
    pub blocked: Option<String>,
    pub checkout: Option<RequestId>,
    pub edits: branches::Edits,
    pub refs: Vec<GitRef>,
    pub truncated: bool,
    pub cursor: usize,
    pub request: Option<RequestId>,
    pub failed: bool,
    /// The query the refs answer.
    pub answered: Option<String>,
}

/// Which menu of the bar's controls is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Workspace,
    Turns,
}

/// Deleting a thread whose worktree only it uses: the questions on the way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Remove {
    /// "Delete the worktree too?"
    Ask { thread: ThreadId, path: String },
    /// The removal is out.
    Removing { thread: ThreadId, path: String },
    /// The worktree has uncommitted changes: discard them?
    Dirty { thread: ThreadId, path: String },
}

/// What a request was for, so its reply lands where it belongs.
#[derive(Debug, Clone)]
enum Pending {
    Diff { thread: ThreadId, generation: u64 },
    Commits { thread: ThreadId, generation: u64 },
    Refs { thread: ThreadId, query: String },
    Worktrees { thread: ThreadId },
    Checkout { thread: ThreadId, target: String },
    Remove { thread: ThreadId, force: bool },
    Replace { old: ThreadId, draft: String },
}

/// A large diff's patch, fetched on a lane by a helper thread.
type Fetched = Arc<Mutex<Option<(u64, Result<Vec<u8>, String>)>>>;

pub struct GitState {
    pub open: bool,
    pub tab: Tab,
    pub chosen: Option<Choice>,
    pub diff: DiffState,
    counts: Vec<(u32, u32)>,
    full_patch: Option<Vec<FileDiff>>,
    expanded: bool,
    pub overview: Option<repositories::Overview>,
    turn_offset: usize,
    chosen_turn: Option<usize>,
    pub shown: Option<Shown>,
    pub load: Load,
    /// Bumped whenever what the diff is of changes: another thread, another kind.
    pub generation: u64,
    /// The thread the panel last showed.
    thread: Option<ThreadId>,
    /// A reload was asked for while one was out.
    stale: bool,
    pub commits: Option<Vec<Commit>>,
    pub find: Option<DiffFind>,
    pub picker: Option<Picker>,
    pub menu: Option<Menu>,
    pub worktrees: Vec<WorktreeInfo>,
    trees_request: Option<RequestId>,
    /// Where New thread puts a project's threads, as the user last chose.
    pub defaults: HashMap<ProjectId, WorkspaceChoice>,
    pub remove: Option<Remove>,
    pub remove_folder: bool,
    pub remove_edits: branches::Edits,
    pending: HashMap<RequestId, Pending>,
    waker: Option<rune::Waker>,
    fetched: Fetched,
    /// The diff whose blob is being fetched.
    waiting: Option<(ThreadId, Diff)>,
    /// Edits that land after their field closed.
    pub(crate) scratch: TextEdit,
    /// What the bar's floats drew with.
    pub admission: workspace::Admissions,
    /// A file to scroll to once the diff on its way is shown.
    pub reveal: Option<String>,
    /// How many of the transcript's intents were handled.
    intents_seen: usize,
    // Git actions
    pub actions: actions::Actions,
    inspector: Option<inspector::Inspector>,
    /// Motion (A1): whether the panel was docked when the window was last built, so the build
    /// where it docks or undocks reflows the conversation as one deliberate cut.
    pub docked: std::cell::Cell<bool>,
}

impl Default for GitState {
    fn default() -> Self {
        Self {
            open: false,
            tab: Tab::Diff,
            chosen: None,
            diff: DiffState::default(),
            counts: Vec::new(),
            full_patch: None,
            expanded: false,
            overview: None,
            turn_offset: 0,
            chosen_turn: None,
            shown: None,
            load: Load::Idle,
            generation: 0,
            thread: None,
            stale: false,
            commits: None,
            find: None,
            picker: None,
            menu: None,
            worktrees: Vec::new(),
            trees_request: None,
            defaults: HashMap::new(),
            remove: None,
            remove_folder: false,
            remove_edits: Default::default(),
            pending: HashMap::new(),
            waker: None,
            fetched: Arc::default(),
            waiting: None,
            scratch: TextEdit::default(),
            admission: workspace::Admissions::default(),
            reveal: None,
            intents_seen: 0,
            actions: actions::Actions::default(),
            inspector: None,
            docked: std::cell::Cell::new(false),
        }
    }
}

impl GitState {
    pub fn set_waker(&mut self, waker: rune::Waker) {
        self.waker = Some(waker);
    }

    pub fn split(&self) -> bool {
        self.diff.mode() == DiffMode::Split
    }

    /// Find matches on one line of file `file`, in theme colours: the current one as the
    /// transcript's find draws it.
    pub fn highlights(&self, th: &crate::theme::Theme, file: usize, at: LineRef) -> Vec<rune::TextHighlight> {
        self.marks(file, at)
            .into_iter()
            .map(|(range, mark)| {
                let bg = if mark == Mark::Active {
                    th.line_strong
                } else {
                    th.select
                };
                rune::TextHighlight::new(range, bg).radius(crate::theme::radius::PIXEL)
            })
            .collect()
    }

    /// Find marks on one line of file `file`.
    pub fn marks(&self, file: usize, at: LineRef) -> Vec<(Range<usize>, Mark)> {
        let Some(find) = &self.find else { return Vec::new() };
        let Some(ranges) = find.by_line.get(&(file, at.side, at.line)) else {
            return Vec::new();
        };
        ranges
            .iter()
            .map(|(range, hit)| {
                let mark = if *hit == find.current {
                    Mark::Active
                } else {
                    Mark::Match
                };
                (range.clone(), mark)
            })
            .collect()
    }
}

/// The diff kind a choice asks the satellite for. Commits is a list, not a diff.
fn kind_of(choice: &Choice) -> Option<DiffKind> {
    match choice {
        Choice::Turn(run) => Some(DiffKind::Turn { run: run.clone() }),
        Choice::Uncommitted => Some(DiffKind::Uncommitted),
        Choice::Branch => Some(DiffKind::Branch),
        Choice::Commits => None,
        Choice::Commit { sha, .. } => Some(DiffKind::Commit { sha: sha.clone() }),
    }
}

/// Every file of `diff` as rune-kit reads it: each patch parsed on its own, or the whole blob.
pub fn files_of(diff: &Diff, blob: Option<&str>) -> (Vec<FileDiff>, Vec<usize>) {
    if let Some(text) = blob {
        let files = rune_kit::diff::parse(text);
        if files.len() == diff.files.len() {
            return (files, Vec::new());
        }
    }
    let mut too_large = Vec::new();
    let files = diff
        .files
        .iter()
        .enumerate()
        .map(|(i, file)| {
            match file
                .patch
                .as_deref()
                .and_then(|patch| rune_kit::diff::parse(patch).into_iter().next())
            {
                Some(parsed) => parsed,
                None => {
                    too_large.push(i);
                    FileDiff::between(file.old_path.clone(), Some(file.path.clone()), "", "")
                }
            }
        })
        .collect();
    (files, too_large)
}

/// The needle is nonempty and already lowercase. Bound the scan so a long
/// pasted query with a repeated prefix still gets the standard string search.
fn line_matches(text: &str, needle: &str, mut hit: impl FnMut(Range<usize>)) {
    if needle.len() <= 32 && text.is_ascii() {
        let bytes = text.as_bytes();
        let first = needle.as_bytes()[0];
        let rest = &needle.as_bytes()[1..];
        let mut from = 0;
        while let Some(offset) = bytes[from..]
            .windows(needle.len())
            .position(|w| w[0].to_ascii_lowercase() == first && w[1..].eq_ignore_ascii_case(rest))
        {
            let start = from + offset;
            from = start + needle.len();
            hit(start..from);
        }
    } else {
        let lower = text.to_lowercase();
        // Keep byte offsets in the original line when lowercase changes its length.
        let hay = if lower.len() == text.len() { &lower } else { text };
        for (start, _) in hay.match_indices(needle) {
            hit(start..start + needle.len());
        }
    }
}

/// Every match of `query` (case-insensitive) in the diff's lines, in order.
pub fn search(diff: &DiffState, query: &str) -> Vec<(usize, LineRef, Range<usize>)> {
    let needle = query.to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();
    for (f, file) in diff.files().iter().enumerate() {
        for hunk in &file.hunks {
            for line in &hunk.lines {
                let side = if line.new.is_some() { Side::New } else { Side::Old };
                let Some(number) = line.number(side) else { continue };
                let at = LineRef::new(side, number);
                line_matches(&line.text, &needle, |range| hits.push((f, at, range)));
            }
        }
    }
    hits
}

impl State {
    fn git_send(&mut self, command: Command, pending: Pending) -> Option<RequestId> {
        let outbox = self.outbox.clone()?;
        let id = outbox.send(command);
        self.git.pending.insert(id.clone(), pending);
        Some(id)
    }

    /// The thread the panel works on.
    fn git_thread(&self) -> Option<ThreadId> {
        self.selected.clone()
    }

    /// The selected thread's git status, as its subscription last sent it.
    pub fn git_status(&self) -> Option<&GitStatus> {
        self.store.git.get(self.selected.as_ref()?)
    }

    /// What the diff is of: the user's choice, or the latest turn, or uncommitted changes.
    pub fn git_choice(&self) -> Choice {
        if let Some(choice) = &self.git.chosen {
            return choice.clone();
        }
        match self.thread().and_then(|v| v.runs.last()) {
            Some(run) => Choice::Turn(run.id.clone()),
            None => Choice::Uncommitted,
        }
    }

    /// Opens the right panel on `tab`, or closes it when it already shows `tab`.
    pub fn toggle_panel(&mut self, tab: Tab) {
        if self.git.open && self.git.tab == tab {
            self.git.open = false;
            return;
        }
        self.git.overview = None;
        self.git.open = true;
        self.git.tab = tab;
        if tab == Tab::Builds {
            self.select_build(true);
        }
        if tab == Tab::Diff {
            self.git_reload();
        }
    }

    pub(crate) fn show_changes(&mut self, choice: Choice) {
        self.git.overview = None;
        self.git.open = true;
        self.git.tab = Tab::Diff;
        self.choose_diff(choice);
    }

    pub(crate) fn merge_ready(&self) -> bool {
        use ftll_protocol::git::{PrChecks, PrReview, PrState};
        inspector::page(self).is_some_and(crate::pulls::ready)
            && self.thread_pr().is_some_and(|pr| {
                pr.state == PrState::Open && pr.checks == PrChecks::Passing && pr.review == PrReview::Approved
            })
    }

    pub fn choose_diff(&mut self, choice: Choice) {
        self.git_follow_selection();
        self.git.menu = None;
        if self.git_choice() == choice && self.git.chosen.is_some() {
            self.git_reload();
            return;
        }
        if !matches!(choice, Choice::Commit { .. }) {
            self.git.commits = None;
        }
        self.clear_patch();
        self.git.chosen_turn = match &choice {
            Choice::Turn(id) => self
                .thread()
                .and_then(|v| v.runs.iter().position(|r| &r.id == id)),
            _ => None,
        };
        self.git.chosen = Some(choice);
        self.git.generation += 1;
        self.git.find = None;
        self.git_reload();
    }

    /// How wide the open right panel is in a window `window` wide, or 0 when closed.
    pub fn git_panel_width(&self, window: (f32, f32)) -> f32 {
        if !self.git.open || self.selected.is_none() {
            return 0.0;
        }
        panel::dock(self, window.0).unwrap_or(0.0)
    }

    pub fn set_split(&mut self, split: bool) {
        // At the inspector's normal width each side fits about 36 columns. Rune
        // keeps paired rows aligned and gives continuation lines a blank gutter.
        self.git.diff.set_wrap(split);
        self.git
            .diff
            .set_mode(if split { DiffMode::Split } else { DiffMode::Unified });
    }

    /// Asks for the diff (or the commit list) again, now or once the one out answers.
    pub fn git_reload(&mut self) {
        self.git_follow_selection();
        if !self.git.open || self.git.tab != Tab::Diff {
            return;
        }
        let Some(thread) = self.git_thread() else { return };
        let generation = self.git.generation;
        if self.git_busy() {
            self.git.stale = true;
            return;
        }
        self.git.stale = false;
        let choice = self.git_choice();
        let sent = match kind_of(&choice) {
            Some(kind) => self.git_send(
                Command::GitDiff {
                    thread: thread.clone(),
                    diff: kind,
                },
                Pending::Diff { thread, generation },
            ),
            None => self.git_send(
                Command::GitCommits {
                    thread: thread.clone(),
                    limit: ftll_protocol::git::MAX_COMMITS,
                },
                Pending::Commits { thread, generation },
            ),
        };
        if sent.is_some() && self.git.shown.is_none() {
            self.git.load = Load::Loading;
        }
    }

    /// A diff or commit list for what is on screen now is on its way. Answers for anything
    /// earlier are dropped when they come, so they don't hold up a reload.
    fn git_busy(&self) -> bool {
        let generation = self.git.generation;
        self.git.load == Load::Fetching
            || self.git.pending.values().any(|p| {
                matches!(p, Pending::Diff { generation: g, .. } | Pending::Commits { generation: g, .. } if *g == generation)
            })
    }

    fn clear_patch(&mut self) {
        self.git.shown = None;
        self.git.full_patch = None;
        self.git.counts.clear();
        self.git.expanded = false;
        self.git.waiting = None;
        // A previous blob worker can only wake its own, now discarded slot.
        self.git.fetched = Arc::default();
        self.git.diff.set_files(Vec::new());
        self.git.diff.set_annotations(Vec::new());
        self.git.load = Load::Idle;
        self.git.stale = false;
    }

    fn expand_patch(&mut self) {
        if let Some(files) = self.git.full_patch.take() {
            self.git.expanded = true;
            self.git.diff.set_files(files);
            self.review_sync();
        }
    }

    /// Another thread selected: what the panel showed was the old one's.
    fn git_follow_selection(&mut self) {
        if self.git.thread == self.selected {
            return;
        }
        if self.git.thread.is_some() {
            self.git.actions.autopilot = Default::default();
        }
        self.git.thread = self.selected.clone();
        self.git.generation += 1;
        self.git.chosen = None;
        self.git.chosen_turn = None;
        self.git.overview = None;
        self.git.worktrees.clear();
        self.git.trees_request = None;
        self.git.reveal = None;
        self.clear_patch();
        self.git.commits = None;
        self.git.find = None;
        self.git.picker = None;
        self.git.menu = None;
    }

    /// The app regained focus: read the selected thread's status again.
    pub fn git_focused(&mut self) {
        let Some(thread) = self.git_thread() else { return };
        if let Some(outbox) = &self.outbox {
            outbox.send(Command::GitRefresh { thread });
        }
    }

    /// Notes what an update means for git, before the store applies it.
    pub fn git_update(&mut self, update: &Update) {
        // Git actions: replies to its own requests.
        if let Some(panel) = &mut self.git.inspector {
            panel.update(update);
        }
        self.actions_update(update);
        self.overview_update(update);
        self.git.remove_edits.update(update);
        if let Some(p) = &mut self.git.picker {
            p.edits.update(update);
        }
        match update {
            Update::Replied { request, reply } => {
                if let Some(pending) = self.git.pending.remove(request) {
                    self.git_replied(request, pending, Ok(reply));
                }
            }
            Update::Failed { request, error, .. } => {
                if let Some(pending) = self.git.pending.remove(request) {
                    self.git_replied(request, pending, Err((error.code, error.message.clone())));
                }
            }
            Update::Stream {
                topic: ftll_client::Topic::Thread(thread),
                item,
            } if self.selected.as_ref() == Some(thread) && self.git.open => {
                let live = match item {
                    // A status that changed shows in uncommitted, branch and running-turn diffs.
                    StreamItem::Git(status) => {
                        let old = self.store.git.get(thread);
                        let same = old.is_some_and(|o| {
                            GitStatus { at: 0, ..o.clone() }
                                == GitStatus {
                                    at: 0,
                                    ..status.clone()
                                }
                        });
                        !same && old.is_some()
                    }
                    StreamItem::Event(record) => match &record.event {
                        // The turn on screen ended (its checkpoint follows), or a new one began.
                        ftll_protocol::Event::RunFinished { run, .. } => {
                            self.git_choice() == Choice::Turn(run.clone())
                        }
                        ftll_protocol::Event::RunStarted { .. } => self.git.chosen.is_none(),
                        // The agent edited a file: the turn so far changed.
                        ftll_protocol::Event::ItemUpserted { item } => {
                            matches!(item.body, TurnItemBody::FileChange { .. })
                                && item.status != ftll_protocol::ItemStatus::Running
                                && matches!(
                                    self.git_choice(),
                                    Choice::Turn(_) | Choice::Uncommitted | Choice::Branch
                                )
                        }
                        _ => false,
                    },
                    _ => false,
                };
                if live && !matches!(self.git_choice(), Choice::Commits | Choice::Commit { .. }) {
                    if let StreamItem::Event(record) = item
                        && matches!(record.event, ftll_protocol::Event::RunStarted { .. })
                    {
                        self.clear_patch();
                        self.git.generation += 1;
                    }
                    self.git_reload_after(update);
                }
            }
            _ => {}
        }
    }

    /// Reloads once `update` is applied, so the default choice sees a run it starts.
    fn git_reload_after(&mut self, _update: &Update) {
        self.git.stale = true;
    }

    fn git_replied(
        &mut self,
        request: &RequestId,
        pending: Pending,
        reply: Result<&Reply, (ErrorCode, String)>,
    ) {
        match pending {
            Pending::Diff { thread, generation } => {
                if self.selected.as_ref() != Some(&thread) || generation != self.git.generation {
                    return;
                }
                match reply {
                    Ok(Reply::Diff { diff }) => self.git_show(thread, (**diff).clone()),
                    Ok(_) => {}
                    Err((_, message)) => self.git.load = Load::Failed(message),
                }
                self.git_after_reply();
            }
            Pending::Commits { thread, generation } => {
                if self.selected.as_ref() != Some(&thread) || generation != self.git.generation {
                    return;
                }
                match reply {
                    Ok(Reply::Commits { commits }) => {
                        self.git.commits = Some(commits.clone());
                        self.git.load = Load::Shown;
                    }
                    Ok(_) => {}
                    Err((_, message)) => self.git.load = Load::Failed(message),
                }
                self.git_after_reply();
            }
            Pending::Refs { thread, query } => {
                let Some(picker) = &mut self.git.picker else {
                    return;
                };
                if self.selected.as_ref() != Some(&thread) || picker.request.as_ref() != Some(request) {
                    return;
                }
                picker.request = None;
                picker.answered = Some(query);
                if let Ok(Reply::GitRefs { refs, truncated }) = reply {
                    picker.refs = refs.clone();
                    picker.truncated = *truncated;
                    picker.cursor = picker.cursor.min(picker.refs.len().saturating_sub(1));
                } else {
                    picker.refs.clear();
                    picker.failed = true;
                }
            }
            Pending::Worktrees { thread } => {
                if self.selected.as_ref() != Some(&thread) || self.git.trees_request.as_ref() != Some(request)
                {
                    return;
                }
                self.git.trees_request = None;
                if let Ok(Reply::Worktrees { worktrees }) = reply {
                    self.git.worktrees.clone_from(worktrees);
                }
            }
            Pending::Checkout { thread, target } => {
                if self.selected.as_ref() != Some(&thread) {
                    return;
                }
                let current = self
                    .git
                    .picker
                    .as_mut()
                    .filter(|p| p.checkout.as_ref() == Some(request));
                if reply.is_ok() {
                    if current.is_some() {
                        self.git.picker = None;
                    }
                    self.git_reload();
                } else if let Some(picker) = current {
                    picker.checkout = None;
                    if matches!(reply, Err((ErrorCode::Conflict, ref msg)) if msg == ftll_protocol::git::DIRTY_SWITCH)
                    {
                        picker.blocked = Some(target);
                        picker.edits = branches::Edits::ask(self.outbox.as_ref(), thread);
                    }
                }
            }
            Pending::Remove { thread, force } => self.git_removed(thread, force, reply),
            Pending::Replace { old, draft } => {
                let Ok(Reply::Thread { thread }) = reply else {
                    return;
                };
                let new = thread.id.clone();
                // Only a thread nothing was sent in yet is replaced.
                if self.selected.as_ref() != Some(&old)
                    || self.composer.draft.text != draft
                    || !self.workspace_movable()
                {
                    return;
                }
                self.select(new);
                self.composer.set_draft(draft);
                if let Some(outbox) = &self.outbox {
                    outbox.send(Command::ThreadDelete { thread: old });
                }
            }
        }
    }

    fn git_after_reply(&mut self) {
        if self.git.stale {
            self.git_reload();
        }
    }

    /// Shows `diff`, fetching its patch first when it came as a blob.
    fn git_show(&mut self, thread: ThreadId, diff: Diff) {
        if let Some(blob) = diff.blob.clone() {
            let receiver = self.outbox.as_ref().and_then(|o| o.get_blob(blob));
            let Some(receiver) = receiver else {
                self.git_set(thread, &diff, None);
                return;
            };
            self.git.load = Load::Fetching;
            let generation = self.git.generation;
            let slot = self.git.fetched.clone();
            let waker = self.git.waker.clone();
            // Waits off the UI thread; `poll` picks it up.
            let pending = (thread, diff);
            let _ = std::thread::Builder::new()
                .name("ftll-diff-blob".into())
                .spawn(move || {
                    let bytes = match receiver.blocking_recv() {
                        Ok(Ok(bytes)) => Ok(bytes),
                        Ok(Err(error)) => Err(error.message),
                        Err(_) => Err("the connection closed".into()),
                    };
                    *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                        Some((generation, bytes));
                    if let Some(waker) = waker {
                        waker();
                    }
                });
            self.git.waiting = Some(pending);
            return;
        }
        self.git_set(thread, &diff, None);
    }

    fn git_set(&mut self, thread: ThreadId, diff: &Diff, blob: Option<&str>) {
        let (mut files, too_large) = files_of(diff, blob);
        self.git.counts = diff.files.iter().map(|f| (f.additions, f.deletions)).collect();
        self.git.full_patch = if self.git.expanded || self.git.reveal.is_some() || self.git.find.is_some() {
            None
        } else {
            preview::first(&mut files)
        };
        let shown = Shown {
            status_at: self.store.git.get(&thread).map(|g| g.at),
            thread,
            kind: diff.kind.clone(),
            from: diff.from.clone(),
            to: diff.to.clone(),
            files: diff.files.len(),
            additions: diff.files.iter().map(|f| f.additions).sum(),
            deletions: diff.files.iter().map(|f| f.deletions).sum(),
            too_large,
        };
        // Folded open ranges and scroll survive a reload of the same thing; a new thing starts over.
        self.git.diff.set_files(files);
        // Projects and scripts: review comments under their lines in the new diff.
        self.review_sync();
        if shown.files == 0 {
            self.close_diff_find();
        }
        self.git.shown = Some(shown);
        self.git.load = Load::Shown;
        if let Some(find) = &mut self.git.find {
            find.searched = None;
        }
    }

    /// The app's poll: a fetched blob lands, and reloads queued by stream events go out.
    pub fn git_poll(&mut self, tx: &mut Tx) -> bool {
        self.git_follow_selection();
        // Git actions: whether this thread's machine can open pull requests, asked once.
        self.ask_forge();
        inspector::poll(self);
        let mut changed = self.git_intents();
        if self.git.load == Load::Shown
            && let Some(path) = self.git.reveal.take()
        {
            let found = self.git.diff.files().iter().position(|f| {
                let p = f.path();
                p == path || p.ends_with(&format!("/{path}")) || path.ends_with(&format!("/{p}"))
            });
            if let Some(file) = found {
                self.git.diff.set_collapsed(file, false);
                self.git.diff.scroll_to_file(file, tx);
            }
        }
        let fetched = self
            .git
            .fetched
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some((generation, bytes)) = fetched
            && let Some((thread, diff)) = self.git.waiting.take()
            && generation == self.git.generation
            && self.selected.as_ref() == Some(&thread)
        {
            match bytes.map(String::from_utf8) {
                Ok(Ok(text)) => self.git_set(thread, &diff, Some(&text)),
                Ok(Err(_)) => self.git_set(thread, &diff, None),
                Err(message) => self.git.load = Load::Failed(message),
            }
            changed = true;
            self.git_after_reply();
        }
        // The picker asks again once the query moved past what its list answers.
        if let Some(picker) = &self.git.picker
            && picker.listing()
            && picker.request.is_none()
            && picker.answered.as_deref() != Some(picker.query.text.trim())
        {
            self.git_refs();
        }
        if self.git.open && self.git.tab == Tab::Diff && self.git.stale && !self.git_busy() {
            self.git_reload();
            changed = true;
        }
        changed
    }

    /// The transcript's "Open diff": the panel opens on that change's turn, at its file.
    fn git_intents(&mut self) -> bool {
        let intents = &self.transcript.intents;
        if self.git.intents_seen > intents.len() {
            self.git.intents_seen = 0;
        }
        let fresh: Vec<_> = intents[self.git.intents_seen..]
            .iter()
            .filter_map(|i| match i {
                crate::thread::Intent::OpenDiff { item, path } => Some((item.clone(), path.clone())),
                _ => None,
            })
            .collect();
        self.git.intents_seen = intents.len();
        let Some((item, path)) = fresh.into_iter().last() else {
            return false;
        };
        let run = self
            .thread()
            .and_then(|v| v.items.iter().find(|i| i.id == item))
            .and_then(|i| i.run.clone());
        self.git.open = true;
        self.git.tab = Tab::Diff;
        self.expand_patch();
        self.git.reveal = Some(path);
        match run {
            Some(run) => self.choose_diff(Choice::Turn(run)),
            None => self.git_reload(),
        }
        true
    }

    // Find

    pub fn open_diff_find(&mut self) {
        self.expand_patch();
        if self.git.find.is_none() {
            self.git.find = Some(DiffFind::default());
        }
    }

    pub fn close_diff_find(&mut self) {
        self.git.find = None;
    }

    /// Searches (when the query or the diff changed) and moves to the next or previous match.
    pub fn diff_find_step(&mut self, back: bool, tx: &mut Tx) {
        let generation = self.git.generation;
        let Some(find) = &mut self.git.find else { return };
        let query = find.query.text.trim().to_owned();
        let key = (query.clone(), generation);
        if find.searched.as_ref() != Some(&key) {
            let found = search(&self.git.diff, &query);
            find.by_line.clear();
            find.hits.clear();
            for (i, (file, at, range)) in found.into_iter().enumerate() {
                find.by_line
                    .entry((file, at.side, at.line))
                    .or_default()
                    .push((range, i));
                find.hits.push((file, at));
            }
            find.current = 0;
            find.searched = Some(key);
        } else if !find.hits.is_empty() {
            let n = find.hits.len();
            find.current = if back {
                (find.current + n - 1) % n
            } else {
                (find.current + 1) % n
            };
        }
        if let Some(&(file, at)) = find.hits.get(find.current) {
            let diff = &mut self.git.diff;
            // Let Rune open the file and select its sticky header before layout.
            // Its usual reveal mounts the last row first to align the target at
            // the top. Anchor the match directly instead, keeping the line cursor.
            diff.scroll_to_line(file, at, &mut Tx::default());
            let saved = diff.cursor();
            diff.set_cursor(Some(DiffLine { file, at }));
            let key = diff.cursor_key();
            diff.set_cursor(saved);
            if let Some(key) = key {
                tx.scroll_key_to(key, panel::FILE_HEADER_HEIGHT);
            } else {
                diff.scroll_to_line(file, at, tx);
            }
        }
    }

    // Branches and workspaces

    pub fn open_branch_picker(&mut self) {
        self.git.menu = None;
        self.git.picker = Some(Picker::default());
        self.git_refs();
    }

    pub fn close_branch_picker(&mut self) {
        if let Some(picker) = &mut self.git.picker
            && picker.choosing_base
        {
            picker.choosing_base = false;
            return;
        }
        self.git.picker = None;
    }

    /// Asks for branches matching the picker's query.
    pub fn git_refs(&mut self) {
        let Some(thread) = self.git_thread() else { return };
        let Some(picker) = &mut self.git.picker else {
            return;
        };
        let query = picker.query.text.trim().to_owned();
        if picker.request.is_some() {
            return;
        }
        picker.answered = None;
        picker.failed = false;
        let request = self.git_send(
            Command::GitRefs {
                thread: thread.clone(),
                query: Some(query.clone()).filter(|q| !q.is_empty()),
                limit: 200,
            },
            Pending::Refs {
                thread,
                query: query.clone(),
            },
        );
        if let Some(picker) = &mut self.git.picker {
            picker.request = request;
            if picker.request.is_none() {
                picker.answered = Some(query);
                picker.failed = true;
            }
        }
    }

    pub fn open_workspace_menu(&mut self) {
        self.git.picker = None;
        self.git.menu = Some(Menu::Workspace);
        if !self.repositories().is_empty() {
            return;
        }
        let (Some(project), Some(thread)) = (self.selected_project(), self.selected.clone()) else {
            return;
        };
        self.git.worktrees.clear();
        self.git.trees_request = self.git_send(
            Command::GitWorktrees {
                machine: None,
                thread: Some(thread.clone()),
                project,
            },
            Pending::Worktrees { thread },
        );
    }

    pub fn open_turns_menu(&mut self) {
        self.git.turn_offset = 0;
        self.git.menu = Some(Menu::Turns);
    }

    pub fn close_git_menu(&mut self) {
        self.git.menu = None;
    }

    pub fn selected_project(&self) -> Option<ProjectId> {
        let id = self.selected.as_ref()?;
        self.store.shell.thread(id).map(|t| t.project.clone())
    }

    fn repositories(&self) -> &[ftll_protocol::git::Repository] {
        self.selected
            .as_ref()
            .and_then(|id| self.store.shell.thread(id))
            .and_then(|t| t.workspace.as_deref())
            .map_or(&[], |w| &w.repositories)
    }

    /// Only a plain draft can move. Its file references or review comments
    /// could refer to different content in the other checkout.
    pub fn workspace_movable(&self) -> bool {
        if !self.repositories().is_empty() || !self.plain_draft() {
            return false;
        }
        let Some(id) = &self.selected else { return false };
        match self.store.threads.get(id) {
            Some(view) => view.runs.is_empty() && view.items.is_empty(),
            None => false,
        }
    }

    /// Puts the selected (empty) thread in `choice`'s workspace: a new thread there takes its
    /// place, with the draft, and the empty one is deleted. Later New threads in the project
    /// start there too.
    pub fn move_workspace(&mut self, choice: WorkspaceChoice) {
        self.git.menu = None;
        let Some(project) = self.selected_project() else {
            return;
        };
        self.git.defaults.insert(project.clone(), choice.clone());
        // Dogfood follow-ups (F3): kept with the window's other choices, so a relaunch starts
        // the project's next thread where the user last put one.
        let worktree = !matches!(choice, WorkspaceChoice::Local);
        let kept = &mut self.keys.remembered.workspaces;
        if kept.get(&project.0) != Some(&worktree)
            && (kept.contains_key(&project.0) || kept.len() < crate::keys::WORKSPACES)
        {
            kept.insert(project.0.clone(), worktree);
            self.save_remembered();
        }
        if !self.workspace_movable()
            || self
                .git
                .pending
                .values()
                .any(|p| matches!(p, Pending::Replace { .. }))
        {
            return;
        }
        let Some(old) = self.selected.clone() else { return };
        let draft = self.composer.draft.text.clone();
        let title = self
            .store
            .shell
            .thread(&old)
            .filter(|t| t.sidebar.title_source == ftll_protocol::TitleSource::User)
            .map(|t| t.title.clone());
        let model = self.store.shell.thread(&old).and_then(|t| t.model.clone());
        let command = match crate::machines::thread::of_selected(self) {
            Some(machine) => Command::Placement(ftll_protocol::placement::Command::ThreadCreate {
                project,
                title,
                model,
                workspace: choice,
                on: ftll_protocol::placement::Place::Machine { machine },
            }),
            None => Command::ThreadCreate {
                project,
                title,
                model,
                workspace: choice,
            },
        };
        self.git_send(command, Pending::Replace { old, draft });
    }

    /// Where New thread puts a thread in `project`.
    pub fn new_thread_workspace(&self, project: &ProjectId) -> WorkspaceChoice {
        match self.git.defaults.get(project) {
            // A worktree is never shared by default: New thread makes its own.
            Some(WorkspaceChoice::Worktree { .. }) => WorkspaceChoice::NewWorktree { base: None },
            Some(choice) => choice.clone(),
            // Settings and providers: where this device starts new threads.
            None if crate::settings::device_str(self, "worktrees.new_threads") == "worktree" => {
                WorkspaceChoice::NewWorktree { base: None }
            }
            None => WorkspaceChoice::Local,
        }
    }

    /// Called by the sidebar's delete: true when the worktree question takes over, and the
    /// thread is deleted once it is answered.
    pub fn git_delete_asks(&mut self, thread: &ThreadId) -> bool {
        let Some(t) = self.store.shell.thread(thread) else {
            return false;
        };
        let Some(workspace) = t.workspace.as_deref().cloned().filter(|w| w.worktree) else {
            return false;
        };
        let shared = self
            .store
            .shell
            .threads
            .iter()
            .any(|o| &o.id != thread && o.workspace.as_deref() == Some(&workspace));
        if shared {
            return false;
        }
        self.git.remove_folder = false;
        self.git.remove_edits = Default::default();
        self.git.remove = Some(Remove::Ask {
            thread: thread.clone(),
            path: workspace.path,
        });
        true
    }

    /// Deletes the thread and keeps its worktree.
    pub fn keep_worktree(&mut self) {
        let thread = match self.git.remove.take() {
            Some(Remove::Ask { thread, .. } | Remove::Dirty { thread, .. }) => thread,
            other => {
                self.git.remove = other;
                return;
            }
        };
        self.git_delete_thread(thread);
    }

    /// Removes the worktree (refused if it has uncommitted changes), then deletes the thread.
    pub fn delete_worktree(&mut self) {
        let force = matches!(self.git.remove, Some(Remove::Dirty { .. }));
        let (thread, path) = match self.git.remove.take() {
            Some(Remove::Ask { thread, path } | Remove::Dirty { thread, path }) => (thread, path),
            other => {
                self.git.remove = other;
                return;
            }
        };
        self.git.remove = Some(Remove::Removing {
            thread: thread.clone(),
            path,
        });
        self.git_send(
            Command::GitWorktreeRemove {
                thread: thread.clone(),
                force,
            },
            Pending::Remove { thread, force },
        );
    }

    /// Cancels: nothing is deleted.
    pub fn cancel_remove(&mut self) {
        if !matches!(self.git.remove, Some(Remove::Removing { .. })) {
            self.git.remove = None;
        }
    }

    fn git_removed(&mut self, thread: ThreadId, force: bool, reply: Result<&Reply, (ErrorCode, String)>) {
        let path = match &self.git.remove {
            Some(Remove::Removing { thread: t, path }) if *t == thread => path.clone(),
            _ => return,
        };
        match reply {
            Ok(_) => {
                self.git.remove = None;
                self.git_delete_thread(thread);
            }
            Err((ErrorCode::Conflict, message)) if message == DIRTY_WORKTREE && !force => {
                self.git.remove_edits = branches::Edits::ask(self.outbox.as_ref(), thread.clone());
                self.git.remove = Some(Remove::Dirty { thread, path });
            }
            // Anything else keeps the thread; the banner says why.
            Err(_) => self.git.remove = None,
        }
    }

    fn git_delete_thread(&mut self, thread: ThreadId) {
        if self.selected.as_ref() == Some(&thread) {
            if let Some(outbox) = &self.outbox {
                outbox.unwatch(thread.clone());
            }
            self.store.threads.remove(&thread);
            self.selected = None;
        }
        if let Some(outbox) = &self.outbox {
            outbox.send(Command::ThreadDelete { thread });
        }
    }
}

/// The git actions sheet runs on ⌘Return with no field focused; its fields run it on their own
/// submit (`actions_view::field`).
fn sheet_key(s: &mut State, key: &KeyEvent) -> bool {
    let Some(sheet) = s.visible_sheet() else {
        return false;
    };
    if key.key != Key::Enter {
        return false;
    }
    if sheet.connect {
        s.check_forge_again();
    } else if sheet.writing && !sheet.action.opens_pr() {
        s.write_manually();
    } else if sheet.action == ftll_protocol::git::GitAction::Push && sheet.error.is_some() {
        s.git_act(ftll_protocol::git::GitAction::Push);
    } else if key.mods.cmd || sheet.action == ftll_protocol::git::GitAction::Push {
        s.run_sheet();
    } else {
        return false;
    }
    true
}

/// mod+D toggles the diff panel; mod+F finds in the diff while focus is in the panel; Escape
/// closes the picker, a menu, the worktree question or the diff's find.
pub fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if s.selected.is_none() {
        return false;
    }
    if s.git.picker.is_some() {
        match key.key {
            Key::Escape => s.close_branch_picker(),
            Key::Down => s.picker_move(1, tx),
            Key::Up => s.picker_move(-1, tx),
            Key::Enter => s.picker_pick(),
            _ => return false,
        }
        return true;
    }
    if s.git.remove.is_some() && key.key == Key::Enter {
        s.confirm_worktree();
        return true;
    }
    // Git actions: the sheet runs on ⌘Return; Escape closes the sheet, the dialog or the menu.
    if sheet_key(s, key) {
        return true;
    }
    if key.key == Key::Escape {
        if s.visible_sheet().is_some() {
            s.close_sheet();
            return true;
        }
        if s.git.actions.work.is_some() {
            s.close_work_on_pr();
            return true;
        }
        if s.git.actions.menu {
            s.close_actions_menu();
            return true;
        }
        if s.git.remove.is_some() {
            s.cancel_remove();
            return true;
        }
        if s.git.menu.is_some() {
            s.close_git_menu();
            return true;
        }
        if s.git.overview.is_some() {
            s.close_repositories();
            return true;
        }
    }
    if !s.git.open || s.git.tab != Tab::Diff {
        return false;
    }
    let in_panel = tx.focus_within(panel::PANEL);
    if key.is_command('f') && in_panel && s.git.shown.as_ref().is_some_and(|d| d.files > 0) {
        s.open_diff_find();
        tx.focus(panel::FIND_FIELD, true);
        return true;
    }
    if key.key == Key::Escape && s.git.find.is_some() && in_panel {
        s.close_diff_find();
        return true;
    }
    // Hunk and file jumps work with nothing focused too; the rest only in the panel. The diff
    // view handles its own keys while it has focus.
    let jump = matches!(&key.key, Key::Text(t) if matches!(t.as_str(), "j" | "k" | "[" | "]"));
    if (jump && tx.focused().is_none()) || in_panel {
        return s.git.diff.key(key, tx);
    }
    false
}
