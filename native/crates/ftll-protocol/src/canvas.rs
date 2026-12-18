//! The generative canvas (G1, `docs/GENERATIVE-CANVAS.md`): the document the Construct's own
//! conversation draws beside itself, and the patches that change it.
//!
//! Iris writes lines of the canvas language in its reply; the Construct compiles each finished
//! line into a [`Patch`], applies it to its [`Document`] and sends it to every app subscribed with
//! [`crate::Request::SubscribeCanvas`]. Apps fold the same patches with [`Document::apply`].
//!
//! Blocks are generic on the wire: a node names its block `kind` and carries `props`, so an app
//! that doesn't know a block draws nothing for it and a new block is no protocol change. The parts
//! the security boundary rests on are closed types: [`Intent`] (what a press may do) and
//! [`Binding`] (what live data a prop may show).
//!
//! Wire names are dotted under `canvas.`.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::captain::CaptainId;
use crate::ids::TurnItemId;

/// The conversation that draws: the Construct's own (its captain id). One canvas per Construct.
pub const CHIEF: &str = crate::chief::ID;

/// The most nodes in a document.
pub const MAX_NODES: usize = 400;
/// The most bytes of a document as JSON.
pub const MAX_DOCUMENT: usize = 256 * 1024;
/// The most bytes of one patch as JSON.
pub const MAX_PATCH: usize = 48 * 1024;
/// The most ops in one patch.
pub const MAX_OPS: usize = 64;
/// The most bytes in one line of the canvas language.
pub const MAX_LINE: usize = 8 * 1024;
/// The most characters of text a node holds, across its strings.
pub const MAX_TEXT: usize = 2_000;
/// The most bytes in one id segment, a full node path, and segments in a path.
pub const MAX_ID: usize = 32;
pub const MAX_PATH: usize = 96;
pub const MAX_DEPTH: usize = 4;
/// The most props on a node, and items in one list value.
pub const MAX_PROPS: usize = 32;
pub const MAX_LIST: usize = 256;
/// The most bytes of one expression, and operations once compiled.
pub const MAX_EXPR: usize = 256;
pub const MAX_EXPR_OPS: usize = 64;
/// The most grains drawn on a canvas, and in one block.
pub const MAX_GRAINS: u32 = 6_000;
pub const MAX_BLOCK_GRAINS: u32 = 4_000;
/// The most components, and lines in one.
pub const MAX_DEFINES: usize = 32;
pub const MAX_DEFINE_LINES: usize = 24;
/// The most notes a document keeps, newest last.
pub const MAX_NOTES: usize = 32;
/// The most bytes of a note's text.
pub const MAX_NOTE: usize = 300;
/// The patches the Construct keeps per conversation for subscriptions that resume.
pub const KEPT_PATCHES: u64 = 256;
/// A chip takes presses only after it has been drawn unchanged this long.
pub const ARM_MS: u32 = 400;
/// The chat's default width, docked, in points.
pub const CHAT_WIDTH: f32 = 400.0;

/// A node's id: dot-separated segments of `[a-z][a-z0-9_-]*`. `east.l` is the child `l` of `east`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct NodeId(String);

impl NodeId {
    /// The id, if `s` is one.
    pub fn parse(s: &str) -> Result<NodeId, String> {
        if s.is_empty() || s.len() > MAX_PATH {
            return Err(format!("An id has 1 to {MAX_PATH} bytes."));
        }
        let mut depth = 0;
        for segment in s.split('.') {
            depth += 1;
            let mut bytes = segment.bytes();
            let first_ok = bytes.next().is_some_and(|b| b.is_ascii_lowercase());
            let rest_ok =
                bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
            if !first_ok || !rest_ok || segment.len() > MAX_ID {
                return Err(format!(
                    "`{s}` isn't an id: use lowercase letters, digits, - and _, starting with a letter."
                ));
            }
        }
        if depth > MAX_DEPTH {
            return Err(format!("`{s}` is nested more than {MAX_DEPTH} deep."));
        }
        if matches!(s, "chat" | "ground" | "clear" | "define" | "end" | "pulse") {
            return Err(format!("`{s}` is a reserved word, not an id."));
        }
        Ok(NodeId(s.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The node this one is a child of.
    pub fn parent(&self) -> Option<NodeId> {
        self.0.rsplit_once('.').map(|(p, _)| NodeId(p.to_owned()))
    }

    /// Whether `self` is `other` or below it.
    pub fn within(&self, other: &NodeId) -> bool {
        self.0 == other.0
            || (self.0.starts_with(&other.0) && self.0.as_bytes().get(other.0.len()) == Some(&b'.'))
    }
}

impl std::fmt::Display for NodeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for NodeId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        NodeId::parse(&s).map_err(serde::de::Error::custom)
    }
}

/// What lies under every node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ground {
    /// Flat graphite.
    Graphite,
    /// A quiet dither that moves while the canvas does.
    #[default]
    Drift,
    /// A still dither.
    Field,
    None,
}

