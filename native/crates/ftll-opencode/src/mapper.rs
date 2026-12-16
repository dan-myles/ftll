//! OpenCode 2 events (`GET /api/event`) to [`BackendEvent`]s.
//!
//! Pure: no I/O, so the mapping is tested against captured streams. OpenCode reports a tool's name
//! only when its input starts and its result only when it ends, so the mapper keeps each open
//! item's body and always reports the whole item.
//!
//! A subagent runs in a child session OpenCode creates for the `subagent` call. The mapper reports
//! the child's work under the parent's session, keyed inside the child's namespace and pointing at
//! the subagent item as its parent, so the daemon never sees a session no thread owns.
//!
//! In a root session's task ([`Mapper::for_root`]) a child's work waits, in order, until a card
//! claims the child, and is then reported under it ([`claims`]).
//!
//! A shell call's output reaches the event stream only when it ends. While it runs, its session's
//! task reads it from OpenCode ([`Mapper::take_shell_watches`]) and hands it back with
//! [`Mapper::shell_output`].

use std::collections::HashMap;
use std::time::Duration;

use tokio::time::Instant;

use ftll_backend::{BackendEvent, BackendEventKind, SessionId};
use ftll_protocol::{
    FilePatch, ImagePart, ItemStatus, RunOutcome, Todo, TodoStatus, TokenUsage, TurnItemBody,
};
use serde_json::Value;

use crate::held::HeldStore;

mod cards;
mod claims;

pub use cards::{PeriodOf, ReadOf, call_steps, child_periods};

pub use claims::UNCLAIMED_AFTER;

/// Inline images larger than this (as a `data:` URI) are left out of an item: they would sit in
/// the event log and every snapshot.
const MAX_IMAGE_URI: usize = 4 * 1024 * 1024;

#[derive(Debug, Default)]
pub struct Mapper {
    /// Open items by [`ik`]: their root session and key, so sessions never share an item.
    items: HashMap<String, Open>,
    /// Recently settled items, by [`ik`], so a late event for one merges into what is known
    /// instead of starting from nothing, and a stale "running" can't reopen it. Bounded: the
    /// oldest go first.
    settled: HashMap<String, Open>,
    settled_order: std::collections::VecDeque<String>,
    /// Text read back while still being written, by [`ik`]. Deltas carry no position, so later
    /// ones can't be placed against it: it waits for its end (or its run's) as stored.
    frozen: std::collections::HashSet<String>,
    /// The root session of the event being mapped.
    current: String,
    /// Child session → where its work is reported.
    children: HashMap<String, Child>,
    /// Running shell → the command item it feeds.
    shells: HashMap<String, Shell>,
    watches: Vec<ShellWatch>,
    finished_shells: Vec<String>,
    /// Tokens and cost of the current run, per top-level session.
    usage: HashMap<String, TokenUsage>,
    /// What a running `write` call writes, to show as a new file's patch once it succeeds.
    writes: HashMap<String, String>,
    /// The root session whose task this mapper works for, if any: a child no card claims yet
    /// waits rather than being reported as a session of its own.
    root: Option<String>,
    /// The backend's held events and kept bodies, shared with the pump and every root.
    held: HeldStore,
    /// When each waiting child's first work arrived.
    since: HashMap<String, Instant>,
    /// Children shown under a stand-in card, and what is shown there.
    stand_ins: HashMap<String, claims::StandIn>,
    /// Children just claimed: their waiting work is mapped next.
    replay: Vec<String>,
    /// Children a real card just claimed from a stand-in: their items move next.
    moves: Vec<String>,
    /// Children a real card claimed since the last [`Mapper::take_adopted`].
    adopted: Vec<String>,
    /// Cards that named a child by their call's `metadata.sessionID` since the last
    /// [`Mapper::take_bound`].
    bound: Vec<Claim>,
    unclaimed_after: Duration,
    /// Counts notes about lost events, for their keys.
    missed: u64,
    /// Children being read back, their live events held meanwhile.
    reading: std::collections::HashSet<String>,
    /// Counts changes to subagent cards' places, so a read knows which it may settle.
    card_clock: u64,
    /// Calls a read-back showed returned, by [`ik`], for cards tracked after it.
    returned_calls: std::collections::HashSet<String>,
    returned_order: std::collections::VecDeque<String>,
    /// When calls a read-back showed were made, by [`ik`].
    call_times: HashMap<String, (f64, f64)>,
    call_order: std::collections::VecDeque<String>,
    /// Subagent cards closed, by [`ik`], with how: a late "running" keeps one closed.
    closed_cards: HashMap<String, ItemStatus>,
    closed_order: std::collections::VecDeque<String>,
    /// Approvals: permission requests and questions, the root's and its children's.
    requests: crate::requests::Requests,
    /// Request ends a child's work brought about, not yet reported.
    requests_ended: Vec<BackendEvent>,
}

#[derive(Debug, Clone)]
struct Open {
    body: TurnItemBody,
    parent: Option<String>,
}

#[derive(Debug, Clone)]
struct Child {
    /// The top-level session the child's work is reported under.
    root: String,
    /// The subagent item's key.
    card: String,
    binding: Binding,
    /// The child's last finished reply, its result if no other arrives.
    last_text: Option<String>,
    /// Its period is over, as far as this mapper knows: seen ending live, or read back ended.
    done: bool,
    /// A gap came while it ran: some of its events may be lost, its end seen live or not.
    dirty: bool,
    /// The child's own durable sequence number its read-back (or live events) covered: a live
    /// event at or below it is already shown.
    floor: Option<u64>,
    /// Its periods and the cards whose prompts they took.
    periods: cards::Periods,
    /// The card of a call that followed it up, shown once the child takes its prompt or starts
    /// its next period.
    next_card: Option<String>,
    /// A read moved it to `next_card`: live events held during the read, tagged with the card
    /// before, are of the period the read found going.
    rebound: bool,
    /// The last of its messages seen live.
    last_seen: Option<String>,
}

impl Child {
    fn unfinished(&self) -> bool {
        !self.done || self.dirty || !self.periods.cards.is_empty()
    }
}

/// What binds a child to its card. A real card always replaces a stand-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Binding {
    /// A stand-in card FTLL made because no card claimed the child in time.
    Unclaimed,
    /// The call's own `metadata.sessionID`: the only thing that says which child a call used.
    Exact,
}

#[derive(Debug, Clone)]
struct Shell {
    session: String,
    key: String,
}

/// A running shell command whose output the session task should read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellWatch {
    pub shell: String,
    /// The directory the event came from, OpenCode's `location[directory]`.
    pub directory: Option<String>,
}

/// Where one event's items go.
struct Route {
    session: String,
    /// Prepended to every key, so a child's keys never meet its parent's.
    prefix: String,
    parent: Option<String>,
    child: Option<String>,
}

/// An open item's key in [`Mapper::items`]: its root session and the key events carry.
fn ik(root: &str, key: &str) -> String {
    format!("{root}{SLOT}{key}")
}

/// Settled items kept, at most.
const SETTLED: usize = 512;

/// Between a root and an item's key in [`ik`].
const SLOT: char = '\u{1f}';

fn str_at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    path.iter().try_fold(value, |v, key| v.get(key))?.as_str()
}

fn u64_at(value: &Value, path: &[&str]) -> u64 {
    path.iter()
        .try_fold(value, |v, key| v.get(key))
        .and_then(Value::as_f64)
        .map_or(0, |n| n.max(0.0) as u64)
}

fn tool_body(name: &str) -> TurnItemBody {
    match name {
        "shell" | "bash" => TurnItemBody::CommandExecution {
            command: String::new(),
            output: None,
            exit_code: None,
        },
        "edit" | "write" | "patch" | "apply_patch" | "multiedit" => TurnItemBody::FileChange {
            path: String::new(),
            diffs: Vec::new(),
        },
        "todowrite" | "todo" => TurnItemBody::TodoList { todos: Vec::new() },
        "subagent" | "task" => TurnItemBody::Subagent {
            session: String::new(),
            agent: String::new(),
            description: String::new(),
            prompt: String::new(),
            result: None,
        },
        _ => TurnItemBody::Tool {
            name: name.to_owned(),
            input: Value::Null,
            output: None,
            images: Vec::new(),
            metadata: Value::Null,
        },
    }
}

fn texts(data: &Value) -> Option<String> {
    let parts: Vec<&str> = data
        .get("content")?
        .as_array()?
        .iter()
        .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}

fn images(data: &Value) -> Vec<ImagePart> {
    let Some(content) = data.get("content").and_then(Value::as_array) else {
        return Vec::new();
    };
    content
        .iter()
        .filter(|part| part.get("type").and_then(Value::as_str) == Some("file"))
        .filter_map(|part| {
            let mime = str_at(part, &["mime"])?;
            let uri = str_at(part, &["uri"])?;
            (mime.starts_with("image/") && uri.starts_with("data:") && uri.len() <= MAX_IMAGE_URI).then(
                || ImagePart {
                    mime: mime.to_owned(),
                    uri: uri.to_owned(),
                    name: str_at(part, &["name"]).map(str::to_owned),
                    // Thread extras (U4)
                    size: crate::image_size::of_data_uri(uri),
                },
            )
        })
        .collect()
}

fn todos(list: Option<&Value>) -> Option<Vec<Todo>> {
    let list = list?.as_array()?;
    Some(
        list.iter()
            .filter_map(|todo| {
                let status = match str_at(todo, &["status"])? {
                    "pending" => TodoStatus::Pending,
                    "in_progress" => TodoStatus::InProgress,
                    "completed" => TodoStatus::Completed,
                    "cancelled" => TodoStatus::Cancelled,
                    _ => return None,
                };
                Some(Todo {
                    content: str_at(todo, &["content"])?.to_owned(),
                    status,
                })
            })
            .collect(),
    )
}

fn file_patches(metadata: &Value) -> Vec<FilePatch> {
    let Some(files) = metadata.get("files").and_then(Value::as_array) else {
        return Vec::new();
    };
    files
        .iter()
        .filter_map(|file| {
            Some(FilePatch {
                path: str_at(file, &["file"])?.to_owned(),
                patch: str_at(file, &["patch"]).unwrap_or_default().to_owned(),
                additions: u64_at(file, &["additions"]) as u32,
                deletions: u64_at(file, &["deletions"]) as u32,
            })
        })
        .collect()
}

/// The patch for a file written from nothing.
fn new_file_patch(path: &str, content: &str) -> FilePatch {
    let lines: Vec<&str> = content.lines().collect();
    let mut patch = format!("--- /dev/null\n+++ {path}\n@@ -0,0 +1,{} @@\n", lines.len());
    for line in &lines {
        patch.push('+');
        patch.push_str(line);
        patch.push('\n');
    }
    FilePatch {
        path: path.to_owned(),
        patch,
        additions: lines.len() as u32,
        deletions: 0,
    }
}

pub(crate) fn usage_of(data: &Value) -> TokenUsage {
    TokenUsage {
        input: u64_at(data, &["tokens", "input"]),
        output: u64_at(data, &["tokens", "output"]),
        reasoning: u64_at(data, &["tokens", "reasoning"]),
        cache_read: u64_at(data, &["tokens", "cache", "read"]),
        cache_write: u64_at(data, &["tokens", "cache", "write"]),
        cost: data.get("cost").and_then(Value::as_f64).unwrap_or(0.0),
    }
}

/// The text inside `<background-result …>…</background-result>`, or all of it.
fn background_result(text: &str) -> String {
    let inner = text
        .split_once('>')
        .map(|(_, rest)| rest)
        .and_then(|rest| rest.rsplit_once("</background-result>").map(|(inner, _)| inner));
    inner.unwrap_or(text).trim().to_owned()
}

/// Fills in what a tool was called with.
fn with_input(body: &mut TurnItemBody, input: Value) {
    match body {
        TurnItemBody::CommandExecution { command, .. } => {
            str_at(&input, &["command"])
                .unwrap_or_default()
                .clone_into(command);
        }
        TurnItemBody::FileChange { path, .. } => {
            let found = ["path", "filePath", "file_path"]
                .iter()
                .find_map(|field| str_at(&input, &[field]));
            found.unwrap_or_default().clone_into(path);
        }
        TurnItemBody::TodoList { todos: slot } => {
            if let Some(list) = todos(input.get("todos")) {
                *slot = list;
            }
        }
        TurnItemBody::Subagent {
            agent,
            description,
            prompt,
            ..
        } => {
            str_at(&input, &["agent"]).unwrap_or_default().clone_into(agent);
            str_at(&input, &["description"])
                .unwrap_or_default()
                .clone_into(description);
            str_at(&input, &["prompt"]).unwrap_or_default().clone_into(prompt);
        }
        TurnItemBody::Tool { input: slot, .. } => *slot = input,
        _ => {}
    }
}

