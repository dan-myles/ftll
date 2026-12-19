//! The decision queue (`docs/COMMANDER.md` §3.8): everything waiting on the user, from every
//! thread on every machine, folded into one ordered list and served on `subscribe_queue`.
//!
//! **Sources.** Read when a snapshot is made, never copied, so the queue can't disagree with them:
//! 1. swarm notices at `attention` or `urgent` ([`crate::hub::outbox`], `queue_notices`),
//! 2. approval requests and 3. the harness's questions, from the mirrors: the threads waiting on
//!    the user are kept in [`Waiting`], an index folded from each mirrored batch (O(batch)), so a
//!    snapshot reads only their pending items;
//! 3. `ask_user` questions (`questions`),
//! 4. alerts: an account every machine says needs signing in again (BYOK, K1), a swarm's breaker
//!    tripped (`hubs.alert`), a machine offline with commands waiting
//!    for it (`outbox`), config that didn't apply on a machine (`config_machines.error`).
//!
//! **Answers.** `queue.answer` claims the entry in `queue_answers` under the core's lock, in the
//! transaction that does what the answer does locally (a notice's inbox event, an `ask_user`
//! answer, a breaker reset). The first claim wins on every device: the same answer again is
//! accepted and does nothing, another is refused. An answer a machine takes (an approval, the
//! harness's question) is claimed `sending` with the command it routes, and the driver ([`run`])
//! sends it under `queue/<entry>/<attempt>` with `when_online` delivery until the machine answers;
//! a commander restart sends it again under the same id, which the outbox and the satellite's
//! receipts turn into one delivery. A machine's refusal (the request expired) marks it `failed`,
//! and the entry, if still waiting, shows again with why.
//!
//! **Attention.** The policy (`attention.*` settings, [`Policy`]) and do-not-disturb decide
//! whether each entry notifies now ([`Entry::notify`]) and whether notifications are held
//! ([`Queue::held`]); the queue itself is never held. Presence (`queue.seen`) and
//! do-not-disturb's end make the catch-up brief, kept until dismissed.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use ftll_link::{IncomingRequest, Link, Payload};
use ftll_protocol::hub::outbox::{Held, Level, Mode, Notice, NoticeId, Policy};
use ftll_protocol::placement::Delivery;
use ftll_protocol::queue::{self, Answer, Brief, Digest, Entry, Kind, Line, Queue};
use ftll_protocol::{
    ApprovalDecision, ApprovalId, Command, ErrorCode, EventRecord, ItemStatus, LogId, MachineId, Millis,
    Notification, ProjectId, Reply, RequestId, RpcError, StreamItem, ThreadId, ThreadStatus, TurnItem,
    TurnItemBody,
};
use ftll_store::Subject;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use tokio::task::AbortHandle;

use crate::core::Core;
use crate::server::{Commander, router};