/// A length: points, or a share of the parent's size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Len {
    Pt(f32),
    Pct(f32),
}

impl Len {
    /// In points, for a parent `of` points long.
    pub fn resolve(self, of: f32) -> f32 {
        match self {
            Len::Pt(v) => v,
            Len::Pct(v) => v / 100.0 * of,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
}

/// Where Iris wants the conversation. The person's own placement is the app's, per device, and
/// wins when it draws (`ftll-canvas`'s `chat::place` holds the bounds).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "place", rename_all = "snake_case")]
pub enum ChatPlace {
    Dock { side: Side, width: f32 },
    Float { x: Len, y: Len, w: Len, h: Len },
}

impl Default for ChatPlace {
    fn default() -> Self {
        ChatPlace::Dock {
            side: Side::Left,
            width: CHAT_WIDTH,
        }
    }
}

/// Where a reference lands on another node: a pin on its box, or a share along its path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pin {
    Tl,
    T,
    Tr,
    L,
    C,
    R,
    Bl,
    B,
    Br,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Spot {
    Pin(Pin),
    /// 0..1 along the node's path (a strand, a path, a timeline).
    Along(f32),
}

/// A point on another node, created earlier, plus an offset in points.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ref {
    pub node: NodeId,
    pub spot: Spot,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dx: f32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dy: f32,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// Where live data comes from. A closed list: a binding can name nothing else. An app that
/// doesn't know a source resolves it to nothing, so a new source or field needs no protocol bump:
/// only a Construct that knows it compiles a line naming it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Thread,
    Run,
    Swarm,
    Machine,
    Pr,
    Build,
    Queue,
    Usage,
    Fleet,
    /// A thread moving to another machine (H9), by thread id.
    Move,
    #[serde(other)]
    Unknown,
}

impl Source {
    pub const ALL: [Source; 10] = [
        Source::Thread,
        Source::Run,
        Source::Swarm,
        Source::Machine,
        Source::Pr,
        Source::Build,
        Source::Queue,
        Source::Usage,
        Source::Fleet,
        Source::Move,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Source::Thread => "thread",
            Source::Run => "run",
            Source::Swarm => "swarm",
            Source::Machine => "machine",
            Source::Pr => "pr",
            Source::Build => "build",
            Source::Queue => "queue",
            Source::Usage => "usage",
            Source::Fleet => "fleet",
            Source::Move => "move",
            Source::Unknown => "unknown",
        }
    }

    /// The fields a binding to this source may read.
    pub fn fields(self) -> &'static [&'static str] {
        match self {
            Source::Thread => &["title", "status", "running", "waiting"],
            Source::Run => &["progress", "elapsed", "tokens"],
            Source::Swarm => &["name", "state", "running", "waiting", "spend", "history"],
            // `queue`: builds waiting on a build host. `disk`: share of its data volume used.
            Source::Machine => &[
                "name", "online", "load", "cpu", "memory", "disk", "threads", "queue",
            ],
            Source::Pr => &["state", "checks", "reviews"],
            Source::Build => &["state", "progress"],
            Source::Queue => &["waiting", "title"],
            Source::Usage => &["tokens", "budget", "share"],
            Source::Fleet => &["online", "offline", "running"],
            Source::Move => &["progress", "state"],
            Source::Unknown => &[],
        }
    }
}

/// Live data a prop shows: the app fills it in from what its own link already holds, and never
/// asks a machine for anything to do so.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Binding {
    pub source: Source,
    pub id: String,
    pub field: String,
}