/// Fills in what a running tool's progress reported: a subagent's child session, a tool's
/// metadata. The tool stays running.
fn with_progress(body: &mut TurnItemBody, metadata: &Value) {
    match body {
        TurnItemBody::Subagent { session, .. } => {
            if let Some(child) = str_at(metadata, &["sessionID"]) {
                child.clone_into(session);
            }
        }
        TurnItemBody::Tool { metadata: slot, .. } if !metadata.is_null() => metadata.clone_into(slot),
        _ => {}
    }
}

/// Fills in how a tool ended, and returns its status. `result` holds `content`, `error` and
/// `metadata`, as both the live event and the stored tool state do. `written` is what a `write`
/// call wrote, the only diff known for a new file when OpenCode sends no patch.
fn with_result(body: &mut TurnItemBody, result: &Value, failed: bool, written: Option<&str>) -> ItemStatus {
    let metadata = result.get("metadata").cloned().unwrap_or(Value::Null);
    let output = if failed {
        str_at(result, &["error", "message"])
            .map(str::to_owned)
            .or_else(|| texts(result))
    } else {
        texts(result)
    };
    let mut status = if failed {
        ItemStatus::Failed
    } else {
        ItemStatus::Completed
    };
    match body {
        TurnItemBody::CommandExecution {
            output: slot,
            exit_code,
            ..
        } => {
            *slot = output;
            *exit_code = metadata
                .get("exit")
                .and_then(Value::as_i64)
                .and_then(|code| i32::try_from(code).ok());
        }
        TurnItemBody::FileChange { path, diffs } => {
            *diffs = file_patches(&metadata);
            let created = output.as_deref().is_some_and(|o| o.starts_with("Created"));
            if diffs.is_empty()
                && created
                && let Some(content) = written
            {
                diffs.push(new_file_patch(path, content));
            }
        }
        TurnItemBody::TodoList { todos: slot } => {
            if let Some(list) = todos(metadata.get("todos")) {
                *slot = list;
            }
        }
        TurnItemBody::Subagent {
            session,
            result: slot,
            ..
        } => {
            if let Some(child) = str_at(&metadata, &["sessionID"]) {
                child.clone_into(session);
            }
            // OpenCode returns at once and runs the child in the background; the card stays
            // running until the child's own run ends.
            if !failed && str_at(&metadata, &["status"]) == Some("running") {
                status = ItemStatus::Running;
            } else {
                *slot = output;
            }
        }
        TurnItemBody::Tool {
            output: slot,
            images: shown,
            metadata: meta,
            ..
        } => {
            *slot = output;
            *shown = images(result);
            if !metadata.is_null() {
                *meta = metadata;
            }
        }
        _ => {}
    }
    status
}

fn approval(request: &Value) -> Option<(String, TurnItemBody)> {
    crate::requests::approval(request)
}

impl Mapper {
    // Approvals
    pub fn requests(&mut self) -> &mut crate::requests::Requests {
        &mut self.requests
    }

    pub fn requests_ref(&self) -> &crate::requests::Requests {
        &self.requests
    }

    /// Hands what concerns requests to the requests module: the asks and their answers, and a
    /// child's comings and goings, which also go on to the rest of the mapper.
    fn map_request(&mut self, kind: &str, data: &Value) -> Option<Vec<BackendEvent>> {
        let session = str_at(data, &["sessionID"]);
        let child = session.filter(|s| self.root.as_deref().is_some_and(|root| root != *s));
        match kind {
            "session.created" => {
                self.requests.map(kind, data);
                None
            }
            "session.execution.started" if child.is_some() => {
                self.requests.map(crate::requests::SUBAGENT_STARTED, data);
                None
            }
            "session.execution.succeeded" | "session.execution.failed" | "session.execution.interrupted"
                if child.is_some() =>
            {
                let ended = self.requests.map(crate::requests::SUBAGENT_ENDED, data);
                // Its requests' ends go out first; the rest of the mapper sees the end too.
                if let Some(ended) = ended.filter(|e| !e.is_empty()) {
                    self.requests_ended.extend(ended);
                }
                None
            }
            _ => self.requests.map(kind, data),
        }
    }

    /// Request ends a child's work brought about, to report.
    pub fn take_requests_ended(&mut self) -> Vec<BackendEvent> {
        std::mem::take(&mut self.requests_ended)
    }

    /// The server went away: nothing it ran is open any more. Which card each child belongs to
    /// stays, since sessions outlive the server.
    /// Forgets open items, as when the server running them is gone; what stand-ins show is kept,
    /// closed as failed. Settled items stay, and which card each child belongs to too, since
    /// sessions outlive the server.
    pub fn forget_open(&mut self) {
        let failed = RunOutcome::Failed {
            message: "OpenCode stopped before this run finished.".into(),
        };
        self.keep_stand_in_items("", &failed);
        self.cards_after_exit();
        // Subagent cards stay: the daemon leaves them to this mapper, which closes them with
        // their run, or once their child is read back. The rest is settled, not forgotten: a
        // read-back of a child keeps the card each item was shown under.
        let gone: Vec<String> = self
            .items
            .iter()
            .filter(|(_, open)| !matches!(open.body, TurnItemBody::Subagent { .. }))
            .map(|(slot, _)| slot.clone())
            .collect();
        for slot in gone {
            if let Some(open) = self.items.remove(&slot) {
                self.settle(slot, open);
            }
        }
        self.frozen.clear();
        self.shells.clear();
        self.watches.clear();
        self.finished_shells.clear();
        self.usage.clear();
        self.writes.clear();
    }

    /// Maps one decoded event. Events FTLL doesn't show map to nothing.
    pub fn map(&mut self, event: &Value) -> Vec<BackendEvent> {
        let mut out = self.map_one(event);
        self.drain_replays(&mut out);
        out
    }

    fn map_one(&mut self, event: &Value) -> Vec<BackendEvent> {
        let Some(kind) = event.get("type").and_then(Value::as_str) else {
            return Vec::new();
        };
        let data = event.get("data").unwrap_or(&Value::Null);
        match kind {
            "shell.created" => {
                if let Some(owner) = str_at(data, &["info", "metadata", "sessionID"])
                    && self.held_for_card(owner, kind, event)
                {
                    return Vec::new();
                }
                self.shell_created(event, data);
                return Vec::new();
            }
            "shell.exited" => {
                if let Some(id) = str_at(data, &["id"])
                    && self.shells.remove(id).is_some()
                {
                    self.finished_shells.push(id.to_owned());
                }
                return Vec::new();
            }
            _ => {}
        }
        // Approvals: requests and questions, the root's and its children's, are the requests
        // module's, shown at once (a child's isn't held for its card: someone must answer it).
        if let Some(mapped) = self.map_request(kind, data) {
            return mapped;
        }
        let Some(session) = str_at(data, &["sessionID"]) else {
            return Vec::new();
        };
        if let Some(message) = str_at(data, &["assistantMessageID"])
            && let Some(child) = self.children.get_mut(session)
            && child.last_seen.as_deref() != Some(message)
        {
            child.last_seen = Some(message.to_owned());
        }
        if kind == "session.created" {
            // Routing uses its parent; which card it works for only its call's progress says.
            return Vec::new();
        }
        if kind == "session.deleted" {
            return self.child_deleted(session);
        }
        if self.held_for_card(session, kind, event) {
            return Vec::new();
        }
        let route = self.route(session);
        route.session.clone_into(&mut self.current);
        let event_id = event.get("id").and_then(Value::as_str).unwrap_or_default();
        let out = self.map_session(kind, data, event_id, &route);
        let session = SessionId(route.session);
        out.into_iter()
            .map(|kind| BackendEvent {
                run: None,
                session: session.clone(),
                kind,
            })
            .collect()
    }

    /// Shells that started since the last call, for the session task to read.
    pub fn take_shell_watches(&mut self) -> Vec<ShellWatch> {
        std::mem::take(&mut self.watches)
    }

    /// Shells that exited since the last call, for the session task to stop reading.
    pub fn take_finished_shells(&mut self) -> Vec<String> {
        std::mem::take(&mut self.finished_shells)
    }

    /// Output read from a running shell, as a delta of its command item.
    pub fn shell_output(&mut self, shell: &str, chunk: &str) -> Vec<BackendEvent> {
        let Some(Shell { session, key }) = self.shells.get(shell) else {
            return Vec::new();
        };
        let Some(open) = self
            .items
            .get_mut(&ik(session, key))
            .filter(|_| !chunk.is_empty())
        else {
            return Vec::new();
        };
        open.body.append_text(chunk);
        vec![BackendEvent {
            run: None,
            session: SessionId(session.clone()),
            kind: BackendEventKind::TextDelta {
                key: key.clone(),
                text: chunk.to_owned(),
            },
        }]
    }

    fn route(&self, session: &str) -> Route {
        match self.children.get(session) {
            Some(child) => Route {
                session: child.root.clone(),
                prefix: format!("{session}/"),
                parent: Some(child.card.clone()),
                child: Some(session.to_owned()),
            },
            None => Route {
                session: session.to_owned(),
                prefix: String::new(),
                parent: None,
                child: None,
            },
        }
    }

    /// Binds `child` to `card`. A guess never replaces an exact binding; a binding that moves the
    /// child clears the old card's claim on it, so the old card can't take it back later.
    fn bind_child(&mut self, child: &str, card: &str, root: &str, binding: Binding) {
        let previous = self.children.get(child).cloned();
        if previous.as_ref().is_some_and(|p| p.binding > binding) {
            return;
        }
        if let Some(old) = previous.as_ref().filter(|p| p.card != card || p.root != root)
            && let Some(Open {
                body: TurnItemBody::Subagent { session, .. },
                ..
            }) = self.items.get_mut(&ik(&old.root, &old.card))
            && session == child
        {
            session.clear();
        }
        if let Some(Open {
            body: TurnItemBody::Subagent { session, .. },
            ..
        }) = self.items.get_mut(&ik(root, card))
        {
            child.clone_into(session);
        }
        self.claimed(child, card, previous.as_ref().map(|p| p.binding), binding);
        self.children.insert(
            child.to_owned(),
            Child {
                root: root.to_owned(),
                card: card.to_owned(),
                binding,
                // A new call naming it starts its work again; a stand-in or a correction doesn't.
                done: previous.as_ref().is_some_and(|p| p.done && p.card == card),
                dirty: previous.as_ref().is_some_and(|p| p.dirty),
                floor: previous.as_ref().and_then(|p| p.floor),
                periods: previous.as_ref().map(|p| p.periods.clone()).unwrap_or_default(),
                next_card: None,
                rebound: false,
                last_seen: previous.as_ref().and_then(|p| p.last_seen.clone()),
                last_text: previous.and_then(|p| p.last_text),
            },
        );
    }

    /// Whether `child`'s live event numbered `seq` (in the child's own order) is already shown,
    /// by a read-back or an earlier event; if not, it moves the child's floor up to it.
    pub fn child_covers(&mut self, child: &str, seq: u64) -> bool {
        let Some(bound) = self.children.get_mut(child) else {
            return false;
        };
        if bound.floor.is_some_and(|floor| seq <= floor) {
            return true;
        }
        bound.floor = Some(seq);
        false
    }

    /// A read-back of `child` showed everything up to its sequence number `seq`.
    pub fn child_read_to(&mut self, child: &str, seq: u64) {
        if let Some(bound) = self.children.get_mut(child) {
            bound.floor = Some(bound.floor.map_or(seq, |floor| floor.max(seq)));
        }
    }

    /// `child`'s items still open, for a read-back of it: see [`Shown`].
    pub fn shown(&self, child: &str) -> Shown {
        let Some(root) = self.root.as_deref() else {
            return Shown::default();
        };
        let prefix = ik(root, &format!("{child}/"));
        let stand_in = claims::stand_in_card(child);
        let open = self
            .items
            .iter()
            .filter_map(|(slot, open)| {
                let key = slot.strip_prefix(&prefix)?;
                let card = open.parent.clone().filter(|card| *card != stand_in);
                Some((key.to_owned(), card))
            })
            .collect();
        let last_seen = self.children.get(child).and_then(|c| c.last_seen.clone());
        Shown { open, last_seen }
    }

    /// The card `child` is reported under now, if any.
    pub fn card_of(&self, child: &str) -> Option<String> {
        self.children.get(child).map(|c| c.card.clone())
    }

