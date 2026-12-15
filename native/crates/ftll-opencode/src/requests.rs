//! OpenCode's permission requests and question forms as approval and question items.
//!
//! Pure, like [`crate::mapper`]. A subagent runs in a child session whose `session.created` names
//! its parent. Its requests are reported on its thread's own session, so they show on the thread the
//! user is looking at, labelled with the subagent's name. The thread's session task owns them: the
//! stream reader sends a subagent's requests there ([`route`]), and tells it when a subagent starts
//! or ends work, so its requests outlive the thread's own run and expire when the subagent ends.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::{Mutex, PoisonError};

use ftll_backend::{BackendEvent, BackendEventKind, SessionId};
use ftll_protocol::{
    Answers, ApprovalDecision, ApprovalId, ApprovalKind, ItemStatus, Question, QuestionOption, TurnItemBody,
};
use serde_json::{Value, json};

/// A subagent started working: sent to its thread's session task in place of its own start.
pub const SUBAGENT_STARTED: &str = "ftll.subagent.started";
/// A subagent's execution ended.
pub const SUBAGENT_ENDED: &str = "ftll.subagent.ended";

/// Requests settled during one read-back beyond which the read-back is thrown away and redone.
const SETTLED_LIMIT: usize = 4096;

/// What identifies the request item shown as `key`: a child's key less its session prefix.
pub fn identity(key: &str) -> &str {
    key.rsplit('/').next().unwrap_or(key)
}

/// Requests closed here that a late live event mustn't reopen, the most recent kept.
const CLOSED_KEPT: usize = 4096;

/// Which session each subagent session belongs under, shared by the stream reader and the tasks.
#[derive(Debug, Default)]
pub struct Tree {
    parents: Mutex<HashMap<String, (String, String)>>,
}

impl Tree {
    pub fn register(&self, child: &str, parent: &str, name: &str) {
        self.parents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(child.to_owned(), (parent.to_owned(), name.to_owned()));
    }

    /// The session `session` shows on: itself, or its topmost ancestor.
    pub fn root(&self, session: &str) -> String {
        let parents = self.parents.lock().unwrap_or_else(PoisonError::into_inner);
        let mut current = session.to_owned();
        // Bounded, in case a malformed stream links sessions in a loop.
        for _ in 0..64 {
            match parents.get(&current) {
                Some((parent, _)) => current.clone_from(parent),
                None => break,
            }
        }
        current
    }

    fn is_child(&self, session: &str) -> bool {
        self.parents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(session)
    }
}

/// Every request settled anywhere on the stream, in order, so a thread that adopts a subagent it
/// learned of late doesn't reopen what that subagent's requests became meanwhile.
#[derive(Debug, Default)]
pub struct Settlements {
    log: Mutex<SettlementLog>,
}

#[derive(Debug, Default)]
struct SettlementLog {
    next: u64,
    keys: std::collections::VecDeque<(u64, String)>,
}

/// Settlements remembered; a read-back that outlives more is redone.
const SETTLEMENTS_KEPT: usize = 16_384;

impl Settlements {
    /// Notes `event` if it settles a request.
    pub fn record(&self, event: &Value) {
        let data = event.get("data").unwrap_or(&Value::Null);
        let key = match event.get("type").and_then(Value::as_str) {
            Some("permission.replied") => str_at(data, "requestID").map(|id| format!("approval:{id}")),
            Some("form.replied" | "form.cancelled") => str_at(data, "id").map(|id| format!("question:{id}")),
            _ => None,
        };
        let Some(key) = key else { return };
        let mut log = self.log.lock().unwrap_or_else(PoisonError::into_inner);
        let seq = log.next;
        log.next += 1;
        log.keys.push_back((seq, key));
        while log.keys.len() > SETTLEMENTS_KEPT {
            log.keys.pop_front();
        }
    }

    /// Where the log stands now.
    pub fn mark(&self) -> u64 {
        self.log.lock().unwrap_or_else(PoisonError::into_inner).next
    }

    /// Every request settled since `mark`, or [`Stale`] if some of them are no longer remembered.
    pub fn since(&self, mark: u64) -> Result<HashSet<String>, Stale> {
        let log = self.log.lock().unwrap_or_else(PoisonError::into_inner);
        if log.keys.front().is_some_and(|(seq, _)| *seq > mark) {
            return Err(Stale);
        }
        Ok(log
            .keys
            .iter()
            .filter(|(seq, _)| *seq >= mark)
            .map(|(_, key)| key.clone())
            .collect())
    }
}

/// Where the stream reader delivers an event: a session's own task, and its thread's task for a
/// subagent's requests and comings and goings. Notes subagent sessions as they are created.
pub fn route(tree: &Tree, event: &Value) -> Vec<(SessionId, Value)> {
    let kind = event.get("type").and_then(Value::as_str).unwrap_or_default();
    let data = event.get("data").unwrap_or(&Value::Null);
    let Some(session) =
        str_at(data, "sessionID").or_else(|| data.get("form").and_then(|f| str_at(f, "sessionID")))
    else {
        return Vec::new();
    };
    if kind == "session.created"
        && let Some(parent) = str_at(data, "parentID")
    {
        let name = str_at(data, "agent")
            .or_else(|| str_at(data, "title"))
            .unwrap_or("subagent");
        tree.register(session, parent, name);
    }
    let own = SessionId(session.to_owned());
    if !tree.is_child(session) {
        return vec![(own, event.clone())];
    }
    let root = SessionId(tree.root(session));
    let notice = |kind: &str| json!({ "type": kind, "data": { "sessionID": session } });
    match kind {
        "permission.asked" | "permission.replied" | "form.created" | "form.replied" | "form.cancelled" => {
            vec![(root, event.clone())]
        }
        "session.created" => vec![(own, event.clone()), (root, event.clone())],
        "session.execution.started" => vec![(own, event.clone()), (root, notice(SUBAGENT_STARTED))],
        "session.execution.succeeded" | "session.execution.failed" | "session.execution.interrupted" => {
            vec![(own, event.clone()), (root, notice(SUBAGENT_ENDED))]
        }
        _ => vec![(own, event.clone())],
    }
}