/// A prop's value. Decoding an unknown kind gives [`Value::Unknown`], which every block ignores.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Num(f32),
    Pt(f32),
    Pct(f32),
    Ms(f32),
    Deg(f32),
    Bool(bool),
    Text(String),
    /// A token: a tone, a style, a mode.
    Word(String),
    Pair(Box<(Value, Value)>),
    Ref(Ref),
    Live(Binding),
    /// Source of a canvas expression, checked when its line compiled.
    Expr(String),
    List(Vec<Value>),
    Unknown,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ValueWire {
    Num(f32),
    Pt(f32),
    Pct(f32),
    Ms(f32),
    Deg(f32),
    Bool(bool),
    Text(String),
    Word(String),
    Pair(Box<(Value, Value)>),
    Ref(Ref),
    Live(Binding),
    Expr(String),
    List(Vec<Value>),
}

impl Serialize for Value {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let wire = match self.clone() {
            Value::Num(v) => ValueWire::Num(v),
            Value::Pt(v) => ValueWire::Pt(v),
            Value::Pct(v) => ValueWire::Pct(v),
            Value::Ms(v) => ValueWire::Ms(v),
            Value::Deg(v) => ValueWire::Deg(v),
            Value::Bool(v) => ValueWire::Bool(v),
            Value::Text(v) => ValueWire::Text(v),
            Value::Word(v) => ValueWire::Word(v),
            Value::Pair(v) => ValueWire::Pair(v),
            Value::Ref(v) => ValueWire::Ref(v),
            Value::Live(v) => ValueWire::Live(v),
            Value::Expr(v) => ValueWire::Expr(v),
            Value::List(v) => ValueWire::List(v),
            Value::Unknown => return s.serialize_unit(),
        };
        wire.serialize(s)
    }
}

impl<'de> Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = serde_json::Value::deserialize(d)?;
        Ok(match serde_json::from_value::<ValueWire>(raw) {
            Ok(ValueWire::Num(v)) => Value::Num(v),
            Ok(ValueWire::Pt(v)) => Value::Pt(v),
            Ok(ValueWire::Pct(v)) => Value::Pct(v),
            Ok(ValueWire::Ms(v)) => Value::Ms(v),
            Ok(ValueWire::Deg(v)) => Value::Deg(v),
            Ok(ValueWire::Bool(v)) => Value::Bool(v),
            Ok(ValueWire::Text(v)) => Value::Text(v),
            Ok(ValueWire::Word(v)) => Value::Word(v),
            Ok(ValueWire::Pair(v)) => Value::Pair(v),
            Ok(ValueWire::Ref(v)) => Value::Ref(v),
            Ok(ValueWire::Live(v)) => Value::Live(v),
            Ok(ValueWire::Expr(v)) => Value::Expr(v),
            Ok(ValueWire::List(v)) => Value::List(v),
            Err(_) => Value::Unknown,
        })
    }
}

/// What the person's press on a chip may do. Nothing else: no command, path, URL or script can
/// be carried. `ftll-canvas`'s `act` turns a press into an effect; nothing else makes one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Intent {
    /// Send the chip's own text, byte for byte, to Iris as the person's message
    /// ([`Command::Act`]).
    Say,
    /// Answer a decision-queue entry with one of its own options, through `queue.answer`. The
    /// chip's words come from the entry, never from the document. An approval, or an entry with
    /// a command or a secret, opens the Inbox's card instead.
    Decide {
        entry: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        option: Option<u32>,
    },
    /// Open something in the app. Sends nothing.
    Open { source: Source, id: String },
    /// A kind this app doesn't know: drawn, never acts.
    #[serde(other)]
    Inert,
}

/// One block on the canvas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    /// The block, named as in `ftll-canvas`'s catalog. Unknown kinds draw nothing.
    pub kind: String,
    /// Positional text: a label's title and second line, a chip's words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub act: Option<Intent>,
    /// The revision that last changed it, set by [`Document::apply`]. Drawing caches key on it.
    #[serde(default)]
    pub rev: u64,
}

/// A component Iris made with `define`, kept as source so `describe` can show it. The Construct
/// expands uses into plain nodes; apps never expand one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Define {
    pub name: String,
    pub params: Vec<String>,
    pub source: String,
}