    /// Maps `event` as it would have been mapped when it arrived, with its child bound to `card`
    /// then: a held event keeps the call it belonged to, though a later call reused its child.
    /// Whether a read moved `child` to the call that followed it up, since last asked.
    pub fn take_rebound(&mut self, child: &str) -> bool {
        self.children
            .get_mut(child)
            .is_some_and(|info| std::mem::take(&mut info.rebound))
    }

    pub fn map_as(&mut self, event: &Value, child: &str, card: Option<&str>) -> Vec<BackendEvent> {
        let saved = match (card, self.children.get_mut(child)) {
            (Some(card), Some(bound)) if bound.card != card => {
                Some(std::mem::replace(&mut bound.card, card.to_owned()))
            }
            _ => None,
        };
        let out = self.map(event);
        if let (Some(saved), Some(bound)) = (saved, self.children.get_mut(child)) {
            bound.card = saved;
        }
        out
    }

    /// Only a call naming its child can establish a durable parent. A stand-in
    /// must still yield to the real card after a restart.
    pub fn exact_claims(&self, reading: impl Fn(&str) -> bool) -> Vec<Claim> {
        let mut claims: Vec<_> = self
            .children
            .iter()
            .filter(|(id, child)| child.binding == Binding::Exact && (child.unfinished() || reading(id)))
            .map(|(id, child)| Claim {
                child: id.clone(),
                card: child.card.clone(),
            })
            .collect();
        claims.sort_by(|a, b| a.child.cmp(&b.child));
        claims
    }

    pub fn restore_claim(&mut self, root: &str, claim: &Claim) {
        self.bind_child(&claim.child, &claim.card, root, Binding::Exact);
    }

    /// Children a gap may have hidden work of, each with the card it is reported under: those
    /// still going, and those a gap came for while they ran.
    pub fn unfinished_children(&self) -> Vec<Claim> {
        let mut out: Vec<Claim> = self
            .children
            .iter()
            .filter(|(_, child)| child.unfinished())
            .map(|(id, child)| Claim {
                child: id.clone(),
                card: child.card.clone(),
            })
            .collect();
        out.sort_by(|a, b| a.child.cmp(&b.child));
        out
    }

    /// `child`'s period was read back over.
    pub fn child_done(&mut self, child: &str) {
        if let Some(child) = self.children.get_mut(child) {
            child.done = true;
            child.dirty = false;
        }
    }

    /// The stream (or the server) went: children still running may lose events in the gap.
    pub fn gap(&mut self) {
        self.card_clock += 1;
        let tick = self.card_clock;
        for child in self.children.values_mut() {
            // A report the gap took would put the next one on the wrong period.
            child.periods.ended.clear();
            // Where an admitted prompt went may be lost with the gap: a read of the child says.
            for card in &mut child.periods.cards {
                if matches!(card.state, cards::Attach::Admitted(_) | cards::Attach::Next) {
                    card.to(cards::Attach::Unknown, tick);
                }
            }
            if !child.done || !child.periods.cards.is_empty() {
                child.dirty = true;
            }
        }
    }

    fn shell_created(&mut self, event: &Value, data: &Value) {
        let info = data.get("info").unwrap_or(&Value::Null);
        let (Some(id), Some(session), Some(call)) = (
            str_at(info, &["id"]),
            str_at(info, &["metadata", "sessionID"]),
            str_at(info, &["metadata", "callID"]),
        ) else {
            return;
        };
        let route = self.route(session);
        let key = format!("{}tool:{call}", route.prefix);
        if self.shells.contains_key(id) {
            return;
        }
        self.shells.insert(
            id.to_owned(),
            Shell {
                session: route.session,
                key,
            },
        );
        self.watches.push(ShellWatch {
            shell: id.to_owned(),
            directory: str_at(event, &["location", "directory"]).map(str::to_owned),
        });
    }

    /// Takes in what recovery read back for `session`'s run while the stream was down, so live
    /// events build on it: an item still running is open again (a live result keeps its name and
    /// input), a subagent's child is bound exactly to its card, an item that finished stops its
    /// shell, and a run that ended closes like a live end would.
    pub fn recovered(&mut self, session: &SessionId, recovered: &Recovered) -> Vec<BackendEvent> {
        let root = session.0.clone();
        for item in &recovered.items {
            let BackendEventKind::Item {
                key,
                status,
                body,
                parent,
            } = item
            else {
                continue;
            };
            let open = Open {
                body: body.clone(),
                parent: parent.clone(),
            };
            if *status == ItemStatus::Running {
                // Settled already: a read-back of it still running is older news.
                if !self.settled.contains_key(&ik(&root, key))
                    && !self.closed_cards.contains_key(&ik(&root, key))
                {
                    if matches!(
                        body,
                        TurnItemBody::AssistantMessage { .. } | TurnItemBody::Reasoning { .. }
                    ) {
                        self.frozen.insert(ik(&root, key));
                    }
                    self.items.insert(ik(&root, key), open);
                }
            } else {
                self.stop_shells(|shell| shell.session == root && &shell.key == key);
                self.settle(ik(&root, key), open);
            }
            if let TurnItemBody::Subagent { session: child, .. } = body
                && !child.is_empty()
            {
                // As a live follow-up: the child's stream may still be on its earlier work.
                let earlier = self
                    .children
                    .get(child)
                    .filter(|c| c.root == root && c.binding == Binding::Exact && c.card != *key)
                    .map(|c| (c.card.clone(), c.next_card.clone()));
                self.bind_child(child, key, &root, Binding::Exact);
                if *status == ItemStatus::Running {
                    if let (Some((earlier, next)), Some(bound)) = (earlier, self.children.get_mut(child)) {
                        bound.card = earlier;
                        bound.next_card = Some(next.unwrap_or_else(|| key.clone()));
                    }
                    self.track_card(child, &root, key, false);
                }
            }
        }
        let mut out = Vec::new();
        if let Some(outcome) = &recovered.outcome {
            for kind in self.end_run(&root, outcome) {
                out.push(BackendEvent {
                    run: None,
                    session: SessionId(root.clone()),
                    kind,
                });
            }
        }
        self.drain_replays(&mut out);
        out
    }

    /// The root's run ended with `outcome`, however that was learned: nothing of its own stays
    /// open but the cards of subagents still working. Returns the cards it closed.
    pub fn ended(&mut self, outcome: &RunOutcome) -> Vec<BackendEventKind> {
        match self.root.clone() {
            Some(root) => self.end_run(&root, outcome),
            None => Vec::new(),
        }
    }

    /// The run in `root` is over: nothing of its own is still open (what was is settled, so late
    /// events still build on it), and no shell of it is read. Its subagents' work stays open, and
    /// so do the cards of children that work on; the other cards close with the run's outcome,
    /// returned.
    fn end_run(&mut self, root: &str, outcome: &RunOutcome) -> Vec<BackendEventKind> {
        self.stop_shells(|shell| shell.session == root);
        let closed = self.end_cards(root, outcome);
        let owned = ik(root, "");
        // Settled, not forgotten: a late reply or result still builds on what is known.
        let open: Vec<String> = self
            .items
            .keys()
            .filter(|slot| {
                slot.strip_prefix(&owned)
                    .is_some_and(|key| !key.contains('/') && !self.card_stays(root, key))
            })
            .cloned()
            .collect();
        for slot in open {
            if let Some(item) = self.items.remove(&slot) {
                self.settle(slot, item);
            }
        }
        self.writes.retain(|key, _| !key.starts_with(&owned));
        self.usage.remove(root);
        closed
    }

    /// Stops reading the shells `done` picks.
    fn stop_shells(&mut self, done: impl Fn(&Shell) -> bool) {
        let finished: Vec<String> = self
            .shells
            .iter()
            .filter(|(_, shell)| done(shell))
            .map(|(id, _)| id.clone())
            .collect();
        for id in finished {
            self.shells.remove(&id);
            self.finished_shells.push(id);
        }
    }

    fn upsert(
        &mut self,
        key: String,
        status: ItemStatus,
        body: TurnItemBody,
        parent: Option<String>,
    ) -> BackendEventKind {
        let slot = ik(&self.current, &key);
        // A held event can arrive after a read recovered several periods of
        // a reused child. Its current call is no evidence about an old item.
        // Only a stand-in yields to the live binding. A later history read
        // can still resolve a shared card to a single call.
        let known = self
            .items
            .get(&slot)
            .or_else(|| self.settled.get(&slot))
            .and_then(|open| open.parent.clone());
        let parent = match known {
            Some(known) if !known.starts_with(claims::STAND_IN_PREFIX) => Some(known),
            known => parent.or(known),
        };
        // A card closed with its child's period stays closed.
        let status = match self.closed_cards.get(&slot) {
            Some(closed) if status == ItemStatus::Running => *closed,
            _ => status,
        };
        self.shown_under_stand_in(&key, status, &body, parent.as_deref());
        let open = Open {
            body: body.clone(),
            parent: parent.clone(),
        };
        if status == ItemStatus::Running {
            self.items.insert(slot, open);
        } else {
            self.settle(slot, open);
        }
        BackendEventKind::Item {
            key,
            status,
            body,
            parent,
        }
    }

    fn settle(&mut self, slot: String, open: Open) {
        self.items.remove(&slot);
        self.frozen.remove(&slot);
        if self.settled.insert(slot.clone(), open).is_none() {
            self.settled_order.push_back(slot);
            while self.settled_order.len() > SETTLED {
                if let Some(oldest) = self.settled_order.pop_front() {
                    self.settled.remove(&oldest);
                }
            }
        }
    }

    /// What is known of `key` in the session being mapped: open, or recently settled.
    fn known(&self, key: &str) -> Option<TurnItemBody> {
        let slot = ik(&self.current, key);
        self.items
            .get(&slot)
            .or_else(|| self.settled.get(&slot))
            .map(|open| open.body.clone())
    }

    fn open_body(&self, key: &str, fallback: &str) -> TurnItemBody {
        self.known(key).unwrap_or_else(|| tool_body(fallback))
    }

    /// Whether `event`, of the root session itself, is about an item that isn't known yet: the
    /// first word of work this mapper hasn't seen begin.
    pub fn is_new_item(&self, event: &Value) -> bool {
        let kind = event.get("type").and_then(Value::as_str).unwrap_or_default();
        let data = event.get("data").unwrap_or(&Value::Null);
        let Some(session) = str_at(data, &["sessionID"]) else {
            return false;
        };
        let text_key = |prefix: &str| {
            let message = str_at(data, &["assistantMessageID"]).unwrap_or_default();
            let ordinal = data.get("ordinal").and_then(Value::as_u64).unwrap_or(0);
            format!("{prefix}:{message}:{ordinal}")
        };
        let key = match kind {
            k if k.starts_with("session.text.") => text_key("text"),
            k if k.starts_with("session.reasoning.") => text_key("reasoning"),
            k if k.starts_with("session.tool.") => {
                format!("tool:{}", str_at(data, &["id"]).unwrap_or_default())
            }
            "permission.asked" => format!("approval:{}", str_at(data, &["id"]).unwrap_or_default()),
            "permission.replied" => {
                format!("approval:{}", str_at(data, &["requestID"]).unwrap_or_default())
            }
            _ => return false,
        };
        let slot = ik(session, &key);
        !self.items.contains_key(&slot) && !self.settled.contains_key(&slot)
    }