/// The queue's tables, migrated after the commander's own. A step on main never changes.
pub const QUEUE: Subject = Subject {
    name: "queue",
    steps: &[
        // 1: swarm notices (the Outbox), by project and dedupe key; the answers given in the
        // queue, each entry's first claim, with what it routes to a machine and how that went;
        // and the queue's own state (do-not-disturb, presence, the catch-up brief).
        "
    CREATE TABLE queue_notices (
        id TEXT PRIMARY KEY,
        project TEXT NOT NULL,
        thread TEXT NOT NULL,
        level TEXT NOT NULL,
        dedupe TEXT NOT NULL,
        at INTEGER NOT NULL,
        answered INTEGER NOT NULL DEFAULT 0,
        json TEXT NOT NULL
    );
    CREATE INDEX queue_notices_open ON queue_notices (answered, level, at);
    CREATE INDEX queue_notices_dedupe ON queue_notices (project, dedupe, at);
    CREATE INDEX queue_notices_by_time ON queue_notices (at);
    CREATE TABLE queue_answers (
        entry TEXT PRIMARY KEY,
        title TEXT NOT NULL,
        answer TEXT NOT NULL,
        attempt INTEGER NOT NULL DEFAULT 0,
        state TEXT NOT NULL,
        route TEXT,
        error TEXT,
        at INTEGER NOT NULL,
        done_at INTEGER
    );
    CREATE INDEX queue_answers_open ON queue_answers (state);
    CREATE INDEX queue_answers_by_time ON queue_answers (at);
    CREATE TABLE queue_state (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    ",
    ],
    legacy: &[],
};

/// How long a finished answer is kept, so a repeat is told it was answered.
pub const KEEP: Millis = 7 * 24 * 60 * 60 * 1000;
/// The longest do-not-disturb.
pub const MAX_PAUSE: Millis = 7 * 24 * 60 * 60 * 1000;
/// The most unanswered notices a project may hold; more are refused.
pub const MAX_OPEN_NOTICES: i64 = 500;
/// How long a machine is offline with work waiting before the queue says so.
pub const OFFLINE_GRACE: Millis = 60_000;
/// The most bytes of an approval's diff an entry carries.
pub const MAX_ITEM_DIFF: usize = 32 * 1024;
/// In active mode, updates are gathered this long.
const ACTIVE_DIGEST: Millis = 60_000;
/// How long the driver leaves an answer that didn't go before trying again.
const BACKOFF: Duration = Duration::from_secs(5);
/// How often subscribers read the queue again with no signal, for what moves silently.
const RECHECK: Duration = Duration::from_secs(15);

// The waiting index

/// The threads waiting on the user (an approval or a question), by mirror, folded from each
/// mirrored batch. Rebuilt from the mirrors when the commander opens.
#[derive(Debug, Default)]
pub struct Waiting(BTreeMap<ThreadId, LogId>);

impl Waiting {
    pub(crate) fn insert(&mut self, thread: ThreadId, log: LogId) {
        self.0.insert(thread, log);
    }

    /// Indexes `log`'s mirror from scratch: once per mirror, when the commander opens or a
    /// mirror starts over.
    pub fn index(&mut self, log: &LogId, store: &ftll_store::Store) -> crate::Result<()> {
        self.0.retain(|_, held| held != log);
        let mut statement = store.conn().prepare(
            "SELECT id FROM threads WHERE json_extract(json, '$.status') IN ('needs_approval', 'needs_input')",
        )?;
        let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
        for id in rows {
            self.0.insert(ThreadId(id?), log.clone());
        }
        Ok(())
    }

    /// Folds `records`, newly mirrored from `log`. Returns whether the queue may look different.
    pub fn observe(&mut self, log: &LogId, records: &[EventRecord]) -> bool {
        let mut touched = false;
        for record in records {
            match &record.event {
                ftll_protocol::Event::ThreadStatusChanged {
                    thread,
                    status,
                    activity: None,
                } => {
                    touched = true;
                    if matches!(status, ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput) {
                        self.0.insert(thread.clone(), log.clone());
                    } else {
                        self.0.remove(thread);
                    }
                }
                ftll_protocol::Event::ThreadDeleted { thread } => {
                    touched |= self.0.remove(thread).is_some();
                }
                ftll_protocol::Event::ItemUpserted { item } => {
                    touched |= matches!(
                        item.body,
                        TurnItemBody::ApprovalRequest { .. } | TurnItemBody::UserInputRequest { .. }
                    );
                }
                ftll_protocol::Event::RunFinished { thread, .. } => {
                    touched |= self.0.contains_key(thread);
                }
                _ => {}
            }
        }
        touched
    }

    pub fn threads(&self) -> impl Iterator<Item = (&ThreadId, &LogId)> {
        self.0.iter()
    }
}

// State

mod decision;

mod key {
    pub const DND_UNTIL: &str = "dnd_until";
    pub const DND_FROM: &str = "dnd_from";
    pub const LAST_SEEN: &str = "last_seen";
    pub const BRIEF: &str = "brief";
}

fn state<T: serde::de::DeserializeOwned>(
    conn: &rusqlite::Connection,
    name: &str,
) -> crate::Result<Option<T>> {
    let text: Option<String> = conn
        .query_row("SELECT value FROM queue_state WHERE key = ?1", [name], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(text.and_then(|text| serde_json::from_str(&text).ok()))
}

fn set_state(tx: &rusqlite::Connection, name: &str, value: Option<&impl Serialize>) -> crate::Result<()> {
    match value {
        Some(value) => {
            tx.execute(
                "INSERT INTO queue_state (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![name, serde_json::to_string(value)?],
            )?;
        }
        None => {
            tx.execute("DELETE FROM queue_state WHERE key = ?1", [name])?;
        }
    }
    Ok(())
}

/// The attention policy the commander's settings set now.
pub fn policy(core: &Core) -> crate::Result<Policy> {
    Ok(Policy::resolve(&crate::settings::store::load(core.conn())?))
}

/// Do-not-disturb, while it lasts.
fn dnd_until(core: &Core, now: Millis) -> crate::Result<Option<Millis>> {
    Ok(state::<Millis>(core.conn(), key::DND_UNTIL)?.filter(|until| *until > now))
}

/// Why notifications are held at `now`, and when that next changes.
pub fn held(policy: &Policy, dnd: Option<Millis>, now: Millis) -> (Option<Held>, Option<Millis>) {
    if let Some(until) = dnd.filter(|until| *until > now) {
        return (Some(Held::Dnd { until }), Some(until));
    }
    let Some(quiet) = policy.quiet else {
        return (None, None);
    };
    let zone = if policy.timezone.is_empty() {
        jiff::tz::TimeZone::system()
    } else {
        jiff::tz::TimeZone::get(&policy.timezone).unwrap_or_else(|_| jiff::tz::TimeZone::system())
    };
    let Ok(at) = jiff::Timestamp::from_millisecond(now) else {
        return (None, None);
    };
    let local = at.to_zoned(zone);
    let minute = u16::try_from(local.hour()).unwrap_or(0) * 60 + u16::try_from(local.minute()).unwrap_or(0);
    let into_minute = Millis::from(local.second()) * 1000 + Millis::from(local.millisecond());
    let to = |target: u16| {
        let minutes = (i64::from(target) - i64::from(minute)).rem_euclid(24 * 60);
        let minutes = if minutes == 0 { 24 * 60 } else { minutes };
        now + minutes * 60_000 - into_minute
    };
    if quiet.contains(minute) {
        let until = to(quiet.to);
        (Some(Held::Quiet { until }), Some(until))
    } else {
        (None, Some(to(quiet.from)))
    }
}

// The fold

pub(crate) fn bare(key: String, kind: Kind, at: Millis, title: String) -> Entry {
    Entry {
        key,
        kind,
        urgent: false,
        at,
        title,
        detail: String::new(),
        project: None,
        thread: None,
        machine: None,
        swarm: false,
        options: Vec::new(),
        recommended: None,
        other: false,
        in_thread: false,
        decision_card: None,
        push_hooks: None,
        secret_name: None,
        approval: None,
        notify: false,
        failed: None,
        item: None,
    }
}

/// An entry's claim, as `queue_answers` holds it.
#[derive(Debug, Clone, PartialEq)]
struct Claim {
    answer: Answer,
    attempt: u32,
    state: String,
    error: Option<String>,
}

fn claim(conn: &rusqlite::Connection, entry: &str) -> crate::Result<Option<Claim>> {
    let row: Option<(String, i64, String, Option<String>)> = conn
        .query_row(
            "SELECT answer, attempt, state, error FROM queue_answers WHERE entry = ?1",
            [entry],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    Ok(match row {
        Some((answer, attempt, state, error)) => Some(Claim {
            answer: serde_json::from_str(&answer)?,
            attempt: u32::try_from(attempt).unwrap_or_default(),
            state,
            error,
        }),
        None => None,
    })
}

fn approval_options(always: bool) -> Vec<String> {
    let mut options = vec!["Allow once".to_owned()];
    if always {
        options.push("Always allow".to_owned());
    }
    options.push("Deny".to_owned());
    options
}

/// A waiting approval or harness question as an entry.
fn item_entry(item: &TurnItem, machine: &MachineId, project: &ProjectId, swarm: bool) -> Option<Entry> {
    let at = item.started_at.unwrap_or_default();
    let mut entry = match &item.body {
        TurnItemBody::ApprovalRequest {
            approval,
            action,
            resources,
            always,
            reason,
            kind,
            ..
        } => {
            let title = approval_title(*kind, action, resources);
            let mut entry = bare(
                format!("approval:{}:{approval}", item.thread),
                Kind::Approval,
                at,
                title,
            );
            entry.detail = reason.clone().unwrap_or_else(|| resources.join("\n"));
            entry.options = approval_options(!always.is_empty());
            entry.approval = Some(approval.clone());
            entry
        }
        TurnItemBody::UserInputRequest {
            request,
            title,
            questions,
            ..
        } => {
            let one = (questions.len() == 1 && !questions[0].multiple).then(|| &questions[0]);
            let ask = match (one, questions.first()) {
                (Some(q), _) => q.question.clone(),
                (None, Some(q)) if questions.len() > 1 => {
                    format!("{} ({} questions)", q.question, questions.len())
                }
                (None, Some(q)) => q.question.clone(),
                (None, None) => title.clone(),
            };
            let mut entry = bare(
                format!("input:{}:{request}", item.thread),
                Kind::Question,
                at,
                ask,
            );
            if let Some(q) = one {
                entry.options = q.options.iter().map(|o| o.label.clone()).collect();
                entry.other = q.custom;
                entry.detail = q.header.clone();
            }
            entry.approval = Some(request.clone());
            entry
        }
        _ => return None,
    };
    // Bounded: a diff past [`MAX_ITEM_DIFF`] is left to the thread's own card.
    let mut carried = item.clone();
    if let TurnItemBody::ApprovalRequest { diff, .. } = &mut carried.body
        && diff.as_ref().is_some_and(|d| d.len() > MAX_ITEM_DIFF)
    {
        *diff = None;
    }
    entry.item = Some(Box::new(carried));
    entry.thread = Some(item.thread.clone());
    entry.machine = Some(machine.clone());
    entry.project = Some(project.clone());
    entry.swarm = swarm;
    Some(entry)
}

/// Every entry waiting now, unordered, and the next time an alert's grace runs out.
fn entries(core: &Core, now: Millis) -> crate::Result<(Vec<Entry>, Option<Millis>)> {
    let conn = core.conn();
    let mut found = Vec::new();
    let mut next = None;
    // 1. Swarm notices at attention or urgent.
    {
        let mut statement = conn.prepare(
            "SELECT json FROM queue_notices WHERE answered = 0 AND level IN ('attention', 'urgent')
              ORDER BY at LIMIT ?1",
        )?;
        let rows = statement.query_map([queue::MAX_ENTRIES as i64 * 2], |r| r.get::<_, String>(0))?;
        for json in rows {
            let notice: Notice = serde_json::from_str(&json?)?;
            found.push(notice_entry(&notice));
        }
    }
    // 2 and 3. Approvals and the harness's questions, from the threads waiting on the user.
    for (thread, log) in core.waiting.threads() {
        let Some(mirror) = core.mirrors.get(log) else {
            continue;
        };
        let store = mirror.store()?;
        let Some(held) = store.thread(thread)? else {
            continue;
        };
        let swarm = crate::hub::pm_project(conn, thread)?.is_some();
        for item in store.pending_requests(thread)? {
            if let Some(entry) = item_entry(&item, &mirror.machine, &held.project, swarm) {
                found.push(entry);
            }
        }
    }
    // 3. `ask_user`.
    for question in crate::tools::ask::waiting(core)? {
        let mut entry = bare(
            format!("ask:{}", question.id),
            Kind::Question,
            question.asked_at,
            question.text.clone(),
        );
        entry.swarm = crate::hub::pm_project(conn, &question.thread)?.is_some();
        entry.options = question.options.clone();
        entry.decision_card = question.decision_card;
        entry.other = question.push_hooks.is_none() && question.secret_name.is_none();
        entry.secret_name = question.secret_name;
        entry.push_hooks = question.push_hooks.map(|hooks| *hooks);
        entry.thread = Some(question.thread);
        entry.machine = Some(question.machine);
        entry.project = Some(question.project);
        found.push(entry);
    }
    // 4. Alerts. A swarm stopped by its breaker:
    for row in crate::hub::rows(conn)? {
        let Some(alert) = row.alert.filter(|a| row.enabled && a.kind.stops()) else {
            continue;
        };
        if alert.until.is_some_and(|until| until <= now) {
            continue;
        }
        let mut entry = bare(
            format!("alert:breaker:{}:{}", row.project, alert.at),
            Kind::Alert,
            alert.at,
            "Stopped".to_owned(),
        );
        entry.urgent = true;
        entry.detail = alert.message.clone();
        entry.options = vec![RESUME.to_owned()];
        entry.recommended = Some(0);
        entry.swarm = true;
        entry.thread = row.pm.clone();
        entry.project = Some(row.project.clone());
        found.push(entry);
    }
    // a machine offline with commands waiting for it:
    {
        let mut statement = conn.prepare(
            "SELECT machine, count(*), min(queued_at) FROM outbox WHERE state = 'queued' GROUP BY machine",
        )?;
        let rows = statement.query_map([], |r| {
            Ok((MachineId(r.get(0)?), r.get::<_, i64>(1)?, r.get::<_, Millis>(2)?))
        })?;
        for row in rows {
            let (machine, waiting, since) = row?;
            let Some(known) = core.registry.get(&machine) else {
                continue;
            };
            if known.status == ftll_protocol::machine::MachineStatus::Online {
                continue;
            }
            let at = known.last_seen.max(since);
            if at + OFFLINE_GRACE > now {
                next = Some(next.map_or(at + OFFLINE_GRACE, |n: Millis| n.min(at + OFFLINE_GRACE)));
                continue;
            }
            let things = if waiting == 1 { "message" } else { "messages" };
            let mut entry = bare(
                format!("alert:offline:{machine}:{}", known.last_seen),
                Kind::Alert,
                at,
                format!("Offline, {waiting} {things} waiting"),
            );
            entry.detail = "They go once it is back.".to_owned();
            entry.machine = Some(machine);
            found.push(entry);
        }
    }
    // config that didn't apply:
    {
        let mut statement = conn.prepare(
            "SELECT machine, error, coalesce(error_at, 0) FROM config_machines WHERE error IS NOT NULL",
        )?;
        let rows = statement.query_map([], |r| {
            Ok((
                MachineId(r.get(0)?),
                r.get::<_, String>(1)?,
                r.get::<_, Millis>(2)?,
            ))
        })?;
        for row in rows {
            let (machine, error, at) = row?;
            let mut entry = bare(
                format!("alert:config:{machine}:{at}"),
                Kind::Alert,
                at,
                "Config didn't apply".to_owned(),
            );
            entry.detail = error;
            entry.machine = Some(machine);
            found.push(entry);
        }
    }
    // Artifacts (H5): agents' comments asking the user.
    found.extend(crate::hub::artifact::queue_entries(core)?);
    // BYOK (K1): an account whose login every machine says is broken.
    for alert in crate::credentials::alerts(core)? {
        let mut entry = bare(alert.key, Kind::Alert, alert.at, alert.title);
        entry.detail = format!("{}. Sign in again in Settings, Accounts.", alert.detail);
        found.push(entry);
    }
    // 5. Board: review rounds past their cap and questions no agent was asked.
    found.extend(crate::hub::board::queue::entries(core, queue::MAX_ENTRIES)?);
    // Dreaming (H8): a dream's proposals, for a person to accept.
    found.extend(crate::hub::dream::queue::entries(core)?);
    // Autopilot (AP1)
    found.extend(crate::autopilot::entries(core)?);
    // The Chief of Staff (C1): the decisions Commander asked for.
    found.extend(crate::chief::decide::entries(conn)?);
    found.extend(crate::chief::choice::entries(conn)?);
    found.extend(crate::feedback::cleanup::entries(conn)?);
    found.extend(crate::chief::idea::entries(conn)?);
    Ok((found, next))
}

/// The breaker alert's one action.
const RESUME: &str = "Resume";

fn notice_entry(notice: &Notice) -> Entry {
    let mut entry = bare(
        format!("notice:{}", notice.id),
        Kind::Notice,
        notice.at,
        notice.title.clone(),
    );
    entry.urgent = notice.level == Level::Urgent;
    entry.detail = notice.body.clone();
    entry.options = notice.options.clone();
    entry.decision_card = notice.decision_card.clone();
    entry.recommended = notice.recommended;
    entry.other = notice.asks();
    entry.swarm = true;
    entry.thread = Some(notice.thread.clone());
    entry.machine = Some(notice.machine.clone());
    entry.project = Some(notice.project.clone());
    entry
}

/// The level an entry notifies at.
fn level(entry: &Entry) -> Level {
    if entry.urgent {
        Level::Urgent
    } else {
        Level::Attention
    }
}

/// The queue as clients see it at `now`, and the next time it changes by the clock alone.
pub fn snapshot(core: &Core, now: Millis) -> crate::Result<(Queue, Option<Millis>)> {
    let policy = policy(core)?;
    let dnd = dnd_until(core, now)?;
    let (held, mut next) = held(&policy, dnd, now);
    let (found, alert_next) = entries(core, now)?;
    if let Some(at) = alert_next {
        next = Some(next.map_or(at, |n| n.min(at)));
    }
    let mut entries = Vec::with_capacity(found.len());
    for mut entry in found {
        match claim(core.conn(), &entry.key)? {
            Some(claim) if claim.state != "failed" => continue,
            Some(claim) => entry.failed = claim.error.or_else(|| Some("It didn't go through.".into())),
            None => {}
        }
        if entry.decision_card.is_none() {
            entry.decision_card = decision::explain(&entry);
        }
        entry.notify = policy.notifies(level(&entry), held);
        entries.push(entry);
    }
    entries.sort_by(queue::order);
    let total = u32::try_from(entries.len()).unwrap_or(u32::MAX);
    entries.truncate(queue::MAX_ENTRIES);
    // Swarm updates, gathered per interval: the last interval that closed.
    let interval = match policy.mode {
        Mode::Active => ACTIVE_DIGEST,
        _ => policy.digest_ms(),
    };
    let bucket = now / interval;
    let close = (bucket + 1) * interval;
    next = Some(next.map_or(close, |n| n.min(close)));
    let digest = if held.is_some() || policy.mode == Mode::Quiet {
        None
    } else {
        digest(core, bucket - 1, interval)?
    };
    let brief = state::<Brief>(core.conn(), key::BRIEF)?;
    Ok((
        Queue {
            one_password_available: false,
            entries,
            total,
            held,
            mode: policy.mode,
            dnd_until: dnd,
            digest,
            brief,
        },
        next,
    ))
}

fn digest(core: &Core, bucket: Millis, interval: Millis) -> crate::Result<Option<Digest>> {
    let (from, to) = (bucket * interval, (bucket + 1) * interval);
    let mut statement = core.conn().prepare(
        "SELECT json FROM queue_notices WHERE level = 'digest' AND at >= ?1 AND at < ?2 ORDER BY at",
    )?;
    let rows = statement.query_map(params![from, to], |r| r.get::<_, String>(0))?;
    let mut count = 0;
    let mut titles = Vec::new();
    for json in rows {
        let notice: Notice = serde_json::from_str(&json?)?;
        count += 1;
        if titles.len() < 3 {
            titles.push(notice.title);
        }
    }
    Ok((count > 0).then(|| Digest {
        id: format!("digest-{to}"),
        count,
        titles,
    }))
}

// Answers

/// What an answer the core took means for the commander around it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answered {
    /// The same answer was given before: nothing more happens.
    Again,
    /// Done here. `question`: an `ask_user` call may be waiting for it.
    Here { question: bool, hub: bool },
    /// Claimed; the driver takes it to its machine.
    Routed,
    /// One of Construct's choices: it is told `words` (empty when dismissed).
    Choice { question: String, words: String },
}

/// What an answer a machine takes routes: its command, under `queue/<entry>/<attempt>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Route {
    pub thread: ThreadId,
    pub command: Command,
}

/// Answers entry `key` with `answer`, under the core's lock. The first answer wins.
pub fn answer(core: &mut Core, key: &str, answer: Answer, now: Millis) -> Result<Answered, RpcError> {
    if key.len() > 512 {
        return Err(RpcError::bad_request("no such entry"));
    }
    if let Answer::Text { text } = &answer
        && (text.trim().is_empty() || text.len() > queue::MAX_ANSWER)
    {
        return Err(RpcError::bad_request(format!(
            "an answer is 1 to {} bytes",
            queue::MAX_ANSWER
        )));
    }
    let answer = match answer {
        Answer::Text { text } => Answer::Text {
            text: text.trim().to_owned(),
        },
        other => other,
    };
    let held = claim(core.conn(), key).map_err(RpcError::internal)?;
    let attempt = match &held {
        Some(claim) if claim.answer == answer && claim.state != "failed" => return Ok(Answered::Again),
        Some(claim) if claim.state != "failed" => {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                format!("already answered: {}", claim.answer.words()),
            ));
        }
        Some(claim) => claim.attempt + 1,
        None => 0,
    };
    let (kind, rest) = key
        .split_once(':')
        .ok_or_else(|| RpcError::bad_request("no such entry"))?;
    match kind {
        "notice" => crate::hub::outbox::answer(core, key, &NoticeId(rest.to_owned()), answer, now),
        // Autopilot (AP1)
        "autopilot" => crate::autopilot::answer(core, key, &answer, now),
        // The Chief of Staff (C1)
        "cleanup" => crate::feedback::cleanup::answer(core, key, &answer, now),
        "idea" => crate::chief::idea::answer(core, key, rest, &answer, now),
        "chief" => crate::chief::decide::answer(core, key, rest, &answer, now),
        "choice" => crate::chief::choice::answer(core, key, rest, &answer, now),
        "ask" => {
            let dismissed = "The user dismissed the question without an answer.".to_owned();
            let text = match &answer {
                Answer::Text { text } => text,
                Answer::Dismiss => &dismissed,
                _ => return Err(RpcError::bad_request("an agent's question takes words")),
            };
            let id = ftll_protocol::tool::QuestionId(rest.to_owned());
            let title = crate::tools::ask::text_of(core, &id)
                .map_err(RpcError::internal)?
                .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "no such question"))?;
            crate::tools::ask::answer(core, &id, text.clone())?;
            record(core, key, &title, &answer, 0, "done", None, now).map_err(RpcError::internal)?;
            Ok(Answered::Here {
                question: true,
                hub: false,
            })
        }
        "approval" | "input" => {
            let (thread, request) = rest
                .split_once(':')
                .ok_or_else(|| RpcError::bad_request("no such entry"))?;
            let (thread, request) = (ThreadId(thread.to_owned()), ApprovalId(request.to_owned()));
            let store = core
                .thread_store(&thread)
                .map_err(RpcError::internal)?
                .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "no such thread"))?;
            let item = store
                .request_item(&thread, &request)
                .map_err(RpcError::internal)?
                .filter(|item| item.status == ItemStatus::Running)
                .ok_or_else(|| {
                    RpcError::new(
                        ErrorCode::Conflict,
                        "it was answered in its thread, or the agent stopped waiting",
                    )
                })?;
            let (title, command) = route(&thread, &item, &answer)?;
            let route = Route { thread, command };
            record(core, key, &title, &answer, attempt, "sending", Some(&route), now)
                .map_err(RpcError::internal)?;
            Ok(Answered::Routed)
        }
        // Artifacts (H5): words reply to the comment, a dismissal resolves it.
        "artifact" => {
            let title = crate::hub::artifact::queue_answer(core, key, rest, &answer, now)?;
            record(core, key, &title, &answer, 0, "done", None, now).map_err(RpcError::internal)?;
            Ok(Answered::Here {
                question: false,
                hub: true,
            })
        }
        "alert" => {
            let title = match rest.split(':').next() {
                Some("breaker") => "The swarm stopped",
                Some("offline") => "A machine is offline with messages waiting",
                // BYOK (K1)
                Some("account") => "An account needs signing in again",
                _ => "Config didn't apply",
            };
            let mut hub = false;
            if let (Some(("breaker", tail)), Answer::Text { text }) = (rest.split_once(':'), &answer) {
                if text != RESUME {
                    return Err(RpcError::bad_request(
                        "this alert's answer is Resume, or dismiss it",
                    ));
                }
                let project = tail.rsplit_once(':').map_or(tail, |(project, _)| project);
                let reset = ftll_protocol::hub::Command::Reset {
                    project: ProjectId(project.to_owned()),
                };
                crate::hub::apply(core, &RequestId(format!("queue/{key}")), reset, now)?;
                hub = true;
            }
            record(core, key, title, &answer, 0, "done", None, now).map_err(RpcError::internal)?;
            Ok(Answered::Here { question: false, hub })
        }
        // Board: carried back to its Board, as the user.
        "board" => {
            let title = crate::hub::board::queue::answer(core, key, rest, &answer)?;
            record(core, key, &title, &answer, 0, "done", None, now).map_err(RpcError::internal)?;
            Ok(Answered::Here {
                question: false,
                hub: true,
            })
        }
        // Dreaming (H8): kept or dismissed as the user.
        "dream" => {
            let title = crate::hub::dream::queue::answer(core, key, rest, &answer, now)?;
            record(core, key, &title, &answer, 0, "done", None, now).map_err(RpcError::internal)?;
            Ok(Answered::Here {
                question: false,
                hub: true,
            })
        }
        _ => Err(RpcError::bad_request("no such entry")),
    }
}