/// One thread's open requests, and what keeps a read-back from contradicting the live stream.
#[derive(Debug, Default)]
pub struct Requests {
    /// Subagent session to its parent and name, for this thread.
    // Ordered, so what comes of them (expiries, say) comes in the same order every time.
    children: BTreeMap<String, (String, String)>,
    /// Open requests by item key, so a reply can report the whole item.
    open: BTreeMap<String, Open>,
    /// A read-back is out.
    reading: bool,
    /// Requests settled since it went out, which its snapshot mustn't reopen.
    settled: HashSet<String>,
    /// Subagent sessions whose work ended since it went out: what its snapshot says they asked,
    /// they no longer wait for.
    ended: HashSet<String>,
    /// Too many settled meanwhile to remember: the read-back is thrown away and redone.
    overflowed: bool,
    /// Counts subagent starts, so a read-back from before one can't retire the watch it set.
    activity: u64,
    /// A subagent may still be working.
    busy: bool,
    /// Subagent sessions working, as their starts and ends came.
    running: HashSet<String>,
    /// Subagent sessions started since the read-back out went out.
    started_reading: HashSet<String>,
    /// Open requests whose work ended without saying whether they went with it: the session's
    /// task checks each.
    unsure: Vec<String>,
    /// A read-back is applying what it found waiting: those requests are known to wait.
    confirming: bool,
    /// The thread's own session, whose task this is: any other asker is a subagent's.
    root_session: Option<String>,
    /// The busy period open in the thread's session, by serial number, the messages it wrote or
    /// took, and the requests its own work asked.
    period: Option<u64>,
    period_messages: BTreeSet<String>,
    period_keys: BTreeSet<String>,
    /// Requests closed here, oldest first: a live ask arriving after its close (its period ended
    /// by a read-back before the stream caught up) is late, not new. Only a read-back reopens one.
    closed: VecDeque<String>,
    /// Closed request to the root tool message that asked it, if any.
    closed_messages: HashMap<String, Option<String>>,
}

#[derive(Debug, Clone)]
struct Open {
    body: TurnItemBody,
    /// The key it is shown under: a child's carry its session (`{child}/approval:…`), as the
    /// transcript keys all of a child's work.
    shown: String,
    /// The session that asked.
    asker: String,
    /// The session it shows on.
    root: SessionId,
    /// The work it was asked in, whose end ends it.
    owner: Owner,
    message: Option<String>,
}

/// The work a request was asked in. OpenCode drops a request asked in a busy period (its
/// `Permission.assert`) when that period ends; one asked outside any (`Permission.ask`) stays until
/// it is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    /// The thread session's busy period with this serial number.
    Period(u64),
    /// The asking subagent's work, going when it asked.
    Subagent,
    /// Not known: when work in its session ends, it is checked rather than expired.
    Unknown,
    /// A tool's request about a message the period going didn't write: late news of a period
    /// that ended, or about work FTLL can't place. It shows only once OpenCode says it still
    /// waits.
    Unplaced,
}

/// What waits on the user under one session, read back from OpenCode after a reconnect.
#[derive(Debug, Default, Clone)]
pub struct Pending {
    /// Each session under the root: its id, its parent's, and the subagent's name.
    pub children: Vec<(String, String, String)>,
    /// `Permission.Request`s, as `permission.asked` carries them.
    pub permissions: Vec<Value>,
    /// `Form.Info`s, as `form.created` carries them.
    pub forms: Vec<Value>,
    /// Whether any session under the root is still working.
    pub busy: bool,
    /// The sessions under the root still working.
    pub working: Vec<String>,
}

/// What was true when a read-back went out.
#[derive(Debug, Clone)]
pub struct Snapshot {
    known: HashSet<String>,
    activity: u64,
    /// Where the stream's [`Settlements`] stood.
    pub settlements: u64,
}

/// A read-back the live stream overtook; read again.
#[derive(Debug, PartialEq, Eq)]
pub struct Stale;

fn str_at<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str()
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}

fn approval_kind(action: &str) -> ApprovalKind {
    match action {
        "shell" | "bash" => ApprovalKind::Command,
        "edit" | "write" | "patch" | "apply_patch" | "multiedit" => ApprovalKind::FileEdit,
        _ => ApprovalKind::Other,
    }
}

/// The patches OpenCode previews an edit with, one per file.
/// The most of a diff kept on an item; past it the diff ends with a note of what was cut.
pub const MAX_DIFF: usize = 512 * 1024;

/// The patches OpenCode previews an edit with, one per file, cut at [`MAX_DIFF`] on a line end.
fn diff(metadata: Option<&Value>) -> Option<String> {
    let patches: Vec<&str> = metadata?
        .get("files")?
        .as_array()?
        .iter()
        .filter_map(|file| str_at(file, "patch"))
        .collect();
    if patches.is_empty() {
        return None;
    }
    let mut diff = patches.join("\n");
    if diff.len() > MAX_DIFF {
        let cut = diff[..diff.floor_char_boundary(MAX_DIFF)]
            .rfind('\n')
            .unwrap_or(0);
        let rest = (diff.len() - cut) / 1024;
        diff.truncate(cut);
        diff.push_str(&format!("\n… {rest} KB more of this diff not shown"));
    }
    Some(diff)
}

/// What a request acts on: its resources, then any other file its edit preview changes, so every
/// file is named even when the diff is cut.
/// FTLL's own thread tool, as OpenCode names it (`<server>_<tool>`). OpenCode asks for an MCP
/// tool with `*` and the call's input in `metadata.input`, so what a call does is its `action`.
pub const FTLL_THREAD: &str = "ftll_thread";

fn targets(data: &Value) -> Vec<String> {
    if str_at(data, "action") == Some(FTLL_THREAD)
        && let Some(action) = data.pointer("/metadata/input/action").and_then(Value::as_str)
    {
        return vec![action.to_owned()];
    }
    let mut targets = strings(data.get("resources"));
    let files = data
        .pointer("/metadata/files")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    for file in files.iter().filter_map(|file| str_at(file, "file")) {
        if !targets.iter().any(|t| t == file) {
            targets.push(file.to_owned());
        }
    }
    targets
}

fn decision(reply: &str) -> Option<ApprovalDecision> {
    match reply {
        "once" => Some(ApprovalDecision::Once),
        "always" => Some(ApprovalDecision::Always),
        "reject" => Some(ApprovalDecision::Reject),
        _ => None,
    }
}

/// A web request that isn't a GET or HEAD: Code Mode's `fetch` asks for it as `webfetch`, though it
/// may change something, so FTLL names it apart and asks for it as it asks for a command.
pub const WEB_SEND: &str = "webfetch_send";

