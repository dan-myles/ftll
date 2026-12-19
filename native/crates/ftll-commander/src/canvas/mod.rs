//! The generative canvas (G1, `docs/GENERATIVE-CANVAS.md` §8): the Construct's side.
//!
//! One writer ([`commit`]) for every change, whoever asked: a line Iris streamed, a tool call, the
//! person's Clear. The patch log is the truth; the document lives in memory and is checkpointed
//! every [`CHECKPOINT`] revisions, so a streamed line costs one small row. The feeder ([`feed`])
//! reads Iris's replies as the mirror takes them and compiles each finished canvas line, storing
//! how far it read each message with that line's patch, so a restart neither repeats nor skips a
//! line.

use std::collections::HashMap;
use std::sync::Arc;

use ftll_canvas::lang::{Compiler, Line, Outcome, Position, Stream};
use ftll_protocol::canvas::{self as wire, Document, KEPT_PATCHES, MAX_PATCH, Note, Op, Origin, Patch};
use ftll_protocol::rpc::{Notification, StreamItem};
use ftll_protocol::{
    ErrorCode, Event, EventRecord, Reply, RequestId, RpcError, ThreadId, TurnItemBody, TurnItemId,
};
use ftll_store::Subject;
use rusqlite::{OptionalExtension, params};
use tokio::task::AbortHandle;

use crate::core::Core;
use crate::server::Commander;
use ftll_link::{IncomingRequest, Link, Payload};

pub mod tool;

pub const CANVAS: Subject = Subject {
    name: "canvas",
    steps: &[
        // 1: the patch log, the document's checkpoint, how far each of Iris's messages was read,
        // and receipts.
        "CREATE TABLE canvas (
            conversation TEXT PRIMARY KEY,
            revision INTEGER NOT NULL,
            document TEXT NOT NULL,
            at INTEGER NOT NULL
        );
        CREATE TABLE canvas_log (
            conversation TEXT NOT NULL,
            revision INTEGER NOT NULL,
            patch TEXT NOT NULL,
            at INTEGER NOT NULL,
            PRIMARY KEY (conversation, revision)
        );
        CREATE TABLE canvas_sources (
            item TEXT PRIMARY KEY,
            conversation TEXT NOT NULL,
            bytes INTEGER NOT NULL,
            line INTEGER NOT NULL,
            inside INTEGER NOT NULL
        );
        CREATE TABLE canvas_receipts (
            request TEXT PRIMARY KEY,
            outcome TEXT NOT NULL,
            at INTEGER NOT NULL
        );",
    ],
    legacy: &[],
};

/// A checkpoint of the document every this many revisions.
const CHECKPOINT: u64 = 32;
/// Messages the feeder keeps reading state for at once; the oldest is forgotten (and read again
/// from its stored position if it streams more).
const STREAMS: usize = 16;

/// The canvases in memory, and the signal their subscribers wait on.
#[derive(Default)]
pub struct Canvases {
    docs: HashMap<String, Live>,
    signal: crate::hub::Signal,
}

struct Live {
    doc: Document,
    streams: Vec<(TurnItemId, Stream, Compiler)>,
}

impl Core {
    pub fn canvas_signal(&self) -> &crate::hub::Signal {
        &self.canvas.signal
    }
}

fn internal(e: impl std::fmt::Display) -> crate::Error {
    crate::Error::Canvas(e.to_string())
}

/// The conversation's document, loaded from its checkpoint and the log after it on first use. A
/// conversation that has never drawn gets the Today composition.
fn live<'a>(core: &'a mut Core, conversation: &str) -> crate::Result<&'a mut Live> {
    if !core.canvas.docs.contains_key(conversation) {
        let doc = {
            let conn = core.conn();
            let checkpoint: Option<String> = conn
                .query_row(
                    "SELECT document FROM canvas WHERE conversation = ?1",
                    [conversation],
                    |r| r.get(0),
                )
                .optional()?;
            let mut doc: Document = match checkpoint {
                Some(json) => serde_json::from_str(&json).map_err(internal)?,
                None => Document::default(),
            };
            let mut statement = conn.prepare_cached(
                "SELECT patch FROM canvas_log WHERE conversation = ?1 AND revision > ?2 ORDER BY revision",
            )?;
            let patches = statement
                .query_map(params![conversation, doc.revision as i64], |r| {
                    r.get::<_, String>(0)
                })?
                .collect::<Result<Vec<_>, _>>()?;
            for json in patches {
                let patch: Patch = serde_json::from_str(&json).map_err(internal)?;
                doc.apply(&patch)
                    .map_err(|r| internal(format!("the canvas log doesn't fold: {r:?}")))?;
            }
            doc
        };
        core.canvas.docs.insert(
            conversation.to_owned(),
            Live {
                doc,
                streams: Vec::new(),
            },
        );
        let fresh = core.canvas.docs[conversation].doc.revision == 0;
        if fresh {
            seed(core, conversation)?;
        }
    }
    Ok(core.canvas.docs.get_mut(conversation).expect("just loaded"))
}