/// The command that answers a machine's `item` with `answer`, and how the record names it.
fn route(thread: &ThreadId, item: &TurnItem, answer: &Answer) -> Result<(String, Command), RpcError> {
    match (&item.body, answer) {
        (
            TurnItemBody::ApprovalRequest {
                approval,
                action,
                always,
                ..
            },
            Answer::Approval { decision },
        ) => {
            if *decision == ApprovalDecision::Always && always.is_empty() {
                return Err(RpcError::bad_request("this request can't be always allowed"));
            }
            let TurnItemBody::ApprovalRequest { resources, .. } = &item.body else {
                unreachable!("matched above")
            };
            Ok((
                resources.first().cloned().unwrap_or_else(|| action.clone()),
                Command::ApprovalRespond {
                    thread: thread.clone(),
                    approval: approval.clone(),
                    decision: *decision,
                },
            ))
        }
        (TurnItemBody::ApprovalRequest { .. }, _) => {
            Err(RpcError::bad_request("an approval takes allow or deny"))
        }
        (
            TurnItemBody::UserInputRequest {
                request,
                questions,
                title,
                ..
            },
            answer,
        ) => {
            let answers = match answer {
                Answer::Dismiss => None,
                Answer::Text { text } => {
                    let [question] = questions.as_slice() else {
                        return Err(RpcError::bad_request(
                            "this one has several questions: answer each",
                        ));
                    };
                    if question.multiple {
                        return Err(RpcError::bad_request("this one takes several picks: answer each"));
                    }
                    let value = match question
                        .options
                        .iter()
                        .find(|o| o.label == *text || o.value == *text)
                    {
                        Some(option) => option.value.clone(),
                        None if question.custom => text.clone(),
                        None => return Err(RpcError::bad_request("pick one of its options")),
                    };
                    Some(BTreeMap::from([(question.key.clone(), vec![value])]))
                }
                Answer::Answers { answers } => {
                    if answers.keys().any(|key| !questions.iter().any(|q| q.key == *key)) {
                        return Err(RpcError::bad_request(
                            "those answers name questions it didn't ask",
                        ));
                    }
                    Some(answers.clone())
                }
                Answer::Approval { .. } => return Err(RpcError::bad_request("a question takes words")),
            };
            let named = questions
                .first()
                .map_or_else(|| title.clone(), |q| q.question.clone());
            Ok((
                named,
                Command::QuestionRespond {
                    thread: thread.clone(),
                    request: request.clone(),
                    answers,
                    files: Default::default(),
                },
            ))
        }
        _ => Err(RpcError::bad_request("no such entry")),
    }
}

