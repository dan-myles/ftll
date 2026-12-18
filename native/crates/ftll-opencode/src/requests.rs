//! OpenCode's permission requests and question forms as approval and question items.
//!
//! Pure, like [`crate::mapper`]. A subagent runs in a child session whose `session.created` names
//! its parent. Its requests are reported on its thread's own session, so they show on the thread the
//! user is looking at, labelled with the subagent's name.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::{Mutex, PoisonError};

use ftll_backend::{BackendEvent, BackendEventKind, SessionId};
use ftll_protocol::{
    Answers, ApprovalDecision, ApprovalId, ApprovalKind, ItemStatus, Question, QuestionOption, TurnItemBody,
};
use serde_json::Value;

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