/// The Today composition, a line at a time, by the Construct.
fn seed(core: &mut Core, conversation: &str) -> crate::Result<()> {
    let mut compiler = Compiler::default();
    for line in ftll_canvas::lang::TODAY.lines() {
        let doc = &core.canvas.docs[conversation].doc;
        if let Outcome::Ops(ops) = compiler.line(doc, line)
            && let Err(why) = commit(core, conversation, ops, Origin::Construct, None)?
        {
            tracing::warn!(%why, "a line of the Today composition was refused");
        }
    }
    Ok(())
}

/// Commits one patch of `ops`, with where a message's reading stands when a line made it. A patch
/// the document refuses changes nothing and is answered as a refusal.
pub(crate) fn commit(
    core: &mut Core,
    conversation: &str,
    ops: Vec<Op>,
    origin: Origin,
    source: Option<(&TurnItemId, Position)>,
) -> crate::Result<Result<Patch, String>> {
    let now = core.now();
    let live = live(core, conversation)?;
    let patch = Patch {
        conversation: conversation.into(),
        base: live.doc.revision,
        revision: live.doc.revision + 1,
        ops,
        origin,
    };
    let json = serde_json::to_string(&patch).map_err(internal)?;
    if json.len() > MAX_PATCH {
        return Ok(Err(format!("A patch is at most {MAX_PATCH} bytes.")));
    }
    if let Err(refusal) = live.doc.apply(&patch) {
        return Ok(Err(format!("{refusal:?}")));
    }
    if serde_json::to_vec(&live.doc).map_err(internal)?.len() > wire::MAX_DOCUMENT {
        core.canvas.docs.remove(conversation);
        return Ok(Err(format!(
            "The canvas holds at most {} bytes.",
            wire::MAX_DOCUMENT
        )));
    }
    let checkpoint = patch
        .revision
        .is_multiple_of(CHECKPOINT)
        .then(|| serde_json::to_string(&live.doc))
        .transpose()
        .map_err(internal)?;
    let revision = patch.revision as i64;
    let written = core.write(Vec::new(), |tx| {
        tx.execute(
            "INSERT INTO canvas_log (conversation, revision, patch, at) VALUES (?1, ?2, ?3, ?4)",
            params![conversation, revision, json, now],
        )?;
        if let Some((item, at)) = source {
            tx.execute(
                "INSERT INTO canvas_sources (item, conversation, bytes, line, inside) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (item) DO UPDATE SET bytes = excluded.bytes, line = excluded.line, inside = excluded.inside",
                params![item.as_str(), conversation, at.bytes as i64, at.line, at.inside],
            )?;
        }
        if let Some(document) = &checkpoint {
            tx.execute(
                "INSERT INTO canvas (conversation, revision, document, at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (conversation) DO UPDATE SET revision = excluded.revision, document = excluded.document, at = excluded.at",
                params![conversation, revision, document, now],
            )?;
            tx.execute(
                "DELETE FROM canvas_log WHERE conversation = ?1 AND revision <= ?2 - ?3",
                params![conversation, revision, KEPT_PATCHES as i64],
            )?;
        }
        Ok(())
    });
    if let Err(error) = written {
        // The document in memory ran ahead of the disk: load it again next time.
        core.canvas.docs.remove(conversation);
        return Err(error);
    }
    core.canvas.signal.bump();
    Ok(Ok(patch))
}