/// Writes entry `key`'s claim, with its event, in one transaction.
#[expect(
    clippy::too_many_arguments,
    reason = "one argument per column of the claim's row"
)]
pub(crate) fn record(
    core: &mut Core,
    key: &str,
    title: &str,
    answer: &Answer,
    attempt: u32,
    state: &str,
    route: Option<&Route>,
    now: Millis,
) -> crate::Result<()> {
    let json = serde_json::to_string(answer)?;
    let route = route.map(serde_json::to_string).transpose()?;
    let event = ftll_protocol::Event::Queue(queue::Event::Answered {
        entry: key.to_owned(),
        answer: answer.clone(),
    });
    let (key, title, state) = (key.to_owned(), title.to_owned(), state.to_owned());
    core.write(vec![event], move |tx| {
        claim_in(tx, &key, &title, &json, attempt, &state, route.as_deref(), now)
    })?;
    Ok(())
}

/// The claim's row, inside a caller's transaction.
#[expect(
    clippy::too_many_arguments,
    reason = "one argument per column of the claim's row"
)]
pub(crate) fn claim_in(
    tx: &rusqlite::Connection,
    key: &str,
    title: &str,
    answer: &str,
    attempt: u32,
    state: &str,
    route: Option<&str>,
    now: Millis,
) -> crate::Result<()> {
    let done = (state == "done").then_some(now);
    tx.execute(
        "INSERT INTO queue_answers (entry, title, answer, attempt, state, route, error, at, done_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7, ?8)
         ON CONFLICT (entry) DO UPDATE SET title = excluded.title, answer = excluded.answer,
           attempt = excluded.attempt, state = excluded.state, route = excluded.route, error = NULL,
           at = excluded.at, done_at = excluded.done_at",
        params![key, title, answer, attempt, state, route, now, done],
    )?;
    Ok(())
}