/// Where a change came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "origin", rename_all = "snake_case")]
pub enum Origin {
    /// A line of a canvas block in one of Iris's messages, counted from 1 across the message.
    Line { item: TurnItemId, line: u32 },
    /// `ftll_canvas`'s `apply` or `clear`.
    Tool,
    /// The person (Clear from the app).
    Person,
    /// The Construct itself (the seeded composition).
    Construct,
}

/// A refused line or a warning, for Iris to read with `describe`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub origin: Origin,
    pub text: String,
}

/// How a changed prop moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    Glide,
    Snap,
    Settle,
}

/// One change to a document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// Make the node, or replace the one with its id in place. A new node paints last.
    Put {
        node: Node,
    },
    /// Change some of a node's props (`None` removes one) and, when given, its text.
    Set {
        id: NodeId,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        props: BTreeMap<String, Option<Value>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<Vec<String>>,
        /// Spring there; `None` lands at once.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        via: Option<Via>,
    },
    /// Remove the nodes and everything below them.
    Remove {
        ids: Vec<NodeId>,
    },
    /// A one-shot emphasis. Changes nothing stored but the node's `rev`.
    Pulse {
        id: NodeId,
    },
    Chat {
        place: ChatPlace,
    },
    Ground {
        ground: Ground,
    },
    /// Remove every node except those named and what is below them.
    Clear {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        keep: Vec<NodeId>,
    },
    Define {
        define: Define,
    },
    Note {
        note: Note,
    },
    /// An op this app doesn't know: it resubscribes for a snapshot.
    #[serde(other)]
    Unknown,
}

/// One revision's change: `revision` is `base + 1`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    pub conversation: CaptainId,
    pub base: u64,
    pub revision: u64,
    pub ops: Vec<Op>,
    pub origin: Origin,
}

/// Why a patch didn't apply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The patch follows another revision than the document's: resubscribe.
    Behind {
        have: u64,
        base: u64,
    },
    /// An op this build doesn't know: resubscribe for a snapshot.
    Unknown,
    /// The op names no node, or a child without its parent.
    Missing(NodeId),
    TooMany,
}

/// The canvas: nodes in paint order, the chat's place, the ground, components and notes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Document {
    pub revision: u64,
    #[serde(default)]
    pub ground: Ground,
    #[serde(default)]
    pub chat: ChatPlace,
    #[serde(default)]
    pub nodes: Vec<Node>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub defines: Vec<Define>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    /// Node positions by id, rebuilt when nodes come or go.
    #[serde(skip)]
    index: HashMap<NodeId, usize>,
}

impl PartialEq for Document {
    fn eq(&self, other: &Self) -> bool {
        self.revision == other.revision
            && self.ground == other.ground
            && self.chat == other.chat
            && self.nodes == other.nodes
            && self.defines == other.defines
            && self.notes == other.notes
    }
}

impl Document {
    pub fn node(&self, id: &NodeId) -> Option<&Node> {
        self.position(id).map(|i| &self.nodes[i])
    }

    fn position(&self, id: &NodeId) -> Option<usize> {
        if self.index.len() == self.nodes.len() {
            self.index.get(id).copied()
        } else {
            self.nodes.iter().position(|n| &n.id == id)
        }
    }