/// A `Permission.Request` as an approval item and its key, as the thread's own agent asked it.
pub fn approval(data: &Value) -> Option<(String, TurnItemBody)> {
    let id = str_at(data, "id")?;
    let method = data.pointer("/metadata/method").and_then(Value::as_str);
    let action = match str_at(data, "action").unwrap_or_default() {
        "webfetch"
            if method.is_some_and(|m| !m.eq_ignore_ascii_case("GET") && !m.eq_ignore_ascii_case("HEAD")) =>
        {
            WEB_SEND
        }
        action => action,
    };
    let body = TurnItemBody::ApprovalRequest {
        approval: ApprovalId(id.to_owned()),
        action: action.to_owned(),
        resources: targets(data),
        decision: None,
        kind: approval_kind(action),
        always: strings(data.get("save")),
        diff: diff(data.get("metadata")),
        reason: str_at(data, "message")
            .map(str::to_owned)
            .or_else(|| (action == WEB_SEND).then(|| format!("{} request", method.unwrap_or_default()))),
        subagent: None,
    };
    Some((format!("approval:{id}"), body))
}

/// A form field as a question, or `None` for a kind FTLL can't show.
fn question(index: usize, field: &Value) -> Option<Question> {
    let multiple = match str_at(field, "type")? {
        "string" => false,
        "multiselect" => true,
        _ => return None,
    };
    if field.get("hidden").and_then(Value::as_bool) == Some(true)
        || field
            .get("when")
            .and_then(Value::as_array)
            .is_some_and(|when| !when.is_empty())
    {
        return None;
    }
    let text = |key: &str| str_at(field, key).map(str::trim).filter(|t| !t.is_empty());
    let options: Vec<QuestionOption> = field
        .get("options")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|option| {
            let value = str_at(option, "value")?.to_owned();
            Some(QuestionOption {
                label: str_at(option, "label").unwrap_or(&value).to_owned(),
                description: str_at(option, "description").map(str::to_owned),
                value,
            })
        })
        .collect();
    let header = text("title").map_or_else(|| format!("Question {}", index + 1), str::to_owned);
    let required = field.get("required").and_then(Value::as_bool) == Some(true)
        || (multiple && field.get("minItems").and_then(Value::as_u64).unwrap_or(0) > 0);
    Some(Question {
        key: str_at(field, "key")?.to_owned(),
        question: text("description").unwrap_or(&header).to_owned(),
        header,
        custom: field.get("custom").and_then(Value::as_bool) == Some(true) || options.is_empty(),
        multiple,
        required,
        options,
    })
}