// Do-not-disturb, presence, the catch-up brief

/// Do not disturb until `until`, or off. Turning it off makes the brief of what it held back.
pub fn pause(core: &mut Core, until: Option<Millis>, now: Millis) -> Result<(), RpcError> {
    if let Some(until) = until
        && (until <= now || until - now > MAX_PAUSE)
    {
        return Err(RpcError::bad_request(
            "do not disturb lasts from a minute to a week",
        ));
    }
    let from: Option<Millis> = state(core.conn(), key::DND_FROM).map_err(RpcError::internal)?;
    let on = dnd_until(core, now).map_err(RpcError::internal)?.is_some();
    let brief = match (until, from) {
        (None, Some(from)) if on => Some(make_brief(core, from, now, true).map_err(RpcError::internal)?),
        _ => None,
    };
    let start = match until {
        Some(_) if on => from,
        Some(_) => Some(now),
        None => None,
    };
    let event = ftll_protocol::Event::Queue(queue::Event::Paused { until });
    core.write(vec![event], move |tx| {
        set_state(tx, key::DND_UNTIL, until.as_ref())?;
        set_state(tx, key::DND_FROM, start.as_ref())?;
        if let Some(brief) = brief.filter(|b| !b.is_empty()) {
            crate::chief::dream::on_return(tx, &brief)?;
            set_state(tx, key::BRIEF, Some(&brief))?;
        }
        Ok(())
    })
    .map_err(RpcError::internal)?;
    Ok(())
}