    fn map_session(
        &mut self,
        kind: &str,
        data: &Value,
        event_id: &str,
        route: &Route,
    ) -> Vec<BackendEventKind> {
        if let Some(child) = &route.child {
            self.child_lifecycle(child, kind, str_at(data, &["inboxID"]));
        }
        let prefix = &route.prefix;
        let parent = route.parent.clone();
        let text_key = |what: &str| {
            let message = str_at(data, &["assistantMessageID"]).unwrap_or_default();
            let ordinal = data.get("ordinal").and_then(Value::as_u64).unwrap_or(0);
            format!("{prefix}{what}:{message}:{ordinal}")
        };
        let tool_key = || format!("{prefix}tool:{}", str_at(data, &["id"]).unwrap_or_default());
        let text_body = |is_text: bool, text: String, streaming: bool| {
            if is_text {
                TurnItemBody::AssistantMessage { text, streaming }
            } else {
                TurnItemBody::Reasoning { text, streaming }
            }
        };
        match kind {
            "session.text.started" | "session.reasoning.started" => {
                let is_text = kind == "session.text.started";
                let key = text_key(if is_text { "text" } else { "reasoning" });
                if self.known(&key).is_some() {
                    // Already known, from a read-back: a late start must not reset it.
                    return Vec::new();
                }
                vec![self.upsert(
                    key,
                    ItemStatus::Running,
                    text_body(is_text, String::new(), true),
                    parent,
                )]
            }
            "session.text.delta" | "session.reasoning.delta" => {
                let is_text = kind == "session.text.delta";
                let key = text_key(if is_text { "text" } else { "reasoning" });
                let delta = str_at(data, &["delta"]).unwrap_or_default().to_owned();
                let slot = ik(&self.current, &key);
                if self.settled.contains_key(&slot) || self.frozen.contains(&slot) {
                    // Final already, or read back as it stood: deltas can't be placed against it.
                    return Vec::new();
                }
                let mut out = Vec::new();
                if !self.items.contains_key(&ik(&self.current, &key)) {
                    let session = str_at(data, &["sessionID"]).unwrap_or_default();
                    if self
                        .children
                        .get(session)
                        .is_some_and(|child| child.floor.is_some())
                    {
                        // A child's text starts with a numbered event, which is mapped or read
                        // back first: a piece of text not open is from before what was read.
                        return Vec::new();
                    }
                    out.push(self.upsert(
                        key.clone(),
                        ItemStatus::Running,
                        text_body(is_text, String::new(), true),
                        parent,
                    ));
                }
                if let Some(open) = self.items.get_mut(&ik(&self.current, &key)) {
                    open.body.append_text(&delta);
                }
                out.push(BackendEventKind::TextDelta { key, text: delta });
                out
            }
            "session.text.ended" | "session.reasoning.ended" => {
                let is_text = kind == "session.text.ended";
                let key = text_key(if is_text { "text" } else { "reasoning" });
                let text = match str_at(data, &["text"]) {
                    Some(text) => text.to_owned(),
                    None => match self.known(&key) {
                        Some(
                            TurnItemBody::AssistantMessage { text, .. }
                            | TurnItemBody::Reasoning { text, .. },
                        ) => text,
                        _ => String::new(),
                    },
                };
                if is_text && let Some(child) = route.child.as_ref().and_then(|c| self.children.get_mut(c)) {
                    child.last_text = Some(text.clone());
                }
                vec![self.upsert(
                    key,
                    ItemStatus::Completed,
                    text_body(is_text, text, false),
                    parent,
                )]
            }
            "session.tool.input.started" => {
                if self.known(&tool_key()).is_some() {
                    return Vec::new();
                }
                let name = str_at(data, &["name"]).unwrap_or("tool");
                vec![self.upsert(tool_key(), ItemStatus::Running, tool_body(name), parent)]
            }
            "session.tool.called" => {
                let key = tool_key();
                let input = data.get("input").cloned().unwrap_or(Value::Null);
                let mut body = self.open_body(&key, "tool");
                if let (TurnItemBody::FileChange { .. }, Some(content)) =
                    (&body, str_at(&input, &["content"]))
                {
                    self.writes.insert(ik(&self.current, &key), content.to_owned());
                }
                with_input(&mut body, input);
                vec![self.upsert(key, ItemStatus::Running, body, parent)]
            }
            "session.tool.progress" => {
                let key = tool_key();
                let metadata = data.get("metadata").cloned().unwrap_or(Value::Null);
                let mut body = match self.items.get(&ik(&self.current, &key)) {
                    Some(open) => open.body.clone(),
                    None => return Vec::new(),
                };
                match &mut body {
                    TurnItemBody::Subagent { .. } => {
                        if let Some(child) = str_at(&metadata, &["sessionID"]) {
                            let root = route.session.clone();
                            // A call following up a child takes over its work once the child takes
                            // its prompt, or starts its next period (see `cards`); until then, what
                            // the child does (late events of its last period too) is still the
                            // earlier call's.
                            let earlier = self
                                .children
                                .get(child)
                                .filter(|c| c.root == root && c.binding == Binding::Exact && c.card != key)
                                .map(|c| c.card.clone());
                            self.bind_child(child, &key, &root, Binding::Exact);
                            if let (Some(earlier), Some(bound)) = (earlier, self.children.get_mut(child)) {
                                bound.card = earlier;
                                bound.next_card = Some(key.clone());
                            }
                            self.track_card(child, &root, &key, true);
                            body = self.open_body(&key, "subagent");
                        }
                    }
                    TurnItemBody::Tool { metadata: slot, .. } => *slot = metadata,
                    // A shell's progress names its shell, which `shell.created` already reported.
                    _ => return Vec::new(),
                }
                vec![self.upsert(key, ItemStatus::Running, body, parent)]
            }
            "session.tool.success" | "session.tool.failed" => {
                let key = tool_key();
                let failed = kind == "session.tool.failed";
                let root = route.session.clone();
                // Only the call's own result names its child for sure; a session the card holds
                // from a guess binds nothing here.
                let mut card_child = None;
                if let Some(child) = str_at(data, &["metadata", "sessionID"])
                    && matches!(self.open_body(&key, "tool"), TurnItemBody::Subagent { .. })
                {
                    // S4: a call returns once its prompt is out, so its child may already work for
                    // another open call of this root (one whose prompt it took since): that card
                    // keeps the work, and this one takes it over only once the child takes its
                    // prompt (see `child_lifecycle`).
                    let working_for_another = self.children.get(child).is_some_and(|bound| {
                        bound.binding == Binding::Exact
                            && bound.root == root
                            && bound.card != key
                            && self.items.contains_key(&ik(&root, &bound.card))
                    });
                    if working_for_another {
                        if let Some(Open {
                            body: TurnItemBody::Subagent { session, .. },
                            ..
                        }) = self.items.get_mut(&ik(&root, &key))
                            && session.is_empty()
                        {
                            child.clone_into(session);
                        }
                    } else {
                        self.bind_child(child, &key, &root, Binding::Exact);
                    }
                    // Its progress was lost if it isn't tracked yet: where its prompt went is
                    // unknown.
                    self.track_card(child, &root, &key, false);
                    card_child = Some(child.to_owned());
                }
                let mut body = self.open_body(&key, "tool");
                self.stop_shells(|shell| shell.session == root && shell.key == key);
                let written = self.writes.remove(&ik(&self.current, &key));
                let status = with_result(&mut body, data, failed, written.as_deref());
                if let Some(child) = card_child.as_deref() {
                    if status == ItemStatus::Running {
                        self.card_returned(child, &root, &key);
                    } else if let Some(info) = self.children.get_mut(child) {
                        // The call failed: its card closes now, its child took nothing of it.
                        info.periods
                            .cards
                            .retain(|card| !(card.root == root && card.key == key));
                    }
                }
                vec![self.upsert(key, status, body, parent)]
            }
            "session.inbox.enqueued" => {
                // A finished subagent reports back to its parent as a synthetic message.
                let item = data.get("item").unwrap_or(&Value::Null);
                if str_at(item, &["type"]) != Some("synthetic")
                    || str_at(item, &["payload", "metadata", "source"]) != Some("subagent")
                {
                    return Vec::new();
                }
                let Some(child) = str_at(item, &["payload", "metadata", "childID"]) else {
                    return Vec::new();
                };
                let text = background_result(str_at(item, &["payload", "text"]).unwrap_or_default());
                let state = str_at(item, &["payload", "metadata", "state"]).unwrap_or("completed");
                self.child_reported(child, state, text)
            }
            "session.step.failed" => {
                if str_at(data, &["error", "type"]) == Some("aborted") {
                    return Vec::new();
                }
                let message = str_at(data, &["error", "message"]).unwrap_or("The step failed.");
                let body = TurnItemBody::Error {
                    message: message.to_owned(),
                };
                vec![self.upsert(
                    format!("{prefix}error:{event_id}"),
                    ItemStatus::Failed,
                    body,
                    parent,
                )]
            }
            "session.retry.scheduled" => {
                let attempt = data.get("attempt").and_then(Value::as_u64).unwrap_or(1);
                let why = str_at(data, &["error", "message"]).unwrap_or("the provider failed");
                let body = TurnItemBody::SystemNotice {
                    message: format!("Retrying (attempt {attempt}): {why}"),
                };
                let message = str_at(data, &["assistantMessageID"]).unwrap_or_default();
                vec![self.upsert(
                    format!("{prefix}retry:{message}"),
                    ItemStatus::Completed,
                    body,
                    parent,
                )]
            }
            "session.compaction.started" | "session.compaction.ended" | "session.compaction.failed" => {
                let (status, summary) = match kind {
                    "session.compaction.started" => (ItemStatus::Running, None),
                    "session.compaction.ended" => {
                        (ItemStatus::Completed, str_at(data, &["text"]).map(str::to_owned))
                    }
                    _ => (
                        ItemStatus::Failed,
                        str_at(data, &["error", "message"]).map(str::to_owned),
                    ),
                };
                let body = TurnItemBody::Compaction {
                    reason: str_at(data, &["reason"]).unwrap_or("auto").to_owned(),
                    summary,
                };
                vec![self.upsert(format!("{prefix}compaction"), status, body, parent)]
            }
            "session.step.ended" => {
                if route.child.is_some() {
                    return Vec::new();
                }
                let step = usage_of(data);
                let total = self.usage.entry(route.session.clone()).or_default();
                total.input += step.input;
                total.output += step.output;
                total.reasoning += step.reasoning;
                total.cache_read += step.cache_read;
                total.cache_write += step.cache_write;
                total.cost += step.cost;
                let body = TurnItemBody::Usage { usage: *total };
                let mut out = vec![self.upsert("usage".into(), ItemStatus::Completed, body, None)];
                // Composer: the context window after this step, for the composer's meter.
                let context = step.input + step.output + step.cache_read + step.cache_write;
                if context > 0 {
                    out.push(BackendEventKind::Usage {
                        context_tokens: context,
                    });
                }
                out
            }
            "session.execution.started" => {
                if route.child.is_none() {
                    self.usage.remove(&route.session);
                }
                Vec::new()
            }
            "session.execution.succeeded" | "session.execution.failed" | "session.execution.interrupted" => {
                if let Some(child) = &route.child {
                    let status = if kind == "session.execution.succeeded" {
                        ItemStatus::Completed
                    } else {
                        ItemStatus::Failed
                    };
                    self.stop_shells(|shell| shell.session == route.session && shell.key.starts_with(prefix));
                    let child = child.clone();
                    let mut out = self.child_period_ended(&child, status);
                    out.extend(self.finish_stand_in(&child, status));
                    return out;
                }
                let outcome = match kind {
                    "session.execution.succeeded" => RunOutcome::Completed,
                    "session.execution.failed" => RunOutcome::Failed {
                        message: str_at(data, &["error", "message"])
                            .unwrap_or("The run failed.")
                            .to_owned(),
                    },
                    _ => RunOutcome::Interrupted {
                        reason: str_at(data, &["reason"]).unwrap_or("user").to_owned(),
                    },
                };
                let mut out = self.end_run(&route.session, &outcome);
                out.push(BackendEventKind::RunFinished { outcome });
                out
            }
            "ftll.missed" => {
                let count = data.get("count").and_then(Value::as_u64).unwrap_or(0);
                self.missed += 1;
                let body = TurnItemBody::SystemNotice {
                    message: format!(
                        "{count} earlier events of this session were lost while FTLL worked out where it belongs."
                    ),
                };
                vec![self.upsert(
                    format!("{prefix}missed:{}", self.missed),
                    ItemStatus::Completed,
                    body,
                    parent,
                )]
            }
            "session.renamed" => match (str_at(data, &["title"]), &route.child) {
                (Some(title), None) => vec![BackendEventKind::Renamed {
                    title: title.to_owned(),
                }],
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    /// A child no card claims ended: its stand-in closes with its last reply.
    fn finish_stand_in(&mut self, child: &str, status: ItemStatus) -> Vec<BackendEventKind> {
        let Some(info) = self
            .children
            .get_mut(child)
            .filter(|info| info.binding == Binding::Unclaimed)
        else {
            return Vec::new();
        };
        info.done = true;
        let card = info.card.clone();
        let result = info.last_text.clone();
        info.root.clone_into(&mut self.current);
        let Some(open) = self.items.get(&ik(&self.current, &card)) else {
            return Vec::new();
        };
        let mut body = open.body.clone();
        if let TurnItemBody::Subagent { result: slot, .. } = &mut body
            && result.is_some()
        {
            *slot = result;
        }
        vec![self.upsert(card, status, body, None)]
    }
}

/// How a child's latest period ended, from its stored messages (newest first), with its last
/// reply: completed if its idle marker says it succeeded, failed otherwise, or if it died without
/// one. `None` while a period is going.
pub fn child_ending(messages: &[Value]) -> Option<(ItemStatus, Option<String>)> {
    let (ended, open) = periods(messages);
    if open
        .iter()
        .any(|m| m.get("type").and_then(Value::as_str) == Some("assistant"))
    {
        // Running, or died with its server before its marker.
        let reply = last_reply(&open);
        return Some((ItemStatus::Failed, reply));
    }
    let latest = ended.last()?;
    let status = match latest.first().and_then(|marker| str_at(marker, &["outcome"])) {
        Some("succeeded") => ItemStatus::Completed,
        _ => ItemStatus::Failed,
    };
    Some((status, last_reply(latest)))
}

/// The last non-empty text of the newest assistant message among `messages` (newest first).
fn last_reply(messages: &[Value]) -> Option<String> {
    messages
        .iter()
        .filter(|m| m.get("type").and_then(Value::as_str) == Some("assistant"))
        .find_map(|m| {
            let texts: Vec<&str> = m
                .get("content")
                .and_then(Value::as_array)?
                .iter()
                .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .filter(|text| !text.is_empty())
                .collect();
            (!texts.is_empty()).then(|| texts.join("\n\n"))
        })
}

/// Whether a stored message is an idle marker: OpenCode writes one as each busy period ends
/// (except an interruption by its own shutdown).
pub fn is_idle(message: &Value) -> bool {
    message.get("type").and_then(Value::as_str) == Some("idle")
}

/// Stored messages (newest first) cut into busy periods at their idle markers: the periods that
/// ended, oldest first, each newest first with its marker; then what came after the last marker,
/// newest first, which belongs to a period still going (or one that died without a marker).
pub fn periods(messages: &[Value]) -> (Vec<Vec<Value>>, Vec<Value>) {
    let first_marker = messages.iter().position(is_idle).unwrap_or(messages.len());
    let open = messages[..first_marker].to_vec();
    let mut ended = Vec::new();
    let mut rest = &messages[first_marker..];
    while let Some(marker) = rest.first() {
        let next = rest[1..].iter().position(is_idle).map_or(rest.len(), |i| i + 1);
        let mut period = vec![marker.clone()];
        period.extend(rest[1..next].iter().cloned());
        ended.push(period);
        rest = &rest[next..];
    }
    ended.reverse();
    (ended, open)
}

/// What OpenCode has stored for a run FTLL lost sight of while its event stream was down.
#[derive(Debug, Default, PartialEq)]
pub struct Recovered {
    /// Items as they stand, under the keys live events use, so either copy lands on the same item.
    pub items: Vec<BackendEventKind>,
    /// How the run ended, or `None` while OpenCode is still running it.
    pub outcome: Option<RunOutcome>,
    /// Something was still being written and left out; read the run again once it ends.
    pub unsettled: bool,
}

/// Reads a busy period back from its stored messages (newest first; see [`periods`]) and the
/// session's pending permission requests.
///
/// While the run is still `active`, only what is settled is restored: finished replies, tools that
/// ran or failed, tools still running, and pending approvals. A reply still being written arrives
/// whole with its live `text.ended`, so restoring part of it could only duplicate text.
///
/// Live events number text and reasoning parts per kind within a message (`ordinal`); captures from
/// OpenCode 2.4.6 agree. Were that wrong for a message with both, a recovered part would land as a
/// second item next to the streamed one rather than replace it.
pub fn recover(messages: &[Value], permissions: &[Value], active: bool) -> Recovered {
    let run: Vec<&Value> = messages.iter().collect();
    let mut items = Vec::new();
    let mut unsettled = false;
    for message in run.iter().rev() {
        if message.get("type").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let id = str_at(message, &["id"]).unwrap_or_default();
        let completed = !active || message.pointer("/time/completed").is_some();
        let (mut texts, mut thoughts) = (0, 0);
        let parts: &[Value] = message
            .get("content")
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice);
        for (index, part) in parts.iter().enumerate() {
            // A part with another after it is finished, even in a message still being written.
            let settled = completed || index + 1 < parts.len();
            let text = || str_at(part, &["text"]).unwrap_or_default().to_owned();
            let (key, status, body) = match part.get("type").and_then(Value::as_str) {
                Some("text") => {
                    texts += 1;
                    let body = TurnItemBody::AssistantMessage {
                        text: text(),
                        streaming: false,
                    };
                    (format!("text:{id}:{}", texts - 1), ItemStatus::Completed, body)
                }
                Some("reasoning") => {
                    thoughts += 1;
                    let body = TurnItemBody::Reasoning {
                        text: text(),
                        streaming: false,
                    };
                    (
                        format!("reasoning:{id}:{}", thoughts - 1),
                        ItemStatus::Completed,
                        body,
                    )
                }
                Some("tool") => {
                    let Some(tool) = str_at(part, &["id"]) else {
                        continue;
                    };
                    let state = part.get("state").unwrap_or(&Value::Null);
                    let mut body = tool_body(str_at(part, &["name"]).unwrap_or("tool"));
                    let input = state.get("input").cloned().unwrap_or(Value::Null);
                    let written = str_at(&input, &["content"]).map(str::to_owned);
                    with_input(&mut body, input);
                    let mut status = match str_at(state, &["status"]) {
                        Some("completed") => ItemStatus::Completed,
                        Some("error") => ItemStatus::Failed,
                        Some("running") if active => ItemStatus::Running,
                        // Running when its period ended: cut short, unless it is a subagent's
                        // card that named its child, which its child's own end settles.
                        Some("running")
                            if matches!(body, TurnItemBody::Subagent { .. })
                                && str_at(state, &["metadata", "sessionID"]).is_some() =>
                        {
                            ItemStatus::Running
                        }
                        Some("running") => ItemStatus::Failed,
                        // Still streaming its input: the live events will say what it is.
                        _ => {
                            unsettled |= active;
                            continue;
                        }
                    };
                    if status == ItemStatus::Running {
                        // What progress reported so far: a subagent's child session, say.
                        with_progress(&mut body, state.get("metadata").unwrap_or(&Value::Null));
                    } else {
                        status =
                            with_result(&mut body, state, status == ItemStatus::Failed, written.as_deref());
                    }
                    items.push(BackendEventKind::Item {
                        key: format!("tool:{tool}"),
                        status,
                        body,
                        parent: None,
                    });
                    continue;
                }
                _ => continue,
            };
            if settled {
                items.push(BackendEventKind::Item {
                    key,
                    status,
                    body,
                    parent: None,
                });
            } else {
                // Still being written: restored as it stands, streaming. Its live end completes
                // it, or (if that came before the read) the run's end closes it as stored.
                unsettled = true;
                let body = match body {
                    TurnItemBody::AssistantMessage { text, .. } => TurnItemBody::AssistantMessage {
                        text,
                        streaming: true,
                    },
                    TurnItemBody::Reasoning { text, .. } => TurnItemBody::Reasoning {
                        text,
                        streaming: true,
                    },
                    other => other,
                };
                items.push(BackendEventKind::Item {
                    key,
                    status: ItemStatus::Running,
                    body,
                    parent: None,
                });
            }
        }
    }
    if active {
        for (key, body) in permissions.iter().filter_map(approval) {
            items.push(BackendEventKind::Item {
                key,
                status: ItemStatus::Running,
                body,
                parent: None,
            });
        }
        return Recovered {
            items,
            outcome: None,
            unsettled,
        };
    }
    let ended = run
        .first()
        .filter(|m| m.get("type").and_then(Value::as_str) == Some("idle"));
    let outcome = match ended.and_then(|m| str_at(m, &["outcome"])) {
        Some("succeeded") => RunOutcome::Completed,
        Some("failed") => RunOutcome::Failed {
            message: "The run failed.".into(),
        },
        Some(_) => RunOutcome::Interrupted {
            reason: "user".into(),
        },
        // OpenCode writes an idle marker whenever a run ends; a run that stopped without one
        // died with its server.
        None => RunOutcome::Failed {
            message: "OpenCode stopped before this run finished.".into(),
        },
    };
    Recovered {
        items,
        outcome: Some(outcome),
        unsettled: false,
    }
}

/// A subagent card that names its child session by its call's `metadata.sessionID`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Claim {
    pub child: String,
    pub card: String,
}

impl Claim {
    /// The session the card's call was made in: `root`, or a child for a card inside one.
    pub fn parent(&self, root: &str) -> String {
        match self.card.split_once('/') {
            Some((session, _)) => session.to_owned(),
            None => root.to_owned(),
        }
    }
}

/// The subagent cards in `items` that name their child session, in order.
pub fn subagents(items: &[BackendEventKind]) -> Vec<Claim> {
    items
        .iter()
        .filter_map(|item| match item {
            BackendEventKind::Item {
                key,
                body: TurnItemBody::Subagent { session, .. },
                ..
            } if !session.is_empty() => Some(Claim {
                child: session.clone(),
                card: key.clone(),
            }),
            _ => None,
        })
        .collect()
}

/// How many calls in a session's stored messages name `child` by their `metadata.sessionID`.
pub fn calls_naming(messages: &[Value], child: &str) -> usize {
    messages
        .iter()
        .filter_map(|message| message.get("content").and_then(Value::as_array))
        .flatten()
        .filter(|part| {
            part.get("type").and_then(Value::as_str) == Some("tool")
                && str_at(part, &["state", "metadata", "sessionID"]) == Some(child)
        })
        .count()
}

/// The card a child's recovered work goes under when more than one call named it.
pub fn shared_card(child: &str) -> String {
    format!("{}{child}", ftll_backend::SHARED_CARD_PREFIX)
}

/// When a run's prompt was made: the last of its stored messages, newest first.
pub fn run_start(messages: &[Value]) -> Option<f64> {
    messages.last()?.pointer("/time/created")?.as_f64()
}

/// What the mapper already shows of a child.
#[derive(Debug, Default)]
pub struct Shown {
    /// Its items still open, by key inside the child, with the card each is under (`None` for a
    /// stand-in card, which a read-back replaces).
    pub open: HashMap<String, Option<String>>,
    /// The last of its messages seen live: a gap since may have hidden any work after it.
    pub last_seen: Option<String>,
}

/// A child session's history as read: its messages (newest first), its pending permission
/// requests, and whether it was running.
#[derive(Clone, Copy)]
pub struct ChildHistory<'a> {
    pub messages: &'a [Value],
    pub permissions: &'a [Value],
    pub active: bool,
}