/// After a mirrored batch: Iris's reply text, compiled line by line into the canvas. Only the
/// chief's current thread draws; any other thread's fences are text.
pub(crate) fn feed(
    core: &mut Core,
    log: &ftll_protocol::LogId,
    records: &[EventRecord],
) -> crate::Result<()> {
    let touches = records.iter().any(|r| {
        matches!(
            r.event,
            Event::ItemTextAppended { .. } | Event::ItemUpserted { .. }
        )
    });
    if !touches {
        return Ok(());
    }
    let Some(chief) = crate::chief::thread(core)? else {
        return Ok(());
    };
    // A message read whole from the mirror already holds every delta of this batch: its deltas
    // in the batch are not pushed again.
    let mut read_whole: Vec<TurnItemId> = Vec::new();
    for record in records {
        let (item, more) = match &record.event {
            Event::ItemTextAppended { thread, item, text } if *thread == chief => {
                (item.clone(), Some(text.as_str()))
            }
            Event::ItemUpserted { item }
                if item.thread == chief && matches!(item.body, TurnItemBody::AssistantMessage { .. }) =>
            {
                (item.id.clone(), None)
            }
            _ => continue,
        };
        if read_whole.contains(&item) {
            continue;
        }
        let (lines, whole) = read(core, log, &chief, &item, more)?;
        if whole {
            read_whole.push(item.clone());
        }
        for line in lines {
            draw(core, &item, line)?;
        }
    }
    Ok(())
}