/// The user is here. Back after `attention.away_minutes`, or after do-not-disturb ran out, the
/// brief of what happened meanwhile is made. Returns whether the queue changed.
pub fn seen(core: &mut Core, now: Millis) -> crate::Result<bool> {
    let conn = core.conn();
    let last: Option<Millis> = state(conn, key::LAST_SEEN)?;
    let dnd_from: Option<Millis> = state(conn, key::DND_FROM)?;
    let dnd_on = dnd_until(core, now)?.is_some();
    let away = policy(core)?.away_ms();
    let window = match (dnd_from, last) {
        // Do-not-disturb ran out by itself since: what it held back.
        (Some(from), _) if !dnd_on => Some((from, true)),
        _ if dnd_on => None,
        (None, Some(last)) if now - last >= away => Some((last, false)),
        _ => None,
    };
    let brief = match window {
        Some((from, dnd)) => Some(make_brief(core, from, now, dnd)?),
        None => None,
    };
    // Presence moves by the minute: a write at most once a minute.
    if brief.is_none() && last.is_some_and(|last| now - last < 60_000) {
        return Ok(false);
    }
    let changed = brief.as_ref().is_some_and(|b| !b.is_empty());
    let clear_dnd = window.is_some_and(|(_, dnd)| dnd);
    core.write(Vec::new(), move |tx| {
        set_state(tx, key::LAST_SEEN, Some(&now))?;
        if clear_dnd {
            set_state(tx, key::DND_FROM, None::<&Millis>)?;
            set_state(tx, key::DND_UNTIL, None::<&Millis>)?;
        }
        if let Some(brief) = brief.filter(|b| !b.is_empty()) {
            crate::chief::dream::on_return(tx, &brief)?;
            set_state(tx, key::BRIEF, Some(&brief))?;
        }
        Ok(())
    })?;
    Ok(changed)
}