/// A child session read back for the cards that claim it. Messages made since `since` (the root
/// run's start) are this run's, or, without `since`, its latest period's; so are any since the last
/// one seen live, which a gap may have hidden. Of its earlier work, only what is still open in
/// `shown` comes back, so an end a gap hid still closes it. `calls` is
/// how many calls in its parent's history name it, if that could be read whole.
///
/// OpenCode records nothing that links a child's prompt to the call that sent it, so recovery
/// never splits a child between calls. A child one call named goes under that call's card. A child
/// more than one call named, or whose calls couldn't be counted, goes under one card of its own,
/// "Recovered work from a subagent used more than once". Live work stays per call: an item already
/// shown under a call's card stays there.
pub fn recover_child(
    child: &str,
    cards: &[Claim],
    calls: Option<usize>,
    history: ChildHistory<'_>,
    since: Option<f64>,
    shown: &Shown,
) -> Vec<BackendEventKind> {
    let ChildHistory {
        messages,
        permissions,
        active,
    } = history;
    // Messages are newest first: this run's are a prefix of them.
    let run_end = match since {
        Some(since) => messages
            .iter()
            .position(|m| {
                m.pointer("/time/created")
                    .and_then(Value::as_f64)
                    .is_some_and(|created| created < since)
            })
            .unwrap_or(messages.len()),
        // Its latest period: the one going, or else the last that ended.
        None => {
            let (ended, open) = periods(messages);
            if open
                .iter()
                .any(|m| m.get("type").and_then(Value::as_str) == Some("assistant"))
            {
                open.len()
            } else {
                open.len() + ended.last().map_or(0, Vec::len)
            }
        }
    };
    // And everything since the last message seen live: a gap since may have hidden any of it.
    // With none seen, all of it: the read stands for everything up to its sequence number, so
    // live events it covers are dropped, and none may be of work it left out.
    let seen_end = shown
        .last_seen
        .as_deref()
        .and_then(|seen| {
            messages
                .iter()
                .position(|m| m.get("id").and_then(Value::as_str) == Some(seen))
                .map(|at| at + 1)
        })
        .unwrap_or(messages.len());
    let this_run = &messages[..run_end.max(seen_end)];
    let mut items = Vec::new();
    let card = match cards {
        [only] if calls.is_some_and(|calls| calls <= 1) => only.card.clone(),
        _ => {
            let card = shared_card(child);
            items.push(BackendEventKind::Item {
                key: card.clone(),
                status: ItemStatus::Completed,
                body: TurnItemBody::Subagent {
                    // Not the child's binding: live work still goes under the call that names it.
                    session: String::new(),
                    agent: String::new(),
                    description: "Recovered work from a subagent used more than once".into(),
                    prompt: String::new(),
                    result: None,
                },
                parent: None,
            });
            card
        }
    };
    let assistant = |m: &&Value| m.get("type").and_then(Value::as_str) == Some("assistant");
    // Earlier work still shown open: its end may be what a gap hid.
    let earlier: Vec<Value> = messages[this_run.len()..]
        .iter()
        .filter(assistant)
        .cloned()
        .collect();
    if !earlier.is_empty() && !shown.open.is_empty() {
        let still_open = recover(&earlier, &[], active)
            .items
            .into_iter()
            .filter(|item| matches!(item, BackendEventKind::Item { key, .. } if shown.open.contains_key(key)))
            .collect();
        items.extend(under(child, &card, shown, still_open));
    }
    // Its prompts, answers and tools since the run started, as one stretch of work.
    let work: Vec<Value> = this_run.iter().filter(assistant).cloned().collect();
    items.extend(under(
        child,
        &card,
        shown,
        recover(&work, permissions, active).items,
    ));
    items
}