    fn reindex(&mut self) {
        self.index = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.clone(), i))
            .collect();
    }

    /// Applies `patch`, all of it or none. Each op names whole nodes by id, so the cost is the
    /// ops', not the document's, apart from reindexing when nodes come or go.
    pub fn apply(&mut self, patch: &Patch) -> Result<(), Refusal> {
        if patch.base != self.revision {
            return Err(Refusal::Behind {
                have: self.revision,
                base: patch.base,
            });
        }
        if self.index.len() != self.nodes.len() {
            self.reindex();
        }
        // One op checks before it changes anything (a streamed line is one op). Several work on a
        // copy, so a refusal halfway leaves the document as it was.
        let mut copy = (patch.ops.len() > 1).then(|| self.clone());
        let target = copy.as_mut().unwrap_or(self);
        for op in &patch.ops {
            target.apply_op(op, patch.revision)?;
        }
        if target.nodes.len() > MAX_NODES {
            if copy.is_none() {
                // A single Put over the cap: take it back out.
                self.nodes.pop();
                self.reindex();
            }
            return Err(Refusal::TooMany);
        }
        target.revision = patch.revision;
        if let Some(copy) = copy {
            *self = copy;
        }
        Ok(())
    }

    fn apply_op(&mut self, op: &Op, rev: u64) -> Result<(), Refusal> {
        match op {
            Op::Put { node } => {
                if let Some(parent) = node.id.parent()
                    && self.position(&parent).is_none()
                {
                    return Err(Refusal::Missing(parent));
                }
                let mut node = node.clone();
                node.rev = rev;
                match self.position(&node.id) {
                    Some(i) => self.nodes[i] = node,
                    None => {
                        self.index.insert(node.id.clone(), self.nodes.len());
                        self.nodes.push(node);
                    }
                }
            }
            Op::Set { id, props, text, .. } => {
                let Some(i) = self.position(id) else {
                    return Err(Refusal::Missing(id.clone()));
                };
                let node = &mut self.nodes[i];
                for (k, v) in props {
                    match v {
                        Some(v) => node.props.insert(k.clone(), v.clone()),
                        None => node.props.remove(k),
                    };
                }
                if let Some(text) = text {
                    node.text.clone_from(text);
                }
                node.rev = rev;
            }
            Op::Pulse { id } => {
                let Some(i) = self.position(id) else {
                    return Err(Refusal::Missing(id.clone()));
                };
                self.nodes[i].rev = rev;
            }
            Op::Remove { ids } => {
                self.nodes.retain(|n| !ids.iter().any(|id| n.id.within(id)));
                self.reindex();
            }
            Op::Clear { keep } => {
                self.nodes
                    .retain(|n| keep.iter().any(|k| n.id.within(k) || k.within(&n.id)));
                self.defines.clear();
                self.reindex();
            }
            Op::Chat { place } => self.chat = *place,
            Op::Ground { ground } => self.ground = *ground,
            Op::Define { define } => {
                self.defines.retain(|d| d.name != define.name);
                if self.defines.len() >= MAX_DEFINES {
                    self.defines.remove(0);
                }
                self.defines.push(define.clone());
            }
            Op::Note { note } => {
                if self.notes.len() >= MAX_NOTES {
                    self.notes.remove(0);
                }
                self.notes.push(note.clone());
            }
            Op::Unknown => return Err(Refusal::Unknown),
        }
        Ok(())
    }

    /// The grains its blocks ask for, by their `n` props.
    pub fn grains(&self) -> u32 {
        self.nodes
            .iter()
            .filter_map(|n| match n.props.get("n") {
                Some(Value::Num(v)) => Some(*v as u32),
                _ => None,
            })
            .sum()
    }
}

/// What a canvas subscription carries.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "down", rename_all = "snake_case")]
pub enum Down {
    /// The whole canvas: replaces what the app held. Lands at once.
    Snapshot {
        conversation: CaptainId,
        document: Box<Document>,
    },
    /// The next revision. `replay` marks a patch sent to catch up, which lands at once; a live one
    /// animates.
    Patch {
        patch: Box<Patch>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        replay: bool,
    },
}

/// Canvas commands a client sends its Construct.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// The person pressed a `say` chip, as drawn at `revision`. The Construct reads the chip from
    /// its own document, refuses if the node changed since, and sends its text to Iris as the
    /// person's message. Needs `operate`. Answers [`crate::Reply::Accepted`].
    #[serde(rename = "canvas.act")]
    Act {
        conversation: CaptainId,
        node: NodeId,
        revision: u64,
    },
    /// The person empties the canvas. Needs `operate`. Answers [`crate::Reply::Accepted`].
    #[serde(rename = "canvas.clear")]
    Clear { conversation: CaptainId },
    /// The catalog, house rules, components, the canvas as language and the latest notes: what
    /// Iris reads with `describe`. Needs `read`. Answers [`Reply::Described`].
    #[serde(rename = "canvas.describe")]
    Describe { conversation: CaptainId },
}

impl Command {
    pub fn changes(&self) -> bool {
        !matches!(self, Command::Describe { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "canvas.described")]
    Described { revision: u64, text: String },
}