/// What happened from `from` to `to`, across every mirror and the queue.
pub fn make_brief(core: &Core, from: Millis, to: Millis, dnd: bool) -> crate::Result<Brief> {
    let mut brief = Brief {
        from,
        to,
        dnd,
        ..Brief::default()
    };
    let cap = queue::MAX_BRIEF;
    for mirror in core.mirrors.values() {
        let store = mirror.store()?;
        let conn = store.conn();
        let mut statement = conn.prepare(
            "SELECT r.thread, r.status, count(*) FROM runs r
              WHERE r.status IN ('completed', 'failed')
                AND json_extract(r.json, '$.ended_at') >= ?1 AND json_extract(r.json, '$.ended_at') < ?2
              GROUP BY r.thread, r.status ORDER BY max(json_extract(r.json, '$.ended_at')) DESC LIMIT ?3",
        )?;
        let rows = statement.query_map(params![from, to, (cap * 2) as i64], |r| {
            Ok((ThreadId(r.get(0)?), r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
        })?;
        for row in rows {
            let (thread, status, runs) = row?;
            let Some(held) = store.thread(&thread)? else {
                continue;
            };
            let turns = if runs > 1 {
                format!(" ({runs} turns)")
            } else {
                String::new()
            };
            let (list, how) = if status == "completed" {
                (&mut brief.completed, "finished")
            } else {
                (&mut brief.failed, "failed")
            };
            if list.len() < cap {
                list.push(Line {
                    text: format!("{} {how} on {}{turns}", title_of(&held.title), mirror.machine),
                    thread: Some(thread),
                    project: Some(held.project),
                });
            }
        }
        // Merged pull requests.
        let mut statement = conn.prepare(
            "SELECT json FROM threads WHERE json_extract(json, '$.pr.state') = 'merged'
               AND updated_at >= ?1 AND updated_at < ?2 ORDER BY updated_at DESC LIMIT ?3",
        )?;
        let rows = statement.query_map(params![from, to, cap as i64], |r| r.get::<_, String>(0))?;
        for json in rows {
            let thread: ftll_protocol::Thread = serde_json::from_str(&json?)?;
            if brief.merged.len() < cap
                && let Some(pr) = &thread.pr
            {
                brief.merged.push(Line {
                    text: format!("#{} merged: {}", pr.number, title_of(&thread.title)),
                    thread: Some(thread.id.clone()),
                    project: Some(thread.project.clone()),
                });
            }
        }
    }
    // Threads still waiting on the user.
    for (thread, log) in core.waiting.threads() {
        if brief.blocked.len() >= cap {
            break;
        }
        if let Some(mirror) = core.mirrors.get(log)
            && let Some(held) = mirror.store()?.thread(thread)?
        {
            brief.blocked.push(Line {
                text: format!("{} waits for you", title_of(&held.title)),
                thread: Some(thread.clone()),
                project: Some(held.project),
            });
        }
    }
    let conn = core.conn();
    let mut statement = conn.prepare(
        "SELECT json FROM queue_notices WHERE at >= ?1 AND at < ?2 AND answered = 0 ORDER BY at DESC LIMIT ?3",
    )?;
    let rows = statement.query_map(params![from, to, cap as i64], |r| r.get::<_, String>(0))?;
    for json in rows {
        let notice: Notice = serde_json::from_str(&json?)?;
        brief.unread.push(Line {
            text: notice.title,
            thread: Some(notice.thread),
            project: Some(notice.project),
        });
    }
    let mut statement = conn.prepare(
        "SELECT title, answer FROM queue_answers WHERE at >= ?1 AND at < ?2 ORDER BY at DESC LIMIT ?3",
    )?;
    let rows = statement.query_map(params![from, to, cap as i64], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (title, answer) = row?;
        let answer: Answer = serde_json::from_str(&answer)?;
        brief.decisions.push(Line {
            text: decided(&title, &answer),
            thread: None,
            project: None,
        });
    }
    Ok(brief)
}

/// A decision as the brief says it: "Allowed `git push` once", "Merge it? Merge".
fn decided(title: &str, answer: &Answer) -> String {
    match answer {
        Answer::Approval { decision } => match decision {
            ApprovalDecision::Once => format!("Allowed `{title}` once"),
            ApprovalDecision::Always => format!("Always allowed `{title}` in its thread"),
            ApprovalDecision::Reject => format!("Denied `{title}`"),
        },
        Answer::Dismiss => format!("Dismissed: {title}"),
        other => format!("{title} {}", other.words()),
    }
}

/// An approval in a line, as its card asks it: "Run cargo test", "Edit src/a.rs".
fn approval_title(kind: ftll_protocol::ApprovalKind, action: &str, resources: &[String]) -> String {
    let what = match resources {
        [] => String::new(),
        [one] => one.clone(),
        [first, rest @ ..] => format!("{first} and {} more", rest.len()),
    };
    match kind {
        ftll_protocol::ApprovalKind::Command => format!("Run {what}"),
        ftll_protocol::ApprovalKind::FileEdit => format!("Edit {what}"),
        ftll_protocol::ApprovalKind::Other if what.is_empty() => format!("Use {action}"),
        ftll_protocol::ApprovalKind::Other => format!("Use {action}: {what}"),
    }
}

fn title_of(title: &str) -> String {
    if title.trim().is_empty() {
        "A thread".to_owned()
    } else {
        title.to_owned()
    }
}

/// Puts the brief away.
pub fn dismiss_brief(core: &mut Core) -> crate::Result<bool> {
    if state::<Brief>(core.conn(), key::BRIEF)?.is_none() {
        return Ok(false);
    }
    core.write(Vec::new(), |tx| set_state(tx, key::BRIEF, None::<&Brief>))?;
    Ok(true)
}

// The driver

/// An answer on its way to its machine.
#[derive(Debug, Clone, PartialEq)]
pub struct Pending {
    pub entry: String,
    pub attempt: u32,
    pub request: RequestId,
    pub route: Route,
}

/// The request id an answer's `attempt` goes under.
pub fn request_for(entry: &str, attempt: u32) -> RequestId {
    RequestId(format!("queue/{entry}/{attempt}"))
}

/// Every answer claimed and not yet taken by its machine, oldest first.
pub fn plan(core: &Core) -> crate::Result<Vec<Pending>> {
    let mut statement = core.conn().prepare(
        "SELECT entry, attempt, route FROM queue_answers WHERE state = 'sending' ORDER BY at, entry",
    )?;
    let rows = statement.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;
    let mut pending = Vec::new();
    for row in rows {
        let (entry, attempt, route) = row?;
        let Some(route) = route.and_then(|r| serde_json::from_str::<Route>(&r).ok()) else {
            continue;
        };
        let attempt = u32::try_from(attempt).unwrap_or_default();
        pending.push(Pending {
            request: request_for(&entry, attempt),
            entry,
            attempt,
            route,
        });
    }
    Ok(pending)
}

/// Records how sending `entry`'s `attempt` went. Returns whether it is finished (false: it is
/// queued for its machine, or didn't go, and is sent again later).
pub fn delivered(
    core: &mut Core,
    entry: &str,
    attempt: u32,
    outcome: Result<Reply, RpcError>,
    now: Millis,
) -> crate::Result<bool> {
    let Some(held) = claim(core.conn(), entry)? else {
        return Ok(true);
    };
    if held.attempt != attempt || held.state != "sending" {
        return Ok(true);
    }
    let (state, error) = match outcome {
        Ok(Reply::Queued { .. }) => return Ok(false),
        Ok(_) => ("done", None),
        // Not sent: the machine wasn't reached, or this commander failed. Again later.
        Err(error) if matches!(error.code, ErrorCode::Unreachable | ErrorCode::Internal) => return Ok(false),
        Err(error) => ("failed", Some(error.message)),
    };
    let entry = entry.to_owned();
    core.write(Vec::new(), move |tx| {
        tx.execute(
            "UPDATE queue_answers SET state = ?2, error = ?3, done_at = ?4 WHERE entry = ?1 AND attempt = ?5",
            params![entry, state, error, now, attempt],
        )?;
        Ok(())
    })?;
    Ok(true)
}

/// Drops finished answers older than [`KEEP`].
pub fn prune(core: &mut Core, now: Millis) -> crate::Result<()> {
    core.write(Vec::new(), move |tx| {
        tx.execute(
            "DELETE FROM queue_answers WHERE state != 'sending' AND at < ?1",
            [now - KEEP],
        )?;
        Ok(())
    })?;
    Ok(())
}

/// Sends answers to their machines for as long as the commander lives.
pub async fn run(commander: Weak<Commander>) {
    let later: Arc<Mutex<HashMap<String, Instant>>> = Arc::default();
    let running: Arc<Mutex<HashSet<String>>> = Arc::default();
    let mut changes = match commander.upgrade() {
        Some(commander) => commander.queue_signal().subscribe(),
        None => return,
    };
    let mut pruned = Instant::now() - Duration::from_secs(3600);
    loop {
        let Some(strong) = commander.upgrade() else { return };
        if pruned.elapsed() > Duration::from_secs(3600) {
            pruned = Instant::now();
            let now = ftll_store::now();
            if let Err(error) = strong.with(move |inner| prune(&mut inner.core, now)).await {
                tracing::warn!(%error, "could not prune the queue's answers");
            }
        }
        let mut sleep = Duration::from_secs(60);
        match strong.read(plan).await {
            Ok(pending) => {
                for pending in pending {
                    let key = format!("{}/{}", pending.entry, pending.attempt);
                    let wait = later
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .get(&key)
                        .and_then(|at| at.checked_duration_since(Instant::now()));
                    if let Some(wait) = wait {
                        sleep = sleep.min(wait);
                        continue;
                    }
                    if !running
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .insert(key.clone())
                    {
                        continue;
                    }
                    sleep = sleep.min(BACKOFF);
                    let (commander, later, running) = (strong.clone(), later.clone(), running.clone());
                    tokio::spawn(async move {
                        let delivery = Delivery::WhenOnline {
                            ttl: crate::tools::thread::AGENT_TTL,
                        };
                        let outcome = router::command(
                            &commander,
                            pending.request.clone(),
                            pending.route.command,
                            delivery,
                        )
                        .await;
                        if let Err(error) = &outcome {
                            tracing::info!(entry = %pending.entry, %error, "an answer didn't reach its machine yet");
                        }
                        let (entry, attempt) = (pending.entry.clone(), pending.attempt);
                        let finished = commander
                            .with(move |inner| {
                                delivered(&mut inner.core, &entry, attempt, outcome, ftll_store::now())
                            })
                            .await
                            .unwrap_or_else(|error| {
                                tracing::error!(%error, "could not record an answer's delivery");
                                false
                            });
                        running
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .remove(&key);
                        let mut later = later.lock().unwrap_or_else(PoisonError::into_inner);
                        if finished {
                            later.remove(&key);
                        } else {
                            later.insert(key, Instant::now() + BACKOFF);
                        }
                        drop(later);
                        commander.queue_signal().bump();
                    });
                }
            }
            Err(error) => {
                tracing::error!(%error, "the queue's driver could not plan");
                sleep = BACKOFF;
            }
        }
        drop(strong);
        tokio::select! {
            changed = changes.changed() => if changed.is_err() { return },
            () = tokio::time::sleep(sleep) => {}
        }
    }
}

// Commands and the subscription

/// Answers a client's `queue.*` command.
pub async fn command(commander: &Arc<Commander>, command: queue::Command) -> Result<Reply, RpcError> {
    match command {
        queue::Command::Answer { entry, answer: given } => {
            let key = entry.clone();
            let answered = commander
                .with(move |inner| answer(&mut inner.core, &entry, given, ftll_store::now()))
                .await?;
            match answered {
                Answered::Again => {}
                Answered::Here { question, hub } => {
                    if question {
                        commander.tools().answers.send_modify(|n| *n = n.wrapping_add(1));
                    }
                    if hub {
                        commander.hub_signal().bump();
                    }
                }
                Answered::Routed => {}
                Answered::Choice { question, words } => tell_chief(commander, &key, &question, &words).await,
            }
            // The Chief of Staff (C1): an approved decision of Commander's runs from its driver,
            // which this wakes.
            commander.queue_signal().bump();
        }
        queue::Command::Pause { until } => {
            commander
                .with(move |inner| pause(&mut inner.core, until, ftll_store::now()))
                .await?;
            commander.hub_signal().bump();
            commander.queue_signal().bump();
        }
        queue::Command::Seen => {
            let changed = commander
                .with(move |inner| seen(&mut inner.core, ftll_store::now()))
                .await
                .map_err(RpcError::internal)?;
            if changed {
                commander.hub_signal().bump();
                commander.queue_signal().bump();
            }
        }
        queue::Command::BriefDismiss => {
            if commander
                .with(move |inner| dismiss_brief(&mut inner.core))
                .await
                .map_err(RpcError::internal)?
            {
                commander.queue_signal().bump();
            }
        }
    }
    Ok(Reply::Accepted)
}

/// Construct hears how the user answered its choice, as a message in its own thread, once per
/// entry. If Construct isn't running the answer still stands, on the canvas and in the queue.
async fn tell_chief(commander: &Arc<Commander>, key: &str, question: &str, words: &str) {
    let thread = match commander.read(crate::chief::thread).await {
        Ok(Some(thread)) => thread,
        Ok(None) => return,
        Err(error) => {
            tracing::warn!(%error, "couldn't find Construct's thread to tell it a choice");
            return;
        }
    };
    let text = if words.is_empty() {
        format!("I dismissed your choice \"{question}\" without picking an option.")
    } else {
        format!("For \"{question}\" I chose: {words}")
    };
    let send = Command::MessageSend {
        thread,
        text,
        attachments: Vec::new(),
        delivery: ftll_protocol::composer::Delivery::Queue,
    };
    let id = RequestId(format!("queue/{key}/told"));
    // Boxed: the router answers `queue.*` through here, so this call is recursive.
    let told = Box::pin(router::command(commander, id, send, Delivery::Now));
    if let Err(error) = told.await {
        tracing::warn!(%error.message, "couldn't tell Construct a choice");
    }
}

fn payload(id: &RequestId, queue: Queue) -> Result<Payload, RpcError> {
    Payload::json(&Notification::Stream {
        subscription: id.clone(),
        item: StreamItem::Queue(Box::new(queue)),
    })
    .map_err(RpcError::internal)
}

async fn read_queue(commander: &Commander) -> Result<(Queue, Option<Millis>), RpcError> {
    let (mut queue, next) = commander
        .read(|core| snapshot(core, ftll_store::now()))
        .await
        .map_err(RpcError::internal)?;
    if queue.entries.iter().any(|e| e.secret_name.is_some()) {
        queue.one_password_available = crate::tools::ask::private::op_program().await.is_some();
    }
    Ok((queue, next))
}

/// `subscribe_queue`: the queue now, then again whenever it differs from what this client last got.
pub async fn subscribe(
    commander: &Arc<Commander>,
    incoming: IncomingRequest,
    link: &Link,
    id: &RequestId,
) -> Option<AbortHandle> {
    // Subscribed to the signal before the first read, so a change between them is not missed.
    let mut changes = commander.queue_signal().subscribe();
    let (first, mut next) = match read_queue(commander).await {
        Ok(read) => read,
        Err(error) => {
            let _ = incoming.fail(error);
            return None;
        }
    };
    let initial = match payload(id, first.clone()) {
        Ok(initial) => initial,
        Err(error) => {
            let _ = incoming.fail(error);
            return None;
        }
    };
    incoming.reply(&Reply::Subscribed).ok()?;
    let (commander, link, id) = (commander.clone(), link.clone(), id.clone());
    let task = tokio::spawn(async move {
        if !crate::server::send_stream(&link, initial).await {
            return;
        }
        let mut last = first;
        loop {
            let wait = next
                .map(|at| Duration::from_millis(u64::try_from(at - ftll_store::now()).unwrap_or(0) + 1))
                .unwrap_or(RECHECK)
                .min(RECHECK);
            tokio::select! {
                changed = changes.changed() => if changed.is_err() { return },
                () = tokio::time::sleep(wait) => {}
            }
            let Ok((queue, then)) = read_queue(&commander).await else {
                continue;
            };
            next = then;
            if queue == last {
                continue;
            }
            let Ok(item) = payload(&id, queue.clone()) else {
                continue;
            };
            if !crate::server::send_stream(&link, item).await {
                return;
            }
            last = queue;
        }
    });
    Some(task.abort_handle())
}

// Seams for the simulation, which drives the core with no links.

/// Every claim: its entry, state and attempt.
#[doc(hidden)]
pub fn audit(core: &Core) -> crate::Result<Vec<(String, String, u32)>> {
    let mut statement = core
        .conn()
        .prepare("SELECT entry, state, attempt FROM queue_answers ORDER BY entry")?;
    let rows = statement.query_map([], |r| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            u32::try_from(r.get::<_, i64>(2)?).unwrap_or_default(),
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Sets commander setting `key` everywhere, as `settings.set` does without its receipt.
#[doc(hidden)]
pub fn set_setting(core: &mut Core, key: &str, value: serde_json::Value) -> crate::Result<()> {
    let rev = crate::settings::store::load(core.conn())?.rev + 1;
    let key = key.to_owned();
    core.write(Vec::new(), move |tx| {
        crate::settings::store::put(
            tx,
            &key,
            &ftll_protocol::settings::Level::Global,
            Some(&value),
            rev,
        )
    })?;
    Ok(())
}