/// The finished canvas lines in what `item` just streamed (`more`), or in its whole text when the
/// feeder holds no reading state for it (a restart, or a message replaced whole).
fn read(
    core: &mut Core,
    log: &ftll_protocol::LogId,
    chief: &ThreadId,
    item: &TurnItemId,
    more: Option<&str>,
) -> crate::Result<(Vec<Line>, bool)> {
    let conversation = wire::CHIEF;
    live(core, conversation)?;
    let held = core.canvas.docs[conversation]
        .streams
        .iter()
        .position(|(id, ..)| id == item);
    if let (Some(k), Some(text)) = (held, more) {
        let stream = &mut core.canvas.docs.get_mut(conversation).expect("loaded").streams[k].1;
        return Ok((stream.push(text), false));
    }
    // Read the message whole from the mirror, from where its stored reading stands.
    let stored: Option<(i64, u32, bool)> = core
        .conn()
        .query_row(
            "SELECT bytes, line, inside FROM canvas_sources WHERE item = ?1",
            [item.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let whole = match core.mirrors.get(log) {
        Some(mirror) => match mirror.store()?.item(item)? {
            Some(found) if found.thread == *chief => match found.body {
                TurnItemBody::AssistantMessage { text, .. } => text,
                _ => return Ok((Vec::new(), false)),
            },
            _ => return Ok((Vec::new(), false)),
        },
        None => return Ok((Vec::new(), false)),
    };
    let live = core.canvas.docs.get_mut(conversation).expect("loaded");
    let (mut stream, compiler) = match held {
        Some(k) => {
            let (_, stream, compiler) = live.streams.remove(k);
            (stream, compiler)
        }
        None => {
            let at = stored.map_or(Position::default(), |(bytes, line, inside)| Position {
                bytes: bytes as usize,
                line,
                inside,
            });
            (Stream::resume(at), Compiler::default())
        }
    };
    let lines = stream.catch_up(&whole);
    if live.streams.len() >= STREAMS {
        live.streams.remove(0);
    }
    live.streams.push((item.clone(), stream, compiler));
    Ok((lines, true))
}

/// One finished line: its patch, or a note saying why it was skipped.
fn draw(core: &mut Core, item: &TurnItemId, line: Line) -> crate::Result<()> {
    let conversation = wire::CHIEF;
    let origin = Origin::Line {
        item: item.clone(),
        line: line.n,
    };
    let outcome = {
        let live = live(core, conversation)?;
        let Some(k) = live.streams.iter().position(|(id, ..)| id == item) else {
            return Ok(());
        };
        let (doc, streams) = (&live.doc, &mut live.streams);
        streams[k].2.line(doc, &line.text)
    };
    let ops = match outcome {
        Outcome::Ops(ops) => ops,
        Outcome::Nothing => return Ok(()),
        Outcome::Refused(why) => vec![note(origin.clone(), &why)],
    };
    match commit(core, conversation, ops, origin.clone(), Some((item, line.after)))? {
        Ok(_) => Ok(()),
        Err(why) => commit(
            core,
            conversation,
            vec![note(origin, &why)],
            Origin::Construct,
            Some((item, line.after)),
        )
        .map(|_| ()),
    }
}

fn note(origin: Origin, why: &str) -> Op {
    let mut text: String = why.chars().take(wire::MAX_NOTE).collect();
    if text.len() < why.len() {
        text.push('…');
    }
    Op::Note {
        note: Note { origin, text },
    }
}

/// What Iris (and the app's `canvas.describe`) reads: the catalog, the rules, the canvas as
/// language, and the latest notes.
pub(crate) fn describe(core: &mut Core, conversation: &str) -> crate::Result<(u64, String)> {
    let live = live(core, conversation)?;
    let mut out = String::from(
        "In a reply, draw by writing a ```canvas block in your message: it paints line by line as you \
         write. `apply` is only for work outside a reply.\n\n",
    );
    out.push_str(RULES);
    out.push('\n');
    out.push_str(&ftll_canvas::catalog::describe());
    out.push_str("\nOn the canvas now:\n```canvas\n");
    out.push_str(&ftll_canvas::lang::write(&live.doc));
    out.push_str("```\n");
    if !live.doc.notes.is_empty() {
        out.push_str("\nNotes, newest last:\n");
        for n in &live.doc.notes {
            let at = match &n.origin {
                Origin::Line { line, .. } => format!("line {line}"),
                Origin::Tool => "a tool call".into(),
                Origin::Person => "the person".into(),
                Origin::Construct => "the Construct".into(),
            };
            out.push_str(&format!("- {at}: {}\n", n.text));
        }
    }
    Ok((live.doc.revision, out))
}

/// What Iris reads first: G3's skill (`skill.md`), also seeded as the Drive file
/// `skills/canvas.md`.
const RULES: &str = include_str!("skill.md");

/// The skill, and where the chief's Drive keeps it (seeded at chief open).
pub const SKILL: &str = RULES;
pub const SKILL_PATH: &str = "skills/canvas.md";

/// `subscribe_canvas`: a snapshot, or the patches after `after` when they are still kept, then
/// each new patch.
pub async fn subscribe(
    commander: &Arc<Commander>,
    incoming: IncomingRequest,
    link: &Link,
    id: &RequestId,
    conversation: String,
    after: Option<u64>,
) -> Option<AbortHandle> {
    if conversation != wire::CHIEF {
        let _ = incoming.fail(RpcError::new(ErrorCode::NotFound, "no such canvas"));
        return None;
    }
    let mut changes = commander
        .read(|core| core.canvas_signal().clone())
        .await
        .subscribe();
    let conv = conversation.clone();
    let first = commander
        .with(move |inner| catch_up(&mut inner.core, &conv, after))
        .await;
    let (mut items, mut sent) = match first {
        Ok(first) => first,
        Err(error) => {
            let _ = incoming.fail(RpcError::internal(error));
            return None;
        }
    };
    incoming.reply(&Reply::Subscribed).ok()?;
    let (commander, link, id) = (commander.clone(), link.clone(), id.clone());
    let task = tokio::spawn(async move {
        loop {
            for item in items.drain(..) {
                let Ok(payload) = Payload::json(&Notification::Stream {
                    subscription: id.clone(),
                    item: StreamItem::Canvas(Box::new(item)),
                }) else {
                    return;
                };
                if !crate::server::send_stream(&link, payload).await {
                    return;
                }
            }
            if changes.changed().await.is_err() {
                return;
            }
            let conv = conversation.clone();
            let next = commander
                .with(move |inner| since(&mut inner.core, &conv, sent))
                .await;
            match next {
                Ok((more, revision)) => {
                    items = more;
                    sent = revision;
                }
                Err(error) => tracing::warn!(%error, "could not read the canvas for a subscriber"),
            }
        }
    });
    Some(task.abort_handle())
}

/// The first items of a subscription and the revision they bring it to.
fn catch_up(
    core: &mut Core,
    conversation: &str,
    after: Option<u64>,
) -> crate::Result<(Vec<wire::Down>, u64)> {
    let revision = live(core, conversation)?.doc.revision;
    if let Some(after) = after
        && after <= revision
        && let Some(patches) = kept(core, conversation, after)?
    {
        return Ok((
            patches
                .into_iter()
                .map(|patch| wire::Down::Patch {
                    patch: Box::new(patch),
                    replay: true,
                })
                .collect(),
            revision,
        ));
    }
    let document = live(core, conversation)?.doc.clone();
    Ok((
        vec![wire::Down::Snapshot {
            conversation: conversation.into(),
            document: Box::new(document),
        }],
        revision,
    ))
}

/// New patches after `sent`, live; a snapshot when the log no longer reaches back that far.
fn since(core: &mut Core, conversation: &str, sent: u64) -> crate::Result<(Vec<wire::Down>, u64)> {
    let revision = live(core, conversation)?.doc.revision;
    if revision == sent {
        return Ok((Vec::new(), sent));
    }
    match kept(core, conversation, sent)? {
        Some(patches) => Ok((
            patches
                .into_iter()
                .map(|patch| wire::Down::Patch {
                    patch: Box::new(patch),
                    replay: false,
                })
                .collect(),
            revision,
        )),
        None => catch_up(core, conversation, None),
    }
}

/// The patches after `after`, when the log still holds every one of them.
fn kept(core: &Core, conversation: &str, after: u64) -> crate::Result<Option<Vec<Patch>>> {
    let mut statement = core.conn().prepare_cached(
        "SELECT revision, patch FROM canvas_log WHERE conversation = ?1 AND revision > ?2 ORDER BY revision",
    )?;
    let rows = statement
        .query_map(params![conversation, after as i64], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = Vec::with_capacity(rows.len());
    for (expect, (revision, json)) in (after + 1..).zip(rows) {
        if revision as u64 != expect {
            return Ok(None);
        }
        out.push(serde_json::from_str(&json).map_err(internal)?);
    }
    Ok(Some(out))
}

/// `canvas.*` from an app.
pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    command: wire::Command,
) -> Result<Reply, RpcError> {
    let conversation = match &command {
        wire::Command::Act { conversation, .. }
        | wire::Command::Clear { conversation }
        | wire::Command::Describe { conversation } => conversation.as_str().to_owned(),
    };
    if conversation != wire::CHIEF {
        return Err(RpcError::new(ErrorCode::NotFound, "no such canvas"));
    }
    match command {
        wire::Command::Describe { .. } => {
            let (revision, text) = commander
                .with(move |inner| describe(&mut inner.core, &conversation))
                .await
                .map_err(RpcError::internal)?;
            Ok(Reply::Canvas(wire::Reply::Described { revision, text }))
        }
        wire::Command::Clear { .. } => {
            commander
                .with(move |inner| {
                    once(&mut inner.core, &id, |core| {
                        commit(
                            core,
                            &conversation,
                            vec![Op::Clear { keep: Vec::new() }],
                            Origin::Person,
                            None,
                        )
                        .map(|r| r.map(|_| ()))
                    })
                })
                .await
                .map_err(RpcError::internal)?
                .map_err(|why| RpcError::new(ErrorCode::BadRequest, why))?;
            Ok(Reply::Accepted)
        }
        wire::Command::Act { node, revision, .. } => {
            let request = id.clone();
            let (text, thread) = commander
                .with(move |inner| {
                    let doc = &live(&mut inner.core, &conversation)?.doc;
                    let said = ftll_canvas::act::said(doc, &node, revision);
                    // What the user chose goes on the canvas's trail at once, whatever Iris draws next.
                    if let Ok(words) = &said {
                        let words = words.clone();
                        once(&mut inner.core, &request, |core| {
                            let ops = decided(core, &conversation, &words)?;
                            commit(core, &conversation, ops, Origin::Person, None).map(|r| r.map(|_| ()))
                        })?
                        .map_err(crate::Error::Canvas)?;
                    }
                    Ok::<_, crate::Error>((said, crate::chief::thread(&inner.core)?))
                })
                .await
                .map_err(RpcError::internal)?;
            let text = text.map_err(|why| RpcError::new(ErrorCode::Conflict, why))?;
            let thread =
                thread.ok_or_else(|| RpcError::new(ErrorCode::Unreachable, "Construct isn't running"))?;
            // The person's message, under their request id: a resend joins the first.
            let send = ftll_protocol::Command::MessageSend {
                thread,
                text,
                attachments: Vec::new(),
                delivery: ftll_protocol::composer::Delivery::Queue,
            };
            // Boxed: the router answers `canvas.*` here, so this call is recursive.
            Box::pin(crate::server::router::command(
                commander,
                id,
                send,
                ftll_protocol::placement::Delivery::Now,
            ))
            .await
        }
    }
}

/// Puts `words` on the Construct's canvas trail: a choice answered anywhere shows there.
pub(crate) fn trail(core: &mut Core, words: &str) -> crate::Result<()> {
    let ops = decided(core, wire::CHIEF, words)?;
    if let Err(why) = commit(core, wire::CHIEF, ops, Origin::Person, None)? {
        tracing::warn!(%why, "the canvas trail refused a choice");
    }
    Ok(())
}

/// The trail of what the user chose on the canvas: `words` at the time now, after the earlier choices
/// (the last [`TRAIL`]). A `clear` keeps it (`ftll-canvas`'s compiler).
fn decided(core: &mut Core, conversation: &str, words: &str) -> crate::Result<Vec<Op>> {
    use wire::{Node, NodeId, Value};
    let when = jiff::Timestamp::from_millisecond(core.now())
        .map(|t| {
            t.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%H:%M")
                .to_string()
        })
        .unwrap_or_default();
    let id = NodeId::parse(ftll_canvas::catalog::TRAIL_ID).expect("the trail's id parses");
    let mut items: Vec<Value> = match live(core, conversation)?
        .doc
        .node(&id)
        .and_then(|n| n.props.get("items"))
    {
        Some(Value::List(items)) => items.clone(),
        _ => Vec::new(),
    };
    items.push(Value::Text(format!("{when}: {words}")));
    let skip = items.len().saturating_sub(TRAIL);
    let node = Node {
        id,
        kind: "decided".into(),
        text: Vec::new(),
        props: [("items".to_owned(), Value::List(items.split_off(skip)))].into(),
        act: None,
        rev: 0,
    };
    Ok(vec![Op::Put { node }])
}

/// How many choices the trail keeps.
const TRAIL: usize = 5;

/// Runs `f` once per request id: a repeat answers as the first did.
fn once(
    core: &mut Core,
    id: &RequestId,
    f: impl FnOnce(&mut Core) -> crate::Result<Result<(), String>>,
) -> crate::Result<Result<(), String>> {
    let seen: Option<String> = core
        .conn()
        .query_row(
            "SELECT outcome FROM canvas_receipts WHERE request = ?1",
            [id.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(outcome) = seen {
        return Ok(if outcome.is_empty() { Ok(()) } else { Err(outcome) });
    }
    let outcome = f(core)?;
    let stored = outcome.clone().err().unwrap_or_default();
    let now = core.now();
    core.write(Vec::new(), |tx| {
        tx.execute(
            "INSERT INTO canvas_receipts (request, outcome, at) VALUES (?1, ?2, ?3)",
            params![id.as_str(), stored, now],
        )?;
        tx.execute(
            "DELETE FROM canvas_receipts WHERE at < ?1",
            [now - 7 * 86_400_000],
        )?;
        Ok(())
    })?;
    Ok(outcome)
}

/// `ftll_canvas`'s `apply`: language outside a reply, a patch per line, refusals as notes.
pub(crate) fn apply(core: &mut Core, source: &str) -> crate::Result<(u64, Vec<String>)> {
    let conversation = wire::CHIEF;
    let mut compiler = Compiler::default();
    let mut notes = Vec::new();
    for (n, line) in source.lines().enumerate() {
        let doc = &live(core, conversation)?.doc;
        let why = match compiler.line(doc, line) {
            Outcome::Ops(ops) => match commit(core, conversation, ops, Origin::Tool, None)? {
                Ok(_) => continue,
                Err(why) => why,
            },
            Outcome::Nothing => continue,
            Outcome::Refused(why) => why,
        };
        notes.push(format!("line {}: {why}", n + 1));
        commit(
            core,
            conversation,
            vec![note(Origin::Tool, &format!("line {}: {why}", n + 1))],
            Origin::Tool,
            None,
        )?
        .ok();
    }
    Ok((live(core, conversation)?.doc.revision, notes))
}