/// A child session's recovered items as its root reports them: keyed inside the child's
/// namespace and pointing at the card already showing them, or else at `card`, as live events
/// for the child are.
pub fn under(child: &str, card: &str, shown: &Shown, items: Vec<BackendEventKind>) -> Vec<BackendEventKind> {
    items
        .into_iter()
        .filter_map(|item| match item {
            BackendEventKind::Item {
                key,
                status,
                body,
                parent,
            } => {
                let parent = parent
                    .or_else(|| shown.open.get(&key).cloned().flatten())
                    .unwrap_or_else(|| card.to_owned());
                Some(BackendEventKind::Item {
                    key: format!("{child}/{key}"),
                    status,
                    body,
                    parent: Some(parent),
                })
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn history(messages: &[Value]) -> ChildHistory<'_> {
        ChildHistory {
            messages,
            permissions: &[],
            active: false,
        }
    }

    fn item(key: &str, status: ItemStatus, body: TurnItemBody) -> BackendEventKind {
        BackendEventKind::Item {
            key: key.into(),
            status,
            body,
            parent: None,
        }
    }

    fn reply(text: &str) -> TurnItemBody {
        TurnItemBody::AssistantMessage {
            text: text.into(),
            streaming: false,
        }
    }

    fn live(kind: &str, data: Value) -> Value {
        json!({ "type": kind, "data": data })
    }

    fn items(out: &[BackendEvent]) -> Vec<(String, Option<String>)> {
        out.iter()
            .filter_map(|e| match &e.kind {
                BackendEventKind::Item { key, parent, .. } => Some((key.clone(), parent.clone())),
                _ => None,
            })
            .collect()
    }

    fn subagent_call(mapper: &mut Mapper, call: &str, description: &str) {
        mapper.map(&live(
            "session.tool.input.started",
            json!({ "sessionID": "root", "id": call, "name": "subagent" }),
        ));
        mapper.map(&live(
            "session.tool.called",
            json!({ "sessionID": "root", "id": call, "input": { "description": description } }),
        ));
    }

    fn child_reply(n: u64) -> Value {
        live(
            "session.text.ended",
            json!({ "sessionID": "child", "assistantMessageID": format!("m{n}"), "ordinal": 0, "text": "hi" }),
        )
    }

    /// Review 4, the held-events decision: a child's work waits in its root's mapper until a card
    /// claims it, and is then reported under that card, in order.
    #[test]
    fn a_childs_work_waits_for_its_card_and_lands_under_it() {
        let mut mapper = Mapper::for_root("root", HeldStore::default());
        assert!(mapper.map(&child_reply(0)).is_empty(), "no card claims it yet");
        assert!(mapper.map(&child_reply(1)).is_empty());
        subagent_call(&mut mapper, "call_1", "look");
        let progress = live(
            "session.tool.progress",
            json!({ "sessionID": "root", "id": "call_1", "metadata": { "sessionID": "child" } }),
        );
        let out = mapper.map(&progress);
        assert!(out.iter().all(|e| e.session.0 == "root"));
        assert_eq!(
            items(&out)[1..],
            [
                ("child/text:m0:0".into(), Some("tool:call_1".into())),
                ("child/text:m1:0".into(), Some("tool:call_1".into()))
            ]
        );
        assert_eq!(
            items(&mapper.map(&child_reply(2))),
            [("child/text:m2:0".into(), Some("tool:call_1".into()))]
        );
        assert_eq!(mapper.next_deadline(), None);
    }

    /// Review 4, the held-events decision: work no card claims in time goes under a stand-in card
    /// rather than being dropped, and moves to the real card if one claims it later.
    #[test]
    fn unclaimed_work_goes_under_a_stand_in_and_moves_to_its_real_card() {
        let mut mapper = Mapper::for_root("root", HeldStore::default()).with_unclaimed_after(Duration::ZERO);
        mapper.map(&child_reply(0));
        let deadline = mapper.next_deadline().expect("it waits for a card");
        let out = mapper.expire(deadline);
        assert_eq!(
            items(&out),
            [
                ("unclaimed:child".into(), None),
                ("child/text:m0:0".into(), Some("unclaimed:child".into()))
            ]
        );
        assert!(
            matches!(&out[0].kind, BackendEventKind::Item { body: TurnItemBody::Subagent { description, .. }, .. } if description == "Unclaimed subagent")
        );
        assert_eq!(
            items(&mapper.map(&child_reply(1))),
            [("child/text:m1:0".into(), Some("unclaimed:child".into()))]
        );

        subagent_call(&mut mapper, "call_1", "look");
        let done = live(
            "session.tool.success",
            json!({ "sessionID": "root", "id": "call_1", "metadata": { "sessionID": "child", "status": "running" } }),
        );
        let moved = items(&mapper.map(&done));
        assert_eq!(
            moved[1..],
            [
                ("child/text:m0:0".into(), Some("tool:call_1".into())),
                ("child/text:m1:0".into(), Some("tool:call_1".into())),
                ("unclaimed:child".into(), None)
            ],
            "everything moves, and the stand-in says so"
        );
        assert_eq!(
            items(&mapper.map(&child_reply(2))),
            [("child/text:m2:0".into(), Some("tool:call_1".into()))]
        );
    }

    /// A child under a stand-in: its wait ran out.
    fn under_stand_in(mapper: &mut Mapper) {
        let deadline = mapper.next_deadline().expect("waiting");
        mapper.expire(deadline);
    }

    /// The last report of `key` in `out`.
    fn last<'a>(out: &'a [BackendEvent], key: &str) -> Option<&'a BackendEventKind> {
        out.iter()
            .rev()
            .map(|e| &e.kind)
            .find(|k| matches!(k, BackendEventKind::Item { key: k, .. } if k == key))
    }

    /// Review 5, item 1: text whose start was missed moves with what streamed, once, and nothing
    /// is replayed.
    #[test]
    fn a_move_carries_streamed_text_whole_and_replays_nothing() {
        let mut mapper = Mapper::for_root("root", HeldStore::default()).with_unclaimed_after(Duration::ZERO);
        let delta = live(
            "session.text.delta",
            json!({ "sessionID": "child", "assistantMessageID": "m", "ordinal": 0, "delta": "hello" }),
        );
        mapper.map(&delta);
        under_stand_in(&mut mapper);
        subagent_call(&mut mapper, "call_1", "look");
        let out = mapper.map(&live(
            "session.tool.progress",
            json!({ "sessionID": "root", "id": "call_1", "metadata": { "sessionID": "child" } }),
        ));
        assert!(
            !out.iter()
                .any(|e| matches!(e.kind, BackendEventKind::TextDelta { .. })),
            "nothing replayed: {out:?}"
        );
        assert!(
            matches!(last(&out, "child/text:m:0"), Some(BackendEventKind::Item {
            status: ItemStatus::Running,
            body: TurnItemBody::AssistantMessage { text, .. },
            parent: Some(card),
            ..
        }) if text == "hello" && card == "tool:call_1")
        );
        assert_eq!(
            claims::open_parent(&mapper, "root", "child/text:m:0").as_deref(),
            Some("tool:call_1")
        );
        let more = mapper.map(&live(
            "session.text.delta",
            json!({ "sessionID": "child", "assistantMessageID": "m", "ordinal": 0, "delta": " there" }),
        ));
        assert!(matches!(
            &more[..],
            [BackendEvent {
                kind: BackendEventKind::TextDelta { .. },
                ..
            }]
        ));
    }

    /// Review 5, item 1: a running shell moves with the output read so far, and goes on being fed.
    #[test]
    fn a_move_keeps_a_running_shells_output() {
        let mut mapper = Mapper::for_root("root", HeldStore::default()).with_unclaimed_after(Duration::ZERO);
        mapper.map(&live(
            "session.tool.input.started",
            json!({ "sessionID": "child", "id": "cmd", "name": "shell" }),
        ));
        under_stand_in(&mut mapper);
        mapper.map(&live(
            "shell.created",
            json!({ "info": { "id": "sh_1", "metadata": { "sessionID": "child", "callID": "cmd" } } }),
        ));
        assert_eq!(mapper.take_shell_watches().len(), 1);
        mapper.shell_output("sh_1", "polled prefix\n");
        subagent_call(&mut mapper, "call_1", "look");
        let out = mapper.map(&live(
            "session.tool.progress",
            json!({ "sessionID": "root", "id": "call_1", "metadata": { "sessionID": "child" } }),
        ));
        assert!(
            matches!(last(&out, "child/tool:cmd"), Some(BackendEventKind::Item {
            status: ItemStatus::Running,
            body: TurnItemBody::CommandExecution { output: Some(output), .. },
            parent: Some(card),
            ..
        }) if output == "polled prefix\n" && card == "tool:call_1")
        );
        assert_eq!(mapper.take_shell_watches(), [], "the reader isn't started again");
        assert_eq!(
            mapper.shell_output("sh_1", "more").len(),
            1,
            "and its output still lands"
        );
    }

    /// Review 5, item 1: a card a read-back restores claims a child from its stand-in the same way.
    #[test]
    fn a_read_back_claim_moves_a_stand_ins_items() {
        let mut mapper = Mapper::for_root("root", HeldStore::default()).with_unclaimed_after(Duration::ZERO);
        mapper.map(&child_reply(0));
        under_stand_in(&mut mapper);
        let card = BackendEventKind::Item {
            key: "tool:call_1".into(),
            status: ItemStatus::Running,
            body: TurnItemBody::Subagent {
                session: "child".into(),
                agent: String::new(),
                description: "look".into(),
                prompt: "look".into(),
                result: None,
            },
            parent: None,
        };
        let recovered = Recovered {
            items: vec![card],
            outcome: None,
            unsettled: false,
        };
        let out = mapper.recovered(&SessionId("root".into()), &recovered);
        assert!(
            matches!(last(&out, "child/text:m0:0"), Some(BackendEventKind::Item {
            status: ItemStatus::Completed,
            parent: Some(card),
            ..
        }) if card == "tool:call_1")
        );
        assert!(
            matches!(last(&out, "unclaimed:child"), Some(BackendEventKind::Item {
            body: TurnItemBody::Subagent { result: Some(note), .. },
            ..
        }) if note == "Moved to the subagent that started it.")
        );
    }

    /// Review 5, item 6: a child deleted before any card claimed it keeps what it sent, under a
    /// closed stand-in, and a later claim still moves it.
    #[test]
    fn a_child_deleted_before_a_claim_keeps_its_work() {
        let mut mapper = Mapper::for_root("root", HeldStore::default());
        mapper.map(&child_reply(0));
        let out = mapper.map(&live("session.deleted", json!({ "sessionID": "child" })));
        assert_eq!(
            items(&out),
            [
                ("unclaimed:child".into(), None),
                ("child/text:m0:0".into(), Some("unclaimed:child".into())),
                ("unclaimed:child".into(), None)
            ]
        );
        assert!(matches!(
            &out[2].kind,
            BackendEventKind::Item {
                status: ItemStatus::Completed,
                ..
            }
        ));
        assert_eq!(mapper.next_deadline(), None);
        subagent_call(&mut mapper, "call_1", "look");
        let claim = live(
            "session.tool.progress",
            json!({ "sessionID": "root", "id": "call_1", "metadata": { "sessionID": "child" } }),
        );
        let moved = items(&mapper.map(&claim));
        assert!(
            moved.contains(&("child/text:m0:0".into(), Some("tool:call_1".into()))),
            "{moved:?}"
        );
    }

    fn claim(card: &str) -> Claim {
        Claim {
            child: "child".into(),
            card: card.into(),
        }
    }

    fn keyed(items: Vec<BackendEventKind>) -> Vec<(String, Option<String>)> {
        items
            .into_iter()
            .filter_map(|item| match item {
                BackendEventKind::Item { key, parent, .. } => Some((key, parent)),
                _ => None,
            })
            .collect()
    }

    fn answer(id: &str) -> Value {
        json!({ "id": id, "type": "assistant", "time": { "completed": 2 }, "content": [{ "type": "text", "text": id }] })
    }

    fn prompt(text: &str) -> Value {
        json!({ "id": format!("u-{text}"), "type": "user", "text": text })
    }

    /// A parent's stored call naming `child`.
    fn call(id: &str, child: &str) -> Value {
        json!({ "id": format!("m-{id}"), "type": "assistant", "content": [
            { "type": "tool", "id": id, "name": "subagent", "state": { "status": "completed", "metadata": { "sessionID": child } } }
        ] })
    }

    fn timed(mut message: Value, created: f64) -> Value {
        message["time"]["created"] = json!(created);
        message
    }

    /// Review 7, the shared-card decision: a child one call named is read back under that call's
    /// card, this run's work only.
    #[test]
    fn a_child_one_call_named_is_read_back_under_its_card() {
        let calls = calls_naming(&[call("first", "child"), call("other", "elsewhere")], "child");
        assert_eq!(calls, 1);
        let messages = [
            timed(answer("m_b"), 30.0),
            timed(prompt("again"), 25.0),
            timed(answer("m_a"), 20.0),
            timed(prompt("go"), 10.0),
            timed(answer("before"), 5.0),
        ];
        // Seen live up to this run's prompt.
        let seen = Shown {
            last_seen: Some("u-go".into()),
            ..Shown::default()
        };
        let got = keyed(recover_child(
            "child",
            &[claim("tool:first")],
            Some(calls),
            history(&messages),
            Some(10.0),
            &seen,
        ));
        assert_eq!(
            got,
            [
                ("child/text:m_a:0".into(), Some("tool:first".into())),
                ("child/text:m_b:0".into(), Some("tool:first".into()))
            ],
            "work from before this run stays where it is"
        );
        // Never seen live: the read covers all of it, so all of it is read.
        let got = keyed(recover_child(
            "child",
            &[claim("tool:first")],
            Some(calls),
            history(&messages),
            Some(10.0),
            &Shown::default(),
        ));
        assert_eq!(got.len(), 3, "{got:?}");
    }

    /// Review 7, items 2 and 4 and the shared-card decision: a child more than one call named is
    /// never split between them, whatever its prompts say. All of it goes under one card that says
    /// so: the rejected-call, extra-round and reordered cases all land there.
    #[test]
    fn a_child_more_than_one_call_named_goes_under_one_shared_card() {
        let calls = calls_naming(&[call("followup", "child"), call("rejected", "child")], "child");
        assert_eq!(calls, 2);
        let messages = [
            answer("accepted"),
            prompt("same"),
            answer("first"),
            prompt("same"),
        ];
        for cards in [
            vec![claim("tool:rejected"), claim("tool:followup")],
            vec![claim("tool:followup")],
        ] {
            let got = recover_child(
                "child",
                &cards,
                Some(calls),
                history(&messages),
                None,
                &Shown::default(),
            );
            assert!(
                matches!(&got[0], BackendEventKind::Item { key, body: TurnItemBody::Subagent { description, session, .. }, .. }
                if key == "reused:child" && description == "Recovered work from a subagent used more than once" && session.is_empty())
            );
            assert_eq!(
                keyed(got)[1..],
                [
                    ("child/text:first:0".into(), Some("reused:child".into())),
                    ("child/text:accepted:0".into(), Some("reused:child".into()))
                ]
            );
        }
        // Calls that couldn't be counted are treated the same way.
        let got = recover_child(
            "child",
            &[claim("tool:followup")],
            None,
            history(&messages),
            None,
            &Shown::default(),
        );
        assert_eq!(keyed(got)[0].0, "reused:child");
    }

    /// A card inside a child counts its calls in its own session.
    #[test]
    fn a_nested_card_names_its_own_session_as_parent() {
        let nested = Claim {
            child: "grandchild".into(),
            card: "child/tool:deep".into(),
        };
        assert_eq!(nested.parent("root"), "child");
        assert_eq!(claim("tool:first").parent("root"), "root");
    }

    /// Review 7, item 5: items closed by the server going away keep their own keys, so a later
    /// move updates them rather than adding copies.
    #[test]
    fn items_closed_by_a_server_exit_move_under_their_own_keys() {
        let mut mapper = Mapper::for_root("root", HeldStore::default()).with_unclaimed_after(Duration::ZERO);
        mapper.map(&live(
            "session.tool.input.started",
            json!({ "sessionID": "child", "id": "cmd", "name": "shell" }),
        ));
        under_stand_in(&mut mapper);
        mapper.forget_open();
        subagent_call(&mut mapper, "call_1", "look");
        let out = mapper.map(&live(
            "session.tool.progress",
            json!({ "sessionID": "root", "id": "call_1", "metadata": { "sessionID": "child" } }),
        ));
        let keys: Vec<String> = items(&out).into_iter().map(|(key, _)| key).collect();
        assert!(keys.contains(&"child/tool:cmd".to_owned()), "{keys:?}");
        assert!(keys.iter().all(|key| !key.contains('\u{1f}')), "{keys:?}");
        assert!(matches!(
            last(&out, "child/tool:cmd"),
            Some(BackendEventKind::Item {
                status: ItemStatus::Failed,
                ..
            })
        ));
    }

    /// Review 6, item 6, under the busy-period model: the root's run failing doesn't end its
    /// child's period, so the child's work under a stand-in moves to its card as it stands, still
    /// open, for the child's own events (or its read-back) to finish.
    #[test]
    fn a_failed_root_run_leaves_its_childs_work_open_when_it_moves() {
        let mut mapper = Mapper::for_root("root", HeldStore::default()).with_unclaimed_after(Duration::ZERO);
        mapper.map(&live(
            "session.tool.input.started",
            json!({ "sessionID": "child", "id": "cmd", "name": "shell" }),
        ));
        mapper.map(&live(
            "session.text.delta",
            json!({ "sessionID": "child", "assistantMessageID": "m", "ordinal": 0, "delta": "half" }),
        ));
        under_stand_in(&mut mapper);
        mapper.map(&live(
            "session.execution.failed",
            json!({ "sessionID": "root", "error": { "message": "boom" } }),
        ));
        subagent_call(&mut mapper, "call_1", "look");
        let out = mapper.map(&live(
            "session.tool.progress",
            json!({ "sessionID": "root", "id": "call_1", "metadata": { "sessionID": "child" } }),
        ));
        assert!(matches!(
            last(&out, "child/tool:cmd"),
            Some(BackendEventKind::Item { status: ItemStatus::Running, parent: Some(card), .. }) if card == "tool:call_1"
        ));
        assert!(
            matches!(last(&out, "child/text:m:0"), Some(BackendEventKind::Item {
            status: ItemStatus::Running,
            body: TurnItemBody::AssistantMessage { text, streaming: true },
            parent: Some(card),
            ..
        }) if text == "half" && card == "tool:call_1")
        );
    }

    /// Review 6, item 5: every root mapper and the pump hold within one budget.
    #[test]
    fn every_root_holds_within_one_budget() {
        let held = HeldStore::with_total(64 * 1024);
        let mut roots = [
            Mapper::for_root("a", held.clone()),
            Mapper::for_root("b", held.clone()),
        ];
        for (n, mapper) in roots.iter_mut().enumerate() {
            for m in 0..40 {
                mapper.map(&live(
                    "session.text.ended",
                    json!({ "sessionID": format!("child{n}"), "assistantMessageID": format!("m{m}"), "ordinal": 0, "text": "x".repeat(2048) }),
                ));
            }
        }
        assert!(held.bytes() <= 64 * 1024, "{}", held.bytes());
    }

    /// A title never says which card a child works for: only its call's `metadata.sessionID`.
    #[test]
    fn a_title_never_binds_a_child() {
        let mut mapper = Mapper::for_root("root", HeldStore::default());
        subagent_call(&mut mapper, "call_1", "look");
        mapper.map(&live(
            "session.created",
            json!({ "sessionID": "child", "parentID": "root", "title": "look" }),
        ));
        assert!(
            mapper.map(&child_reply(0)).is_empty(),
            "it still waits for its call to name it"
        );
    }

    /// Review 4, item 5: a subagent call still running when read back keeps the child session its
    /// progress named, and stays running; its child's live work then lands on it.
    #[test]
    fn a_running_subagent_read_back_keeps_its_child() {
        let messages = [
            json!({ "id": "msg_a", "type": "assistant", "time": { "created": 1 },
                    "content": [{ "type": "tool", "id": "call_1", "name": "subagent",
                                  "state": { "status": "running",
                                             "input": { "agent": "explore", "description": "look", "prompt": "look" },
                                             "metadata": { "sessionID": "child" } } }] }),
            json!({ "id": "msg_u", "type": "user" }),
        ];
        let recovered = recover(&messages, &[], true);
        let [BackendEventKind::Item { status, body, .. }] = recovered.items.as_slice() else {
            panic!("one card: {recovered:?}")
        };
        assert_eq!(*status, ItemStatus::Running);
        assert!(matches!(body, TurnItemBody::Subagent { session, .. } if session == "child"));
        assert_eq!(
            subagents(&recovered.items),
            [Claim {
                child: "child".into(),
                card: "tool:call_1".into(),
            }]
        );

        let mut mapper = Mapper::default();
        mapper.recovered(&SessionId("root".into()), &recovered);
        let out = mapper.map(&json!({ "type": "session.text.ended",
            "data": { "sessionID": "child", "assistantMessageID": "m", "ordinal": 0, "text": "hi" } }));
        assert!(
            matches!(&out[..], [BackendEvent { session, kind: BackendEventKind::Item { key, parent: Some(card), .. }, .. }]
                if session.0 == "root" && key == "child/text:m:0" && card == "tool:call_1"),
            "{out:?}"
        );
    }

    #[test]
    fn a_run_that_ended_unseen_is_recovered_from_its_messages() {
        let messages = [
            json!({"id": "msg_idle", "type": "idle", "outcome": "succeeded"}),
            json!({"id": "msg_a", "type": "assistant", "content": [
                {"type": "reasoning", "text": "Thinking it over"},
                {"type": "text", "text": "pong"}
            ]}),
            json!({"id": "msg_u", "type": "user", "text": "Reply with exactly: pong"}),
        ];
        let thought = TurnItemBody::Reasoning {
            text: "Thinking it over".into(),
            streaming: false,
        };
        assert_eq!(
            recover(&messages, &[], false),
            Recovered {
                items: vec![
                    item("reasoning:msg_a:0", ItemStatus::Completed, thought),
                    item("text:msg_a:0", ItemStatus::Completed, reply("pong")),
                ],
                outcome: Some(RunOutcome::Completed),
                unsettled: false,
            }
        );
    }

    /// Stored tool parts as OpenCode 2.4.6 returns them from `session.message.list`.
    #[test]
    fn stored_tools_come_back_with_their_outcome() {
        let messages = [
            json!({"id": "msg_idle", "type": "idle", "outcome": "succeeded"}),
            json!({"id": "msg_a", "type": "assistant", "time": {"created": 1, "completed": 2}, "content": [
                {"type": "tool", "id": "t-shell", "name": "shell", "executed": false,
                 "state": {"status": "completed", "input": {"command": "echo probe-tool"},
                           "content": [{"type": "text", "text": "probe-tool\n"}],
                           "metadata": {"status": "completed", "truncated": false, "exit": 0}},
                 "time": {"created": 1, "ran": 1, "completed": 2}},
                {"type": "tool", "id": "t-read", "name": "read", "executed": false,
                 "state": {"status": "error", "input": {"path": "/nope"},
                           "error": {"type": "unknown", "message": "no such file"}},
                 "time": {"created": 1}}
            ]}),
            json!({"id": "msg_u", "type": "user", "text": "go"}),
        ];
        let recovered = recover(&messages, &[], false);
        assert_eq!(
            recovered.items,
            [
                item(
                    "tool:t-shell",
                    ItemStatus::Completed,
                    TurnItemBody::CommandExecution {
                        command: "echo probe-tool".into(),
                        output: Some("probe-tool\n".into()),
                        exit_code: Some(0),
                    }
                ),
                item(
                    "tool:t-read",
                    ItemStatus::Failed,
                    TurnItemBody::Tool {
                        name: "read".into(),
                        input: json!({"path": "/nope"}),
                        output: Some("no such file".into()),
                        images: vec![],
                        metadata: Value::Null,
                    }
                ),
            ]
        );
    }

    #[test]
    fn a_still_active_run_gets_what_settled_and_its_pending_approvals_but_no_end() {
        let messages = [
            json!({"id": "msg_b", "type": "assistant", "time": {"created": 3}, "content": [
                {"type": "text", "text": "Writing the file."},
                {"type": "tool", "id": "t-write", "name": "write", "executed": false,
                 "state": {"status": "running", "input": {"path": "made.txt", "content": "hi"}, "metadata": {}},
                 "time": {"created": 3, "ran": 3}}
            ]}),
            json!({"id": "msg_a", "type": "assistant", "time": {"created": 1, "completed": 2}, "content": [
                {"type": "text", "text": "pong"}
            ]}),
            json!({"id": "msg_u", "type": "user", "text": "go"}),
        ];
        let permissions = [json!({
            "id": "per_1", "sessionID": "ses_1", "action": "edit", "resources": ["made.txt"],
            "save": ["*"], "source": {"type": "tool", "messageID": "msg_b", "id": "t-write"}
        })];
        let recovered = recover(&messages, &permissions, true);
        assert_eq!(recovered.outcome, None, "OpenCode is still running it");
        assert_eq!(
            recovered.items,
            [
                item("text:msg_a:0", ItemStatus::Completed, reply("pong")),
                // Model output comes part by part: text with a tool call after it is finished.
                item("text:msg_b:0", ItemStatus::Completed, reply("Writing the file.")),
                item(
                    "tool:t-write",
                    ItemStatus::Running,
                    TurnItemBody::FileChange {
                        path: "made.txt".into(),
                        diffs: vec![],
                    }
                ),
                item(
                    "approval:per_1",
                    ItemStatus::Running,
                    TurnItemBody::ApprovalRequest {
                        approval: ftll_protocol::ApprovalId("per_1".into()),
                        action: "edit".into(),
                        resources: vec!["made.txt".into()],
                        decision: None,
                        kind: ftll_protocol::ApprovalKind::FileEdit,
                        always: vec!["*".into()],
                        diff: None,
                        reason: None,
                        subagent: None,
                    }
                ),
            ],
            "the half-written reply is left to its live end"
        );
    }

    #[test]
    fn a_reply_still_being_written_comes_back_streaming() {
        let messages = [
            json!({"id": "msg_b", "type": "assistant", "time": {"created": 3}, "content": [
                {"type": "text", "text": "still being writ"}
            ]}),
            json!({"id": "msg_u", "type": "user", "text": "go"}),
        ];
        let recovered = recover(&messages, &[], true);
        let streaming = TurnItemBody::AssistantMessage {
            text: "still being writ".into(),
            streaming: true,
        };
        assert_eq!(
            recovered.items,
            [item("text:msg_b:0", ItemStatus::Running, streaming)]
        );
        assert!(recovered.unsettled);
    }

    #[test]
    fn stored_messages_split_into_busy_periods_at_idle_markers() {
        // Newest first: a period going (a wake joined it), one that ended, and one before it.
        let messages = [
            json!({"id": "m7", "type": "assistant"}),
            json!({"id": "m6", "type": "synthetic"}),
            json!({"id": "m5", "type": "user"}),
            json!({"id": "m4", "type": "idle", "outcome": "succeeded"}),
            json!({"id": "m3", "type": "assistant"}),
            json!({"id": "m2", "type": "user"}),
            json!({"id": "m1", "type": "idle", "outcome": "interrupted"}),
            json!({"id": "m0", "type": "assistant"}),
        ];
        let (ended, open) = periods(&messages);
        let ids = |list: &[Value]| {
            list.iter()
                .map(|m| m["id"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(&open),
            ["m7", "m6", "m5"],
            "a synthetic message doesn't split a period"
        );
        assert_eq!(ended.len(), 2);
        assert_eq!(ids(&ended[0]), ["m1", "m0"], "oldest first");
        assert_eq!(ids(&ended[1]), ["m4", "m3", "m2"]);
    }

    /// A background subagent call in `ses_0` naming `child`, as OpenCode 2.4.6 reports it: input,
    /// progress, then the call returning at once.
    fn background_call(mapper: &mut Mapper, id: &str) -> Vec<BackendEvent> {
        let mut out = call_named(mapper, id);
        out.extend(call_returned(mapper, id));
        out
    }

    /// A call's input and the progress naming `child`, before it sends its prompt.
    fn call_named(mapper: &mut Mapper, id: &str) -> Vec<BackendEvent> {
        let mut out = Vec::new();
        for event in [
            live(
                "session.tool.input.started",
                json!({"sessionID": "ses_0", "id": id, "name": "subagent"}),
            ),
            live(
                "session.tool.called",
                json!({"sessionID": "ses_0", "id": id, "input": {"agent": "explore", "description": id, "prompt": "work"}}),
            ),
            live(
                "session.tool.progress",
                json!({"sessionID": "ses_0", "id": id, "metadata": {"sessionID": "child", "status": "running"}}),
            ),
        ] {
            out.extend(mapper.map(&event));
        }
        out
    }

    /// The call returns, its prompt sent: the child works in the background.
    fn call_returned(mapper: &mut Mapper, id: &str) -> Vec<BackendEvent> {
        mapper.map(&live(
            "session.tool.success",
            json!({"sessionID": "ses_0", "id": id, "metadata": {"sessionID": "child", "status": "running"},
                       "content": [{"type": "text", "text": "The subagent is working in the background (sessionID: child)."}]}),
        ))
    }

    // Thread extras (U4): seed 26754 of the satellite's simulation, before its fix.
    /// A read finds the child running before the call's prompt is stored, so the card is guessed
    /// to be the period going. That period is stopped in a gap and the child runs again for
    /// another call. The next read finds the prompt stored in the stopped period: the card closes
    /// as stopped there, not with the later period's reply.
    #[test]
    fn a_card_a_read_guessed_closes_with_the_period_its_prompt_is_stored_in() {
        let mut m = Mapper::for_root("ses_0", HeldStore::default());
        background_call(&mut m, "first");
        let running = |m: &Mapper| ReadOf {
            active: true,
            pending: false,
            asked: m.card_clock(),
        };
        let read = running(&m);
        assert!(
            m.child_read("child", read, None, &[], true).is_empty(),
            "nothing to close yet"
        );
        let history = [
            PeriodOf {
                start: 1.0,
                ended: Some((ItemStatus::Failed, None)),
                prompts: vec!["msg_a".into()],
                prompt_text: vec![Some("work".into())],
                end: Some(2.0),
            },
            PeriodOf {
                start: 3.0,
                ended: None,
                prompts: vec!["msg_b".into()],
                prompt_text: vec![Some("another call's work".into())],
                end: None,
            },
        ];
        let read = running(&m);
        let closed = m.child_read("child", read, None, &history, true);
        assert!(
            closed.iter().any(|kind| matches!(kind,
                BackendEventKind::Item { key, status: ItemStatus::Failed, .. } if key == "tool:first")),
            "the card closes as its stopped period did: {closed:?}"
        );
    }

    /// Review 8, finding 2: a follow-up to a running child doesn't move work already shown under
    /// the first call's card.
    #[test]
    fn a_live_follow_up_keeps_an_existing_tools_first_call() {
        let mut m = Mapper::for_root("ses_0", HeldStore::default());
        background_call(&mut m, "first");
        m.map(&live(
            "session.tool.input.started",
            json!({"sessionID": "child", "assistantMessageID": "msg_first", "id": "work", "name": "shell"}),
        ));
        let started = m.map(&live(
            "session.tool.called",
            json!({"sessionID": "child", "assistantMessageID": "msg_first", "id": "work", "input": {"command": "cargo test"}}),
        ));
        assert!(
            matches!(&started[0].kind, BackendEventKind::Item { parent: Some(p), .. } if p == "tool:first")
        );
        // OpenCode takes a follow-up while the child still runs this tool.
        background_call(&mut m, "followup");
        let ended = m.map(&live(
            "session.tool.success",
            json!({"sessionID": "child", "assistantMessageID": "msg_first", "id": "work",
                   "content": [{"type": "text", "text": "tests passed"}], "metadata": {"exit": 0}}),
        ));
        assert!(
            matches!(&ended[0].kind, BackendEventKind::Item { parent: Some(p), .. } if p == "tool:first"),
            "an attributed tool moved to a later call: {ended:?}"
        );
    }

    /// Review 8, finding 3: the child's outcome reaches its card after the parent's run ended.
    #[test]
    fn a_childs_outcome_after_its_parent_ended_updates_the_card() {
        let mut m = Mapper::for_root("ses_0", HeldStore::default());
        background_call(&mut m, "first");
        let closed = m.ended(&RunOutcome::Completed);
        assert!(
            closed.is_empty(),
            "the card of a child still working stays open: {closed:?}"
        );
        let ended = m.map(&live(
            "session.execution.failed",
            json!({"sessionID": "child", "error": {"message": "provider failed"}}),
        ));
        assert!(
            ended.iter().any(|e| matches!(&e.kind, BackendEventKind::Item { key, status: ItemStatus::Failed, .. } if key == "tool:first")),
            "the child's outcome was lost: {ended:?}"
        );
    }

    /// Review 8, finding 4: an earlier period's report, delivered after a follow-up started the
    /// next, doesn't close the follow-up's card.
    #[test]
    fn a_late_report_never_closes_a_newer_calls_card() {
        let mut m = Mapper::for_root("ses_0", HeldStore::default());
        let child = |kind: &str, data: Value| {
            let mut data = data;
            data["sessionID"] = json!("child");
            live(kind, data)
        };
        call_named(&mut m, "first");
        m.map(&child("session.inbox.enqueued", json!({"inboxID": "p1"})));
        m.map(&child("session.execution.started", json!({})));
        m.map(&child("session.inbox.delivered", json!({"inboxID": "p1"})));
        call_returned(&mut m, "first");
        let first = m.map(&child("session.execution.succeeded", json!({})));
        assert!(
            first.iter().any(|e| matches!(&e.kind, BackendEventKind::Item { key, status: ItemStatus::Completed, .. } if key == "tool:first")),
            "{first:?}"
        );
        call_named(&mut m, "followup");
        m.map(&child("session.inbox.enqueued", json!({"inboxID": "p2"})));
        m.map(&child("session.execution.started", json!({})));
        m.map(&child("session.inbox.delivered", json!({"inboxID": "p2"})));
        call_returned(&mut m, "followup");
        // OpenCode delivers the first period's report after its end, here after the follow-up.
        let report = m.map(&live(
            "session.inbox.enqueued",
            json!({"sessionID": "ses_0", "item": {"type": "synthetic", "payload": {
                "metadata": {"source": "subagent", "childID": "child", "state": "completed"},
                "text": "<background-result kind=\"subagent\">first result</background-result>"}}}),
        ));
        assert!(
            !report
                .iter()
                .any(|e| matches!(&e.kind, BackendEventKind::Item { key, .. } if key == "tool:followup")),
            "an earlier period's report touched the follow-up's card: {report:?}"
        );
        assert!(
            report.iter().any(|e| matches!(&e.kind, BackendEventKind::Item { key, body: TurnItemBody::Subagent { result: Some(r), .. }, .. }
                if key == "tool:first" && r == "first result")),
            "the report is the first call's result: {report:?}"
        );
        // A report with no period left to give it to changes nothing.
        let stray = m.map(&live(
            "session.inbox.enqueued",
            json!({"sessionID": "ses_0", "item": {"type": "synthetic", "payload": {
                "metadata": {"source": "subagent", "childID": "child", "state": "completed"},
                "text": "<background-result kind=\"subagent\">stray</background-result>"}}}),
        ));
        assert!(stray.is_empty(), "{stray:?}");
    }
}