/// Every field as a question, or none at all when any can't be shown: a form answered in part
/// would be rejected.
fn questions(form: &Value) -> Vec<Question> {
    let fields = form
        .get("fields")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    fields
        .iter()
        .enumerate()
        .map(|(index, field)| question(index, field))
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

fn answers(answer: Option<&Value>) -> Answers {
    let Some(answer) = answer.and_then(Value::as_object) else {
        return Answers::new();
    };
    answer
        .iter()
        .map(|(key, value)| {
            let values = match value {
                Value::Array(list) => list.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
                Value::String(text) => vec![text.clone()],
                other => vec![other.to_string()],
            };
            (key.clone(), values)
        })
        .collect()
}

impl Requests {
    /// Maps one event if it concerns a request or a subagent, and notes subagent sessions. `None`
    /// leaves the event to the rest of the mapper.
    pub fn map(&mut self, kind: &str, data: &Value) -> Option<Vec<BackendEvent>> {
        match kind {
            "session.created" => {
                let (child, parent) = (str_at(data, "sessionID")?, str_at(data, "parentID")?);
                let name = str_at(data, "agent")
                    .or_else(|| str_at(data, "title"))
                    .unwrap_or("subagent");
                self.children
                    .insert(child.to_owned(), (parent.to_owned(), name.to_owned()));
                self.started();
                Some(Vec::new())
            }
            SUBAGENT_STARTED => {
                if let Some(session) = str_at(data, "sessionID") {
                    self.ended.remove(session);
                    self.running.insert(session.to_owned());
                    if self.reading {
                        self.started_reading.insert(session.to_owned());
                    }
                }
                self.started();
                Some(Vec::new())
            }
            SUBAGENT_ENDED => {
                // Whatever the subagent still asked, nobody waits for.
                let session = str_at(data, "sessionID")?;
                if self.reading {
                    self.ended.insert(session.to_owned());
                }
                self.running.remove(session);
                Some(self.work_ended(session, Owner::Subagent))
            }
            "permission.asked" => match approval(data) {
                Some((key, _)) if self.closed_messages.contains_key(&key) => Some(Vec::new()),
                _ => self.asked_permission(data),
            },
            "permission.replied" => {
                let id = str_at(data, "requestID")?;
                let reply = str_at(data, "reply").and_then(decision);
                Some(
                    self.settle(&format!("approval:{id}"), ItemStatus::Completed, |body| {
                        if let TurnItemBody::ApprovalRequest { decision, .. } = body {
                            *decision = reply;
                        }
                    }),
                )
            }
            "form.created" => {
                let form = data.get("form")?;
                match str_at(form, "id") {
                    Some(id) if self.closed_messages.contains_key(&format!("question:{id}")) => {
                        Some(Vec::new())
                    }
                    _ => self.asked_form(form),
                }
            }
            "form.replied" | "form.cancelled" => {
                let id = str_at(data, "id")?;
                let given = (kind == "form.replied").then(|| answers(data.get("answer")));
                Some(
                    self.settle(&format!("question:{id}"), ItemStatus::Completed, |body| {
                        if let TurnItemBody::UserInputRequest { answers: slot, .. } = body {
                            *slot = given;
                        }
                    }),
                )
            }
            _ => None,
        }
    }

    fn started(&mut self) {
        self.activity += 1;
        self.busy = true;
    }

    fn asked_permission(&mut self, data: &Value) -> Option<Vec<BackendEvent>> {
        let asker = str_at(data, "sessionID")?;
        let (session, subagent) = self.root(asker);
        let (key, mut body) = approval(data)?;
        if let TurnItemBody::ApprovalRequest { subagent: slot, .. } = &mut body {
            *slot = subagent;
        }
        // A tool's request is asked in the work running the tool; any other (`Permission.ask`)
        // in none.
        let tool = data.pointer("/source/type").and_then(Value::as_str) == Some("tool");
        let message = data.pointer("/source/messageID").and_then(Value::as_str);
        Some(self.ask(
            asker,
            session,
            key,
            body,
            tool.then_some(message.unwrap_or_default()),
        ))
    }

    fn asked_form(&mut self, form: &Value) -> Option<Vec<BackendEvent>> {
        let id = str_at(form, "id")?;
        let asker = str_at(form, "sessionID")?;
        let (session, subagent) = self.root(asker);
        let body = TurnItemBody::UserInputRequest {
            request: ApprovalId(id.to_owned()),
            title: str_at(form, "title").unwrap_or("Questions").to_owned(),
            questions: questions(form),
            answers: None,
            subagent,
        };
        Some(self.ask(asker, session, format!("question:{id}"), body, None))
    }

    /// The session that asked request `id`, if it waits here.
    pub fn asker(&self, id: &ApprovalId) -> Option<SessionId> {
        ["approval", "question"].iter().find_map(|kind| {
            self.open
                .get(&format!("{kind}:{id}"))
                .map(|open| SessionId(open.asker.clone()))
        })
    }

    /// Whether a reconnect should read this thread back: something shows on it, or a subagent
    /// under it may still be working.
    pub fn watching(&self) -> bool {
        self.busy || !self.open.is_empty()
    }

    /// Starts a read-back: from now until it is applied, settled requests are remembered.
    pub fn begin_read(&mut self, settlements: u64) -> Snapshot {
        self.reading = true;
        self.overflowed = false;
        self.settled.clear();
        self.ended.clear();
        self.started_reading.clear();
        Snapshot {
            known: self.open.keys().cloned().collect(),
            activity: self.activity,
            settlements,
        }
    }

    /// Expires open request `key`: OpenCode no longer has it.
    pub fn expire(&mut self, key: &str) -> Vec<BackendEvent> {
        self.settle(key, ItemStatus::Failed, |_| {})
    }

    /// Forgets open request `key` without a word: it was never shown.
    pub fn forget(&mut self, key: &str) {
        self.open.remove(key);
    }

    /// A read-back went out and came to nothing: stop remembering what settles for it.
    pub fn end_read(&mut self) {
        self.reading = false;
        self.overflowed = false;
        self.settled.clear();
        self.ended.clear();
        self.started_reading.clear();
    }

    /// The busy period of thread session `session` ended: what it asked itself, nobody waits for
    /// (a subagent's requests end with the subagent's own work).
    pub fn period_ended(&mut self, session: &str) -> Vec<BackendEvent> {
        let ended = self.period.take();
        self.period_messages.clear();
        let events = ended.map_or_else(Vec::new, |serial| self.work_ended(session, Owner::Period(serial)));
        self.period_keys.clear();
        events
    }

    /// This task's thread session: any other asker is one of its subagents.
    pub fn set_root(&mut self, root: &str) {
        self.root_session = Some(root.to_owned());
    }

    /// Busy period `serial` opened in the thread's session.
    pub fn period_opened(&mut self, serial: u64) {
        self.period = Some(serial);
        self.period_messages.clear();
        self.period_keys.clear();
    }

    /// The period going wrote or took `message`: what its tools ask about it is its own.
    pub fn period_message(&mut self, message: &str) {
        if self.period.is_some() {
            self.period_messages.insert(message.to_owned());
        }
    }

    /// Answered permissions aren't in stored messages. Match their source
    /// message IDs against the work recovered for a replay, in close order.
    pub fn closed_for(&self, messages: &[Value]) -> Vec<String> {
        let ids: HashSet<_> = messages.iter().filter_map(|m| m["id"].as_str()).collect();
        self.closed
            .iter()
            .filter(|key| {
                self.closed_messages
                    .get(*key)
                    .and_then(Option::as_deref)
                    .is_some_and(|id| ids.contains(id))
            })
            .cloned()
            .collect()
    }

    /// Whether request `key` was asked by no work FTLL knows of, so its end is checked with
    /// OpenCode.
    pub fn unsure(&self, key: &str) -> bool {
        self.open
            .get(key)
            .is_some_and(|open| open.owner == Owner::Unknown)
    }

    /// Whether request `key` was asked by the period going's own work, so it shows in its run.
    pub fn in_period(&self, key: &str) -> bool {
        self.period_keys.contains(key)
    }

    /// Work `owner` in `asker` ended: what it asked goes with it, and what `asker` asked outside
    /// any work known is checked.
    fn work_ended(&mut self, asker: &str, owner: Owner) -> Vec<BackendEvent> {
        let (mut gone, mut unsure) = (Vec::new(), Vec::new());
        for (key, open) in &self.open {
            if open.asker != asker {
                continue;
            }
            if open.owner == owner {
                gone.push(key.clone());
            } else if open.owner == Owner::Unknown && !self.unsure.contains(key) {
                unsure.push(key.clone());
            }
        }
        self.unsure.extend(unsure);
        gone.iter()
            .flat_map(|key| self.settle(key, ItemStatus::Failed, |_| {}))
            .collect()
    }

    /// Open requests to check with OpenCode: their session's work ended, and whether they went
    /// with it isn't known.
    pub fn take_unsure(&mut self) -> Vec<String> {
        let unsure = std::mem::take(&mut self.unsure);
        unsure
            .into_iter()
            .filter(|key| self.open.contains_key(key))
            .collect()
    }

    /// Whether this thread has something to keep track of: a request waiting on the user, or a
    /// subagent working. Its task is kept for as long as it has.
    pub fn obligations(&self) -> bool {
        !self.open.is_empty() || !self.running.is_empty()
    }

    /// Expires every open request: the server they were asked on is gone.
    pub fn expire_all(&mut self) -> Vec<BackendEvent> {
        let keys: Vec<String> = self.open.keys().cloned().collect();
        let events = keys
            .iter()
            .flat_map(|key| self.settle(key, ItemStatus::Failed, |_| {}))
            .collect();
        self.reading = false;
        self.busy = false;
        events
    }

    /// Brings the requests shown on `root` in line with a read-back of what OpenCode says waits
    /// there. Live events may have moved on since it went out: only requests open then (`known`)
    /// can expire, one settled since isn't reopened, and a subagent started since keeps its watch.
    /// `elsewhere` holds what the stream settled meanwhile in sessions this thread didn't know were
    /// its own. When too much settled meanwhile to tell, the read-back is [`Stale`].
    pub fn reconcile(
        &mut self,
        root: &SessionId,
        pending: &Pending,
        snapshot: &Snapshot,
        elsewhere: &HashSet<String>,
    ) -> Result<Vec<BackendEvent>, Stale> {
        self.reading = false;
        let mut settled = std::mem::take(&mut self.settled);
        let ended = std::mem::take(&mut self.ended);
        let asked_by_ended =
            |request: &Value| str_at(request, "sessionID").is_some_and(|s| ended.contains(s));
        settled.extend(elsewhere.iter().cloned());
        if std::mem::take(&mut self.overflowed) {
            return Err(Stale);
        }
        for (child, parent, name) in &pending.children {
            self.children
                .insert(child.clone(), (parent.clone(), name.clone()));
        }
        if pending.busy {
            self.busy = true;
        } else if self.activity == snapshot.activity {
            self.busy = false;
        }
        // Subagents working are as the read-back says, but for any started or ended since it
        // went out.
        let started = std::mem::take(&mut self.started_reading);
        self.running
            .retain(|child| pending.working.contains(child) || started.contains(child));
        self.running.extend(
            pending
                .working
                .iter()
                .filter(|child| !ended.contains(*child))
                .cloned(),
        );
        let mut events = Vec::new();
        let mut waiting = HashSet::new();
        self.confirming = true;
        for permission in &pending.permissions {
            let Some(id) = str_at(permission, "id") else {
                continue;
            };
            let key = format!("approval:{id}");
            if !self.open.contains_key(&key) && !settled.contains(&key) && !asked_by_ended(permission) {
                events.extend(self.asked_permission(permission).unwrap_or_default());
            }
            // One held until OpenCode said it waits: it does.
            events.extend(self.reveal(&key));
            waiting.insert(key);
        }
        for form in &pending.forms {
            let Some(id) = str_at(form, "id") else { continue };
            let key = format!("question:{id}");
            if !self.open.contains_key(&key) && !settled.contains(&key) && !asked_by_ended(form) {
                events.extend(self.asked_form(form).unwrap_or_default());
            }
            waiting.insert(key);
        }
        self.confirming = false;
        let gone: Vec<String> = self
            .open
            .iter()
            .filter(|(key, open)| {
                open.root == *root && snapshot.known.contains(*key) && !waiting.contains(*key)
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in gone {
            events.extend(self.settle(&key, ItemStatus::Failed, |_| {}));
        }
        Ok(events)
    }

    /// Subagent sessions this thread has seen.
    pub fn children(&self) -> impl Iterator<Item = (&String, &(String, String))> {
        self.children.iter()
    }

    /// The session the user sees for `session` (the thread's), and the subagent's name when it is
    /// a child.
    fn root(&self, session: &str) -> (SessionId, Option<String>) {
        let mut current = session;
        let mut name = None;
        // Bounded, in case a malformed stream links sessions in a loop.
        for _ in 0..64 {
            match self.children.get(current) {
                Some((parent, child_name)) => {
                    name.get_or_insert_with(|| child_name.clone());
                    current = parent;
                }
                None => break,
            }
        }
        // A child whose creation went unseen is still a child of this task's thread.
        match &self.root_session {
            Some(root) if current != root => (SessionId(root.clone()), name.or(Some("subagent".into()))),
            _ => (SessionId(current.to_owned()), name),
        }
    }

    /// `tool`: the message of the tool that asked, if a tool did.
    fn ask(
        &mut self,
        asker: &str,
        root: SessionId,
        key: String,
        body: TurnItemBody,
        tool: Option<&str>,
    ) -> Vec<BackendEvent> {
        // The thread's own: the period's only if the message is one the period wrote or took.
        let owner = match (tool, asker == root.0) {
            (None, _) => Owner::Unknown,
            (Some(message), true) => match self.period {
                Some(serial) if self.period_messages.contains(message) => Owner::Period(serial),
                _ if self.confirming => Owner::Unknown,
                _ => Owner::Unplaced,
            },
            // Found by a read-back, it may be of a period whose start the stream hasn't told
            // yet: an earlier period's end then says nothing of it, and OpenCode is asked.
            (Some(_), false) if self.running.contains(asker) && !self.confirming => Owner::Subagent,
            (Some(_), false) => Owner::Unknown,
        };
        if matches!(owner, Owner::Period(_)) {
            self.period_keys.insert(key.clone());
        }
        let shown = if asker == root.0 {
            key.clone()
        } else {
            format!("{asker}/{key}")
        };
        let open = Open {
            body: body.clone(),
            shown: shown.clone(),
            asker: asker.to_owned(),
            root: root.clone(),
            owner,
            message: tool.filter(|_| asker == root.0).map(str::to_owned),
        };
        if self.closed_messages.remove(&key).is_some() {
            self.closed.retain(|closed| *closed != key);
        }
        self.open.insert(key.clone(), open);
        if owner == Owner::Unplaced {
            if !self.unsure.contains(&key) {
                self.unsure.push(key);
            }
            return Vec::new();
        }
        vec![BackendEvent {
            session: root,
            run: None,
            kind: BackendEventKind::Item {
                key: shown,
                status: ItemStatus::Running,
                body,
                parent: None,
            },
        }]
    }

    /// Closes open request `key` as `status`, after `change`. One asked before this stream opened
    /// has nothing to show, but a read-back out now must still not reopen it.
    fn settle(
        &mut self,
        key: &str,
        status: ItemStatus,
        change: impl FnOnce(&mut TurnItemBody),
    ) -> Vec<BackendEvent> {
        if self.reading && self.settled.insert(key.to_owned()) && self.settled.len() > SETTLED_LIMIT {
            self.overflowed = true;
        }
        let Some(Open {
            mut body,
            root,
            owner,
            shown,
            message,
            ..
        }) = self.open.remove(key)
        else {
            return Vec::new();
        };
        if self.closed_messages.insert(key.to_owned(), message).is_none() {
            self.closed.push_back(key.to_owned());
            if self.closed.len() > CLOSED_KEPT
                && let Some(oldest) = self.closed.pop_front()
            {
                self.closed_messages.remove(&oldest);
            }
        }
        if owner == Owner::Unplaced {
            // Never shown: nothing to end.
            return Vec::new();
        }
        change(&mut body);
        vec![BackendEvent {
            session: root,
            run: None,
            kind: BackendEventKind::Item {
                key: shown,
                status,
                body,
                parent: None,
            },
        }]
    }

    /// Request `key`, held until OpenCode said whether it waits, does: it shows, in no run.
    pub fn reveal(&mut self, key: &str) -> Vec<BackendEvent> {
        let Some(open) = self
            .open
            .get_mut(key)
            .filter(|open| open.owner == Owner::Unplaced)
        else {
            return Vec::new();
        };
        open.owner = Owner::Unknown;
        vec![BackendEvent {
            session: open.root.clone(),
            run: None,
            kind: BackendEventKind::Item {
                key: open.shown.clone(),
                status: ItemStatus::Running,
                body: open.body.clone(),
                parent: None,
            },
        }]
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    // FTLL's agent tools: OpenCode's MCP wrapper asks with `*` and the call's input in
    // `metadata.input` (2.4.6), so a thread call's action is what the request is about.
    #[test]
    fn a_thread_tool_call_is_about_its_action() {
        let asked = |input: Value| {
            let (_, body) = approval(&json!({
                "id": "per_1", "sessionID": "s", "action": FTLL_THREAD, "resources": ["*"],
                "save": ["*"], "metadata": { "input": input },
            }))
            .unwrap();
            match body {
                TurnItemBody::ApprovalRequest { resources, .. } => resources,
                _ => unreachable!(),
            }
        };
        assert_eq!(asked(json!({"action": "list"})), ["list"]);
        assert_eq!(asked(json!({"action": "launch", "brief": "go"})), ["launch"]);
        assert_eq!(
            asked(json!({})),
            ["*"],
            "without an action, what it asks stays as asked"
        );
        let (_, other) = approval(&json!({
            "id": "per_2", "sessionID": "s", "action": "probe_touch", "resources": ["*"],
            "metadata": { "input": {"action": "list"} },
        }))
        .unwrap();
        assert!(
            matches!(other, TurnItemBody::ApprovalRequest { resources, .. } if resources == ["*"]),
            "another server's tool is as asked"
        );
    }

    #[test]
    fn a_form_with_a_field_ftll_cannot_show_has_no_questions() {
        let form = json!({"fields": [
            {"key": "q0", "type": "string", "options": []},
            {"key": "q1", "type": "boolean"},
        ]});
        assert!(questions(&form).is_empty());
    }

    #[test]
    fn a_question_without_options_takes_typed_answers() {
        let form = json!({"fields": [{"key": "name", "type": "string", "title": "Name", "required": true}]});
        let [question] = questions(&form).try_into().unwrap();
        assert!(question.custom && question.required && !question.multiple);
        assert_eq!(
            question.question, "Name",
            "the title stands in for a missing description"
        );
    }

    #[test]
    fn a_grandchild_reports_on_the_root_under_its_parent_subagent_name() {
        let mut requests = Requests::default();
        for (child, parent, agent) in [("c1", "root", "general"), ("c2", "c1", "explore")] {
            let created = json!({"sessionID": child, "parentID": parent, "agent": agent});
            assert_eq!(
                requests.map("session.created", &created),
                Some(Vec::new()),
                "a subagent's creation is noted here"
            );
        }
        let (session, name) = requests.root("c2");
        assert_eq!(session, SessionId("root".into()));
        assert_eq!(
            name.as_deref(),
            Some("explore"),
            "the subagent that asked is named"
        );
    }

    #[test]
    fn a_reply_to_a_request_never_seen_maps_to_nothing() {
        let mut requests = Requests::default();
        let replied = json!({"sessionID": "s", "requestID": "per_x", "reply": "once"});
        let mapped = requests.map("permission.replied", &replied);
        assert!(mapped.is_some_and(|events| events.is_empty()));
    }

    /// A tool's request: asked in the work running the tool.
    fn asked(id: &str, session: &str) -> Value {
        json!({
            "id": id, "sessionID": session, "action": "edit", "resources": ["a.txt"], "save": ["*"],
            "source": { "type": "tool", "messageID": "msg_1", "id": "call_1" }
        })
    }

    fn items(events: &[BackendEvent]) -> Vec<(String, String, ItemStatus)> {
        events
            .iter()
            .filter_map(|e| match &e.kind {
                BackendEventKind::Item { key, status, .. } => {
                    Some((e.session.0.clone(), key.clone(), *status))
                }
                _ => None,
            })
            .collect()
    }

    fn root() -> SessionId {
        SessionId("root".into())
    }

    // Review 1, item 6.
    #[test]
    fn a_reconnect_adds_requests_missed_and_expires_ones_gone() {
        let mut requests = Requests::default();
        // One asked on its own: shown at once.
        requests.map(
            "permission.asked",
            &json!({"id": "per_gone", "sessionID": "root", "action": "edit", "resources": ["a.txt"]}),
        );
        let pending = Pending {
            children: vec![("child".into(), "root".into(), "general".into())],
            permissions: vec![asked("per_missed", "child")],
            ..Pending::default()
        };
        let snapshot = requests.begin_read(0);
        let events = requests
            .reconcile(&root(), &pending, &snapshot, &HashSet::new())
            .unwrap();
        assert_eq!(
            items(&events),
            [
                (
                    "root".into(),
                    "child/approval:per_missed".into(),
                    ItemStatus::Running
                ),
                ("root".into(), "approval:per_gone".into(), ItemStatus::Failed),
            ],
            "a child's missed request shows on the root, under the child's key prefix (as the \
             transcript keys its other work); one OpenCode no longer has expires"
        );
        assert!(matches!(
            &events[0].kind,
            BackendEventKind::Item { body: TurnItemBody::ApprovalRequest { subagent: Some(name), .. }, .. } if name == "general"
        ));
        let snapshot = requests.begin_read(0);
        assert!(
            requests
                .reconcile(&root(), &pending, &snapshot, &HashSet::new())
                .unwrap()
                .is_empty(),
            "nothing changes twice"
        );
    }

    // Review 1, item 7.
    #[test]
    fn a_subagent_ending_expires_what_it_asked_and_nothing_else() {
        let mut requests = Requests::default();
        requests.map(
            "session.created",
            &json!({"sessionID": "child", "parentID": "root", "agent": "general"}),
        );
        requests.map(SUBAGENT_STARTED, &json!({"sessionID": "child"}));
        requests.map("permission.asked", &asked("per_child", "child"));
        requests.map("permission.asked", &asked("per_root", "root"));
        let ended = requests.map(SUBAGENT_ENDED, &json!({"sessionID": "child"}));
        assert_eq!(
            items(&ended.expect("a subagent's end is handled here")),
            [(
                "root".into(),
                "child/approval:per_child".into(),
                ItemStatus::Failed
            )]
        );
        assert!(
            requests
                .map("session.execution.succeeded", &json!({"sessionID": "root"}))
                .is_none(),
            "the thread's own run end is the mapper's"
        );
    }

    // Review item 9.
    /// Simulation (seed 6308): a period ended by a read-back expired its ask; the stream then
    /// caught up with the ask and its reply. They are late, and reopen nothing.
    #[test]
    fn a_late_ask_for_a_request_closed_here_reopens_nothing() {
        let mut requests = Requests::default();
        requests.period_opened(1);
        requests.period_message("msg_1");
        requests.map("permission.asked", &asked("per_1", "root"));
        let expired = requests.period_ended("root");
        assert_eq!(
            items(&expired),
            [("root".into(), "approval:per_1".into(), ItemStatus::Failed)]
        );
        let late = requests.map("permission.asked", &asked("per_1", "root"));
        assert_eq!(
            late.map(|events| events.len()),
            Some(0),
            "a late ask is no new card"
        );
        let replied = json!({"requestID": "per_1", "reply": "once"});
        assert_eq!(
            requests.map("permission.replied", &replied).map(|e| e.len()),
            Some(0)
        );
        assert!(requests.asker(&ApprovalId("per_1".into())).is_none());
    }

    #[test]
    fn a_huge_diff_is_cut_on_a_line_with_a_note_and_every_file_stays_named() {
        let big = format!("--- a.rs\n+++ a.rs\n{}", "+line\n".repeat(200_000));
        let data = json!({"metadata": {"files": [
            {"file": "a.rs", "patch": big},
            {"file": "b.rs", "patch": "--- b.rs\n+++ b.rs\n+x\n"},
        ]}, "resources": ["a.rs"]});
        let cut = diff(data.get("metadata")).unwrap();
        assert!(cut.len() <= MAX_DIFF + 64);
        assert!(cut.ends_with("KB more of this diff not shown"));
        assert!(cut.lines().rev().nth(1).unwrap() == "+line", "cut at a line end");
        assert_eq!(targets(&data), ["a.rs", "b.rs"]);
    }

    // Review 1, item 6: live events move on while OpenCode is read back.
    #[test]
    fn a_read_back_never_expires_a_request_asked_since_nor_reopens_one_answered_since() {
        let mut requests = Requests::default();
        let snapshot = requests.begin_read(0);
        requests.map("permission.asked", &asked("per_new", "root"));
        requests.map("permission.asked", &asked("per_done", "root"));
        requests.map(
            "permission.replied",
            &json!({"requestID": "per_done", "reply": "once"}),
        );
        let pending = Pending {
            permissions: vec![asked("per_done", "root")],
            ..Pending::default()
        };
        let events = requests
            .reconcile(&root(), &pending, &snapshot, &HashSet::new())
            .unwrap();
        assert!(events.is_empty(), "got {events:?}");
    }

    // Review 2: a reply to a request never seen, then a read-back from before it.
    #[test]
    fn a_reply_never_seen_keeps_a_read_back_from_before_it_from_reopening_it() {
        let mut requests = Requests::default();
        let snapshot = requests.begin_read(0);
        requests.map(
            "permission.replied",
            &json!({"requestID": "per_missed", "reply": "once"}),
        );
        requests.map("form.replied", &json!({"id": "frm_missed", "answer": {}}));
        let stale = Pending {
            permissions: vec![asked("per_missed", "root")],
            forms: vec![json!({"id": "frm_missed", "sessionID": "root", "title": "Q", "fields": []})],
            ..Pending::default()
        };
        assert!(
            requests
                .reconcile(&root(), &stale, &snapshot, &HashSet::new())
                .unwrap()
                .is_empty()
        );
    }

    // Review 3, item 6: settlements are kept for as long as a read-back is out, never evicted.
    #[test]
    fn a_read_back_overtaken_by_too_many_settlements_is_stale_rather_than_wrong() {
        let mut requests = Requests::default();
        let snapshot = requests.begin_read(0);
        requests.map(
            "permission.replied",
            &json!({"requestID": "per_early", "reply": "once"}),
        );
        for n in 0..=SETTLED_LIMIT {
            requests.map(
                "permission.replied",
                &json!({"requestID": format!("per_{n}"), "reply": "once"}),
            );
        }
        let pending = Pending {
            permissions: vec![asked("per_early", "root")],
            ..Pending::default()
        };
        assert_eq!(
            requests.reconcile(&root(), &pending, &snapshot, &HashSet::new()),
            Err(Stale)
        );
        let again = requests.begin_read(0);
        assert!(
            requests
                .reconcile(&root(), &Pending::default(), &again, &HashSet::new())
                .unwrap()
                .is_empty(),
            "a fresh read-back applies"
        );
    }

    // Review 2 and review 3, item 5: a subagent with nothing showing keeps its thread watched.
    /// A read-back taken while a subagent still asked, applied after the stream said the subagent
    /// ended: what it asked is gone, and doesn't open.
    #[test]
    fn a_read_back_never_opens_what_a_subagent_that_ended_since_asked() {
        let mut requests = Requests::default();
        requests.map(
            "session.created",
            &json!({"sessionID": "child", "parentID": "root", "agent": "general"}),
        );
        let snapshot = requests.begin_read(0);
        requests.map(SUBAGENT_ENDED, &json!({"sessionID": "child"}));
        let pending = Pending {
            children: vec![("child".into(), "root".into(), "general".into())],
            permissions: vec![asked("per_child", "child")],
            ..Pending::default()
        };
        let events = requests
            .reconcile(&root(), &pending, &snapshot, &HashSet::new())
            .unwrap();
        assert!(events.is_empty(), "{events:?}");
        assert!(requests.asker(&ApprovalId("per_child".into())).is_none());
    }

    /// Simulation (seed 1128): a read-back that found a subagent working, applied after the stream
    /// said it ended, doesn't keep its thread's task waiting for it.
    #[test]
    fn a_subagent_that_ended_during_a_read_back_is_no_longer_working() {
        let mut requests = Requests::default();
        requests.map(
            "session.created",
            &json!({"sessionID": "child", "parentID": "root", "agent": "general"}),
        );
        requests.map(SUBAGENT_STARTED, &json!({"sessionID": "child"}));
        assert!(requests.obligations(), "a subagent works");
        let snapshot = requests.begin_read(0);
        requests.map(SUBAGENT_ENDED, &json!({"sessionID": "child"}));
        let pending = Pending {
            children: vec![("child".into(), "root".into(), "general".into())],
            busy: true,
            working: vec!["child".into()],
            ..Pending::default()
        };
        requests
            .reconcile(&root(), &pending, &snapshot, &HashSet::new())
            .unwrap();
        assert!(!requests.obligations(), "it ended after the read went out");
    }

    #[test]
    fn a_read_back_from_before_a_subagent_started_keeps_its_watch() {
        let mut requests = Requests::default();
        requests.map(
            "session.created",
            &json!({"sessionID": "child", "parentID": "root", "agent": "general"}),
        );
        assert!(requests.watching(), "a subagent started");
        let snapshot = requests.begin_read(0);
        requests.map(SUBAGENT_STARTED, &json!({"sessionID": "child"}));
        requests
            .reconcile(&root(), &Pending::default(), &snapshot, &HashSet::new())
            .unwrap();
        assert!(
            requests.watching(),
            "it resumed after the idle read-back went out"
        );
        let snapshot = requests.begin_read(0);
        requests
            .reconcile(&root(), &Pending::default(), &snapshot, &HashSet::new())
            .unwrap();
        assert!(
            !requests.watching(),
            "a read-back after its last start retires the watch"
        );
    }

    #[test]
    fn the_stream_reader_sends_a_subagents_requests_and_comings_and_goings_to_its_thread() {
        let tree = Tree::default();
        let created = json!({"type": "session.created", "data": {"sessionID": "child", "parentID": "root", "agent": "general"}});
        let targets = |event: &Value| -> Vec<String> {
            route(&tree, event)
                .into_iter()
                .map(|(session, _)| session.0)
                .collect()
        };
        assert_eq!(targets(&created), ["child", "root"]);
        let grandchild =
            json!({"type": "session.created", "data": {"sessionID": "grand", "parentID": "child"}});
        assert_eq!(targets(&grandchild), ["grand", "root"]);
        let request = json!({"type": "permission.asked", "data": asked("per_1", "grand")});
        assert_eq!(targets(&request), ["root"]);
        let form = json!({"type": "form.created", "data": {"form": {"id": "frm_1", "sessionID": "grand"}}});
        assert_eq!(
            targets(&form),
            ["root"],
            "a form names its session inside the form"
        );
        let ended = json!({"type": "session.execution.succeeded", "data": {"sessionID": "grand"}});
        let routed = route(&tree, &ended);
        assert_eq!(routed[1].1["type"], SUBAGENT_ENDED);
        let text = json!({"type": "session.text.delta", "data": {"sessionID": "grand"}});
        assert_eq!(targets(&text), ["grand"]);
        let own = json!({"type": "permission.asked", "data": asked("per_2", "root")});
        assert_eq!(targets(&own), ["root"]);
    }

    // Review 4, item 6: a subagent learned of during a read-back keeps what its requests became.
    #[test]
    fn a_subagent_adopted_during_a_read_back_keeps_its_settled_requests_settled() {
        let tree = Tree::default();
        let settlements = Settlements::default();
        let mut requests = Requests::default();
        let snapshot = requests.begin_read(settlements.mark());
        let reply = json!({"type": "permission.replied", "data": {"sessionID": "child", "requestID": "early", "reply": "once"}});
        settlements.record(&reply);
        let routed: Vec<SessionId> = route(&tree, &reply).into_iter().map(|(id, _)| id).collect();
        assert_eq!(
            routed,
            [SessionId("child".into())],
            "the root doesn't know it yet"
        );
        let pending = Pending {
            children: vec![("child".into(), "root".into(), "general".into())],
            permissions: vec![asked("early", "child")],
            ..Pending::default()
        };
        let elsewhere = settlements.since(snapshot.settlements).unwrap();
        let events = requests
            .reconcile(&root(), &pending, &snapshot, &elsewhere)
            .unwrap();
        assert!(events.is_empty(), "nothing reopened: {events:?}");
    }

    #[test]
    fn a_read_back_older_than_the_settlements_kept_is_stale() {
        let settlements = Settlements::default();
        let mark = settlements.mark();
        for n in 0..=SETTLEMENTS_KEPT {
            settlements.record(&json!({"type": "form.cancelled", "data": {"id": format!("frm_{n}")}}));
        }
        assert_eq!(settlements.since(mark), Err(Stale));
        assert!(settlements.since(settlements.mark()).unwrap().is_empty());
    }

    // Review 4, item 7.
    #[test]
    fn expiring_everything_settles_every_open_request_as_failed() {
        let mut requests = Requests::default();
        requests.map(
            "session.created",
            &json!({"sessionID": "child", "parentID": "root", "agent": "general"}),
        );
        requests.map("permission.asked", &asked("per_child", "child"));
        let events = requests.expire_all();
        assert_eq!(events.len(), 1);
        assert!(matches!(
            &events[0].kind,
            BackendEventKind::Item {
                status: ItemStatus::Failed,
                ..
            }
        ));
        assert!(!requests.watching(), "nothing left to read back");
    }

    // Review 4: Code Mode's fetch asks as `webfetch` whatever its method.
    #[test]
    fn a_web_request_that_may_change_something_is_named_apart() {
        let asked = |method: &str| {
            let data = json!({"id": "per_f", "sessionID": "root", "action": "webfetch",
                "resources": ["https://api.example.com/x"], "metadata": {"method": method, "url": "https://api.example.com/x"}});
            match approval(&data).unwrap().1 {
                TurnItemBody::ApprovalRequest { action, reason, .. } => (action, reason),
                _ => unreachable!(),
            }
        };
        assert_eq!(
            asked("POST"),
            (WEB_SEND.to_owned(), Some("POST request".to_owned()))
        );
        assert_eq!(asked("delete").0, WEB_SEND);
        assert_eq!(asked("GET").0, "webfetch");
        assert_eq!(asked("HEAD").0, "webfetch");
    }
}
