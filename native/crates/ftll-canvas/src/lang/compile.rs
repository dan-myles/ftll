//! A line into the ops of one patch, checked against the catalog and the document as it stands.

use std::collections::BTreeMap;

use ftll_protocol::canvas::{
    ChatPlace, Define, Document, Ground, Intent, Len, MAX_BLOCK_GRAINS, MAX_DEFINE_LINES, MAX_GRAINS,
    MAX_PROPS, MAX_TEXT, Node, NodeId, Op, Pin, Ref, Side, Source, Spot, Value, Via,
};

use super::parse::{self, Cursor, Raw, Tok, Unit};
use crate::catalog::{self, Block, Kind, Press, STYLES, TONES};
use crate::expr::{self, Program};

/// What one line came to.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The ops of one patch.
    Ops(Vec<Op>),
    /// A blank line, a comment, or a component's body line: nothing to commit.
    Nothing,
    /// The line is skipped; this says why.
    Refused(String),
}

/// One message's compiler. It remembers only a component still being defined.
#[derive(Debug, Default)]
pub struct Compiler {
    define: Option<Pending>,
}

#[derive(Debug)]
struct Pending {
    name: String,
    params: Vec<String>,
    body: Vec<String>,
}

/// The most nodes one use of a component makes.
const MAX_INSTANCE: usize = 64;

impl Compiler {
    /// Compiles `line` against `doc`, the document as the previous line left it.
    pub fn line(&mut self, doc: &Document, line: &str) -> Outcome {
        let trimmed = line.trim();
        if let Some(pending) = &mut self.define {
            if trimmed == "end" {
                let Some(pending) = self.define.take() else {
                    return Outcome::Nothing;
                };
                return Outcome::Ops(vec![Op::Define {
                    define: Define {
                        name: pending.name,
                        params: pending.params,
                        source: pending.body.join("\n"),
                    },
                }]);
            }
            if trimmed.is_empty() || trimmed.starts_with('#') {
                return Outcome::Nothing;
            }
            if !trimmed.starts_with('.') {
                return Outcome::Refused(
                    "A component's lines make its parts and start with `.`, such as `.k = text $name`; end it with `end`."
                        .into(),
                );
            }
            if pending.body.len() >= MAX_DEFINE_LINES {
                return Outcome::Refused(format!("A component has at most {MAX_DEFINE_LINES} lines."));
            }
            pending.body.push(trimmed.to_owned());
            return Outcome::Nothing;
        }
        if trimmed.is_empty() || trimmed.starts_with('#') {
            return Outcome::Nothing;
        }
        let mut scope = Scope {
            doc,
            made: Vec::new(),
            depth: 0,
        };
        match self.statement(&mut scope, line) {
            Ok(Some(ops)) => Outcome::Ops(ops),
            Ok(None) => Outcome::Nothing,
            Err(why) => Outcome::Refused(why),
        }
    }

    fn statement(&mut self, scope: &mut Scope<'_>, line: &str) -> Result<Option<Vec<Op>>, String> {
        let toks = parse::tokens(line)?;
        let mut cur = Cursor { toks: &toks, at: 0 };
        let Some(Tok::Word(head)) = cur.next().cloned() else {
            return Err(
                "A line starts with an id or a statement (chat, ground, clear, pulse, define).".into(),
            );
        };
        let ops = match head.as_str() {
            "-" => {
                let mut ids = Vec::new();
                loop {
                    let id = scope.existing(&word(&mut cur)?)?;
                    ids.push(id);
                    if cur.peek() != Some(&Tok::Comma) {
                        break;
                    }
                    cur.at += 1;
                }
                vec![Op::Remove { ids }]
            }
            "pulse" => vec![Op::Pulse {
                id: scope.existing(&word(&mut cur)?)?,
            }],
            "ground" => {
                let ground = match word(&mut cur)?.as_str() {
                    "graphite" => Ground::Graphite,
                    "drift" => Ground::Drift,
                    "field" => Ground::Field,
                    "none" => Ground::None,
                    other => {
                        return Err(format!(
                            "`{other}` isn't a ground; use graphite, drift, field or none."
                        ));
                    }
                };
                vec![Op::Ground { ground }]
            }
            "clear" => {
                let mut keep = Vec::new();
                if !cur.done() {
                    if word(&mut cur)? != "keep" {
                        return Err("`clear` empties the canvas; `clear keep a,b` keeps some.".into());
                    }
                    match cur.value()? {
                        Raw::Word(w) => keep.push(scope.existing(&w)?),
                        Raw::List(items) => {
                            for item in items {
                                let Raw::Word(w) = item else {
                                    return Err("`clear keep` takes ids.".into());
                                };
                                keep.push(scope.existing(&w)?);
                            }
                        }
                        _ => return Err("`clear keep` takes ids.".into()),
                    }
                }
                // What the user chose stays: a new canvas still shows the trail.
                if let Ok(trail) = NodeId::parse(catalog::TRAIL_ID)
                    && scope.doc.node(&trail).is_some()
                    && !keep.contains(&trail)
                {
                    keep.push(trail);
                }
                vec![Op::Clear { keep }]
            }
            "chat" => vec![Op::Chat {
                place: chat(&mut cur)?,
            }],
            "define" => {
                self.define = Some(header(&mut cur, line)?);
                return Ok(None);
            }
            "end" => return Err("`end` closes a `define`, and none is open.".into()),
            _ => {
                let id = NodeId::parse(&head)?;
                match cur.peek() {
                    Some(Tok::Eq) => {
                        cur.at += 1;
                        let kind = word(&mut cur)?;
                        let args = Args::read(&mut cur)?;
                        if let Some(block) = catalog::block(&kind) {
                            vec![Op::Put {
                                node: scope.node(id, block, &args, line)?,
                            }]
                        } else if let Some(define) = scope.doc.defines.iter().find(|d| d.name == kind) {
                            self.instance(scope, id, define, &args, line)?
                        } else {
                            let names: Vec<&str> = catalog::BLOCKS.iter().map(|b| b.name).collect();
                            return Err(format!(
                                "`{kind}` isn't a block or a component. Blocks: {}.",
                                names.join(", ")
                            ));
                        }
                    }
                    Some(Tok::Arrow) => {
                        cur.at += 1;
                        vec![scope.set(id, &Args::read(&mut cur)?, line, Some(Via::Glide))?]
                    }
                    _ => {
                        let args = Args::read(&mut cur)?;
                        if args.positional.is_empty() && args.named.is_empty() {
                            return Err(format!(
                                "`{id}` alone changes nothing; give it props, or `-{id}` to remove it."
                            ));
                        }
                        vec![scope.set(id, &args, line, None)?]
                    }
                }
            }
        };
        if !cur.done() {
            return Err("There is more on the line than the statement takes.".into());
        }
        Ok(Some(ops))
    }

    /// A use of a component: a group with its parts, each part a line of its body with the
    /// arguments put in.
    fn instance(
        &mut self,
        scope: &mut Scope<'_>,
        id: NodeId,
        define: &Define,
        args: &Args,
        line: &str,
    ) -> Result<Vec<Op>, String> {
        if scope.depth > 1 {
            return Err("A component may use another component, one level deep.".into());
        }
        let params: Vec<(&str, Option<&str>)> = define
            .params
            .iter()
            .map(|p| match p.split_once('=') {
                Some((name, default)) => (name, Some(default)),
                None => (p.as_str(), None),
            })
            .collect();
        let mut values: Vec<(String, String)> = Vec::new();
        let mut group = Args::default();
        for (k, (_, span)) in args.positional.iter().enumerate() {
            let Some((name, _)) = params.get(k) else {
                return Err(format!("`{}` takes {} values.", define.name, params.len()));
            };
            values.push(((*name).to_owned(), line[span.0..span.1].to_owned()));
        }
        for (name, raw, span) in &args.named {
            if params.iter().any(|(p, _)| p == name) {
                values.push((name.clone(), line[span.0..span.1].to_owned()));
            } else {
                group.named.push((name.clone(), raw.clone(), *span));
            }
        }
        for (name, default) in &params {
            if !values.iter().any(|(n, _)| n == name) {
                let Some(default) = default else {
                    return Err(format!("`{}` needs `{name}`.", define.name));
                };
                values.push(((*name).to_owned(), (*default).to_owned()));
            }
        }
        // Longest names first, so `$note` isn't read as `$no` followed by `te`.
        values.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));
        let group_block = catalog::block("group").ok_or("the catalog has no group")?;
        let mut ops = vec![Op::Put {
            node: scope.node(id.clone(), group_block, &group, line)?,
        }];
        scope.depth += 1;
        for body in define.source.lines() {
            let mut text = format!("{id}{body}");
            for (name, value) in &values {
                text = text.replace(&format!("${name}"), value);
            }
            match self.statement(scope, &text) {
                Ok(Some(more)) => ops.extend(more),
                Ok(None) => {}
                Err(why) => {
                    scope.depth -= 1;
                    return Err(format!("In `{}`: {why}", define.name));
                }
            }
            if ops.len() > MAX_INSTANCE {
                scope.depth -= 1;
                return Err(format!(
                    "One use of a component makes at most {MAX_INSTANCE} parts."
                ));
            }
        }
        scope.depth -= 1;
        Ok(ops)
    }
}

/// The decision blocks' rules: what a press answers, and that every option says what it
/// changes and whether it can be undone before the person commits.
fn decision(node: &mut Node, entry: Option<String>) -> Result<(), String> {
    let list = |node: &Node, name: &str| match node.props.get(name) {
        Some(Value::List(items)) => items.clone(),
        Some(v) => vec![v.clone()],
        None => Vec::new(),
    };
    let index = |node: &mut Node, name: &str| match node.props.remove(name) {
        Some(Value::Num(v)) if v >= 0.0 => Ok(Some(v as u32)),
        None => Ok(None),
        _ => Err(format!(
            "`{name}` is the number of one of the entry's options, from 0."
        )),
    };
    match node.kind.as_str() {
        "option" => {
            let pick = index(node, "pick")?;
            if !node.props.contains_key("undo") {
                return Err(
                    "An option says whether it can be undone: undo=undoable, costly or one-way.".into(),
                );
            }
            if !catalog::DELTAS.iter().any(|d| node.props.contains_key(*d)) {
                return Err(format!(
                    "An option says what it changes, with one or more of {}.",
                    catalog::DELTAS.join(", ")
                ));
            }
            node.act = Some(match entry {
                Some(entry) => Intent::Decide { entry, option: pick },
                None if node.text.first().is_some_and(|t| !t.trim().is_empty()) => Intent::Say,
                None => {
                    return Err(
                        "An option names its queue `entry`, or has a title it says when chosen.".into(),
                    );
                }
            });
        }
        "whatif" => {
            let entry = entry.ok_or("A whatif commits through a queue entry: entry=chief:spread-ios.")?;
            let stops = list(node, "stops");
            let shaped = stops
                .iter()
                .all(|v| matches!(v, Value::Text(t) if t.contains(':')));
            if stops.len() < 2 || !shaped {
                return Err("A whatif has two or more `stops`, each value:projection.".into());
            }
            if node.props.contains_key("on") != node.props.contains_key("prop") {
                return Err("A whatif that previews gives both `on` (a node) and `prop`.".into());
            }
            node.act = Some(Intent::Decide { entry, option: None });
        }
        _ => {
            let option = index(node, "option")?;
            let entry = entry.ok_or("`decide` names a queue entry: decide notice:route-west.")?;
            node.act = Some(Intent::Decide { entry, option });
        }
    }
    Ok(())
}

fn word(cur: &mut Cursor<'_>) -> Result<String, String> {
    match cur.next() {
        Some(Tok::Word(w)) => Ok(w.clone()),
        _ => Err("An id or a word is missing.".into()),
    }
}

fn header(cur: &mut Cursor<'_>, line: &str) -> Result<Pending, String> {
    let name = word(cur)?;
    if catalog::block(&name).is_some() || NodeId::parse(&name).is_err() || name.contains('.') {
        return Err(format!(
            "`{name}` can't name a component: use a new lowercase word."
        ));
    }
    if cur.next() != Some(&Tok::LParen) {
        return Err("`define name(a, b=default)` lists its parameters in parentheses.".into());
    }
    let mut params = Vec::new();
    if cur.peek() == Some(&Tok::RParen) {
        cur.at += 1;
        return Ok(Pending {
            name,
            params,
            body: Vec::new(),
        });
    }
    loop {
        let p = word(cur)?;
        if cur.peek() == Some(&Tok::Eq) {
            cur.at += 1;
            let from = cur.at;
            cur.value()?;
            let (a, b) = cur.span(from);
            params.push(format!("{p}={}", &line[a..b]));
        } else {
            params.push(p);
        }
        match cur.next() {
            Some(Tok::Comma) => {}
            Some(Tok::RParen) => break,
            _ => return Err("`define name(a, b=default)` lists its parameters in parentheses.".into()),
        }
    }
    Ok(Pending {
        name,
        params,
        body: Vec::new(),
    })
}

fn chat(cur: &mut Cursor<'_>) -> Result<ChatPlace, String> {
    let how = word(cur)?;
    let args = Args::read(cur)?;
    let get = |name: &str| args.named.iter().find(|(n, ..)| n == name).map(|(_, r, _)| r);
    let len = |raw: Option<&Raw>, default: Len| -> Result<Len, String> {
        match raw {
            None => Ok(default),
            Some(Raw::Num(v, Unit::None | Unit::Pt)) if *v > 0.0 => Ok(Len::Pt(*v)),
            Some(Raw::Num(v, Unit::Pct)) if *v > 0.0 && *v <= 100.0 => Ok(Len::Pct(*v)),
            _ => Err("The chat's sizes are points or shares above 0.".into()),
        }
    };
    for (name, ..) in &args.named {
        if !["w", "h", "at"].contains(&name.as_str()) {
            return Err(format!("`chat` takes w, h and (floating) at, not `{name}`."));
        }
    }
    let side = match how.as_str() {
        "left" => Side::Left,
        "right" => Side::Right,
        "float" => {
            let (x, y) = match get("at") {
                Some(Raw::List(xy)) if xy.len() == 2 => (
                    len(Some(&xy[0]), Len::Pct(60.0))?,
                    len(Some(&xy[1]), Len::Pct(10.0))?,
                ),
                None => (Len::Pct(60.0), Len::Pct(10.0)),
                _ => return Err("A floating chat's `at` is x,y.".into()),
            };
            return Ok(ChatPlace::Float {
                x,
                y,
                w: len(get("w"), Len::Pt(ftll_protocol::canvas::CHAT_WIDTH))?,
                h: len(get("h"), Len::Pct(80.0))?,
            });
        }
        other => return Err(format!("`chat {other}`: use left, right or float.")),
    };
    let width = match len(get("w"), Len::Pt(ftll_protocol::canvas::CHAT_WIDTH))? {
        Len::Pt(v) => v,
        Len::Pct(_) => return Err("A docked chat's width is in points.".into()),
    };
    Ok(ChatPlace::Dock { side, width })
}

/// A line's values: positional ones in order, named ones with their spans in the line.
#[derive(Debug, Default)]
struct Args {
    positional: Vec<(Raw, (usize, usize))>,
    named: Vec<(String, Raw, (usize, usize))>,
}

impl Args {
    fn read(cur: &mut Cursor<'_>) -> Result<Args, String> {
        let mut args = Args::default();
        while !cur.done() {
            if let (Some(Tok::Word(name)), Some(Tok::Eq)) = (cur.peek(), cur.peek2()) {
                let name = name.clone();
                cur.at += 2;
                let from = cur.at;
                let raw = cur.value()?;
                if args.named.iter().any(|(n, ..)| *n == name) {
                    return Err(format!("`{name}` is given twice."));
                }
                args.named.push((name, raw, cur.span(from)));
            } else {
                let from = cur.at;
                let raw = cur.value()?;
                args.positional.push((raw, cur.span(from)));
            }
        }
        Ok(args)
    }
}

struct Scope<'a> {
    doc: &'a Document,
    /// Nodes made earlier in this patch.
    made: Vec<NodeId>,
    depth: u8,
}

impl Scope<'_> {
    fn exists(&self, id: &NodeId) -> bool {
        self.doc.node(id).is_some() || self.made.contains(id)
    }

    fn existing(&self, text: &str) -> Result<NodeId, String> {
        let id = NodeId::parse(text)?;
        if self.exists(&id) {
            Ok(id)
        } else {
            Err(format!("There is no `{id}` on the canvas."))
        }
    }

    /// A node, or one of a graph's items named under it (`tree.api`), for a reference to hang on.
    fn anchor(&self, text: &str) -> Result<NodeId, String> {
        let id = NodeId::parse(text)?;
        if self.exists(&id) || self.item(&id) {
            Ok(id)
        } else {
            Err(format!("There is no `{id}` on the canvas."))
        }
    }

    /// Whether `id` is `graph.item`, an item of a graph on the canvas.
    fn item(&self, id: &NodeId) -> bool {
        let Some(parent) = id.parent() else {
            return false;
        };
        let Some(graph) = self.doc.node(&parent).filter(|n| n.kind == "graph") else {
            return false;
        };
        let name = &id.as_str()[parent.as_str().len() + 1..];
        let Some(Value::List(items)) = graph.props.get("nodes") else {
            return false;
        };
        items.iter().any(|item| match item {
            Value::Text(t) | Value::Word(t) => t.split(':').next() == Some(name),
            _ => false,
        })
    }

    fn node(&mut self, id: NodeId, block: &'static Block, args: &Args, line: &str) -> Result<Node, String> {
        if let Some(parent) = id.parent()
            && !self.exists(&parent)
        {
            return Err(format!("Make `{parent}` before `{id}`."));
        }
        let mut node = Node {
            id: id.clone(),
            kind: block.name.to_owned(),
            text: Vec::new(),
            props: BTreeMap::new(),
            act: None,
            rev: 0,
        };
        let mut slot = 0;
        let mut entry = None;
        for (raw, _) in &args.positional {
            if let Raw::Word(w) = raw
                && block.prop(w).is_some_and(|p| p.kind == Kind::Bool)
            {
                node.props.insert(w.clone(), Value::Bool(true));
                continue;
            }
            let Some(name) = block.slots.get(slot) else {
                return Err(format!(
                    "`{}` takes {} value{} before its props.",
                    block.name,
                    block.slots.len(),
                    if block.slots.len() == 1 { "" } else { "s" }
                ));
            };
            slot += 1;
            match (block.press, *name) {
                (Press::Decide, "entry") => entry = Some(key(raw)?),
                (Press::Open, "target") => {
                    let target = key(raw)?;
                    let (source, id) = target
                        .split_once(':')
                        .ok_or("Open a `swarm:id`, `thread:id`, `machine:id`, `pr:id` or `build:id`.")?;
                    let source = Source::ALL
                        .into_iter()
                        .find(|s| {
                            s.name() == source
                                && matches!(
                                    s,
                                    Source::Thread
                                        | Source::Swarm
                                        | Source::Machine
                                        | Source::Pr
                                        | Source::Build
                                )
                        })
                        .ok_or("Open a `swarm:id`, `thread:id`, `machine:id`, `pr:id` or `build:id`.")?;
                    node.act = Some(Intent::Open {
                        source,
                        id: id.to_owned(),
                    });
                }
                _ => match raw {
                    Raw::Str(s) => node.text.push(s.clone()),
                    other => {
                        node.text.push(String::new());
                        node.props
                            .insert((*name).to_owned(), self.value(Kind::Text, other)?);
                    }
                },
            }
        }
        for (name, raw, _) in &args.named {
            // The queue entry an option or a whatif answers: a key, kept as the intent.
            if name == "entry" && block.press == Press::Decide {
                // `entry=none` says there is no queue entry: the option says its title.
                entry = match raw {
                    Raw::Word(w) if w == "none" => None,
                    raw => Some(key(raw)?),
                };
                continue;
            }
            // A slot given by name: `metric "CPU" value=@machine:forge.cpu`.
            if let Some(k) = slot_named(block, name)
                && block.press == Press::None
            {
                while node.text.len() <= k {
                    node.text.push(String::new());
                }
                match raw {
                    Raw::Str(s) => node.text[k].clone_from(s),
                    other => {
                        node.props.insert(name.clone(), self.value(Kind::Text, other)?);
                    }
                }
                continue;
            }
            let Some(prop) = block.prop(name) else {
                let own: Vec<&str> = block.props.iter().map(|p| p.name).collect();
                return Err(format!(
                    "`{}` has no prop `{name}`. Its own: {}; and the common ones.",
                    block.name,
                    if own.is_empty() {
                        "none".into()
                    } else {
                        own.join(", ")
                    }
                ));
            };
            if let Raw::Word(w) = raw
                && w == "none"
            {
                continue;
            }
            node.props.insert((*name).clone(), self.value(prop.kind, raw)?);
        }
        match block.press {
            Press::Say if node.text.first().is_none_or(|t| t.trim().is_empty()) => {
                return Err("A `say` chip needs its words: say \"Keep all 7 east\".".into());
            }
            // A decision's confirms are its only actions: a chip beside it would say the same.
            Press::Say
                if self
                    .doc
                    .nodes
                    .iter()
                    .any(|n| catalog::DECISIONS.contains(&n.kind.as_str())) =>
            {
                return Err(
                    "A decision is on the canvas: its confirms are the only actions. Say the rest in the chat."
                        .into(),
                );
            }
            Press::Say => node.act = Some(Intent::Say),
            Press::Decide => {
                decision(&mut node, entry)?;
                self.one_answer(&node)?;
            }
            Press::Open if node.act.is_none() => {
                return Err("`open` takes its words and what it opens: open \"iOS\" swarm:ios.".into());
            }
            _ => {}
        }
        self.bounds(&node, line)?;
        self.made.push(id);
        Ok(node)
    }

    fn set(&mut self, id: NodeId, args: &Args, line: &str, via: Option<Via>) -> Result<Op, String> {
        let node = match self.doc.node(&id) {
            Some(node) => node,
            None if self.made.contains(&id) => return Err(format!("Change `{id}` on a later line.")),
            None => return Err(format!("There is no `{id}` on the canvas.")),
        };
        let block =
            catalog::block(&node.kind).ok_or(format!("`{id}` is a block this Construct can't change."))?;
        let mut via = via;
        let mut props = BTreeMap::new();
        let mut text: Option<Vec<String>> = None;
        // `-> entry=<key>` wires an option or whatif to a queue entry: its intent changes.
        let mut rewire: Option<Option<String>> = None;
        let mut k = 0;
        for (raw, _) in &args.positional {
            // A flag: `cmp.b -> recommended`.
            if let Raw::Word(w) = raw
                && block.prop(w).is_some_and(|p| p.kind == Kind::Bool)
            {
                props.insert(w.clone(), Some(Value::Bool(true)));
                continue;
            }
            // A bare word is never new words for the block: it would replace a title the user read.
            if let Raw::Word(w) = raw {
                return Err(format!(
                    "`{w}` isn't a prop of `{}`. New words go in quotes: `{id} -> \"…\"`.",
                    block.name
                ));
            }
            let slot = k;
            k += 1;
            let Some(name) = block.slots.get(slot) else {
                return Err(format!("`{}` takes {} values.", block.name, block.slots.len()));
            };
            match raw {
                Raw::Str(s) => text.get_or_insert_with(Vec::new).push(s.clone()),
                other => {
                    text.get_or_insert_with(Vec::new).push(String::new());
                    props.insert((*name).to_owned(), Some(self.value(Kind::Text, other)?));
                }
            }
        }
        for (name, raw, _) in &args.named {
            if name == "entry" && block.press == Press::Decide {
                rewire = Some(match raw {
                    Raw::Word(w) if w == "none" => None,
                    raw => Some(key(raw)?),
                });
                continue;
            }
            if let Some(k) = slot_named(block, name)
                && block.press == Press::None
            {
                let text = text.get_or_insert_with(|| node.text.clone());
                while text.len() <= k {
                    text.push(String::new());
                }
                match raw {
                    Raw::Str(s) => text[k].clone_from(s),
                    other => {
                        props.insert(name.clone(), Some(self.value(Kind::Text, other)?));
                    }
                }
                continue;
            }
            if name == "via" {
                via = Some(match raw {
                    Raw::Word(w) if w == "glide" => Via::Glide,
                    Raw::Word(w) if w == "snap" => Via::Snap,
                    Raw::Word(w) if w == "settle" => Via::Settle,
                    _ => return Err("`via` is glide, snap or settle.".into()),
                });
                continue;
            }
            let Some(prop) = block.prop(name) else {
                return Err(format!("`{}` has no prop `{name}`.", block.name));
            };
            let value = match raw {
                Raw::Word(w) if w == "none" => None,
                raw => Some(self.value(prop.kind, raw)?),
            };
            props.insert((*name).clone(), value);
        }
        // Check the node as it would be.
        let mut after = node.clone();
        for (k, v) in &props {
            match v {
                Some(v) => after.props.insert(k.clone(), v.clone()),
                None => after.props.remove(k),
            };
        }
        if let Some(text) = &text {
            after.text.clone_from(text);
        }
        // What a press answers changes: the node is made again with its new intent, so its
        // confirm re-arms and the person sees the change before it can be pressed.
        if block.press == Press::Decide && (rewire.is_some() || props.contains_key("pick")) {
            let (entry, option) = match &node.act {
                Some(Intent::Decide { entry, option }) => (Some(entry.clone()), *option),
                _ => (None, None),
            };
            if let Some(pick) = option
                && !after.props.contains_key("pick")
            {
                after.props.insert("pick".into(), Value::Num(pick as f32));
            }
            decision(&mut after, rewire.unwrap_or(entry))?;
            self.one_answer(&after)?;
            self.bounds(&after, line)?;
            return Ok(Op::Put { node: after });
        }
        self.bounds(&after, line)?;
        Ok(Op::Set { id, props, text, via })
    }

    /// A queue entry has one set of confirms on the canvas: the options wired to it, or one
    /// `decide` chip, never both.
    fn one_answer(&self, node: &Node) -> Result<(), String> {
        let Some(Intent::Decide { entry, .. }) = &node.act else {
            return Ok(());
        };
        let chip = node.kind == "decide";
        let other = self.doc.nodes.iter().find(|n| {
            n.id != node.id
                && (n.kind == "decide") != chip
                && matches!(&n.act, Some(Intent::Decide { entry: e, .. }) if e == entry)
        });
        match other {
            Some(other) if chip => Err(format!(
                "`{}` already answers {entry}: its confirms are the entry's only actions.",
                other.id
            )),
            Some(other) => Err(format!(
                "`{}` is a chip that answers {entry}; wire the options or keep the chip, not both.",
                other.id
            )),
            None => Ok(()),
        }
    }

    fn bounds(&self, node: &Node, _line: &str) -> Result<(), String> {
        if node.props.len() > MAX_PROPS {
            return Err(format!("A block has at most {MAX_PROPS} props."));
        }
        let chars: usize = node.text.iter().map(|t| t.chars().count()).sum();
        if chars > MAX_TEXT {
            return Err(format!("A block holds at most {MAX_TEXT} characters."));
        }
        if let Some(Value::Num(n)) = node.props.get("n") {
            if *n < 0.0 || *n > MAX_BLOCK_GRAINS as f32 {
                return Err(format!("A block draws at most {MAX_BLOCK_GRAINS} grains."));
            }
            let others: u32 = self
                .doc
                .nodes
                .iter()
                .filter(|o| o.id != node.id)
                .filter_map(|o| match o.props.get("n") {
                    Some(Value::Num(v)) => Some(*v as u32),
                    _ => None,
                })
                .sum();
            if others + *n as u32 > MAX_GRAINS {
                return Err(format!(
                    "The canvas draws at most {MAX_GRAINS} grains; {others} are taken. Lower `n` or remove a field."
                ));
            }
        }
        for (name, value) in &node.props {
            if let Value::Ref(r) = value
                && (r.node == node.id || !(self.exists(&r.node) || self.item(&r.node)))
            {
                return Err(format!(
                    "`{name}` hangs on `{}`, which isn't on the canvas yet.",
                    r.node
                ));
            }
            if let Value::Pair(pair) = value {
                for v in [&pair.0, &pair.1] {
                    if let Value::Ref(r) = v
                        && !(self.exists(&r.node) || self.item(&r.node))
                    {
                        return Err(format!(
                            "`{name}` hangs on `{}`, which isn't on the canvas yet.",
                            r.node
                        ));
                    }
                }
            }
        }
        for (name, limit) in [("delay", 2000.0), ("stagger", 200.0), ("for", 30_000.0)] {
            if let Some(Value::Ms(ms)) = node.props.get(name)
                && (*ms < 0.0 || *ms > limit)
            {
                return Err(format!("`{name}` is at most {} ms.", limit as u32));
            }
        }
        Ok(())
    }

    /// A raw value read as `kind`.
    fn value(&self, kind: Kind, raw: &Raw) -> Result<Value, String> {
        let numeric = matches!(kind, Kind::Number | Kind::Length | Kind::Field | Kind::Text);
        match (kind, raw) {
            (_, Raw::Param(p)) => Err(format!("`${p}` belongs in a component's lines.")),
            (_, Raw::Live(text)) if numeric => Ok(Value::Live(expr::binding(text)?)),
            (_, Raw::Expr(src)) if matches!(kind, Kind::Number | Kind::Length | Kind::Field) => {
                Program::compile(src)?;
                Ok(Value::Expr(src.clone()))
            }
            (Kind::Number | Kind::Field, Raw::Num(v, Unit::None)) => Ok(Value::Num(*v)),
            (Kind::Number | Kind::Field, Raw::Num(v, Unit::Pct)) => Ok(Value::Num(v / 100.0)),
            (Kind::Length, Raw::Num(v, Unit::None | Unit::Pt)) => Ok(Value::Pt(*v)),
            (Kind::Length, Raw::Num(v, Unit::Pct)) => Ok(Value::Pct(*v)),
            (Kind::Point, Raw::List(xy)) if xy.len() == 2 => Ok(Value::Pair(Box::new((
                self.value(Kind::Length, &xy[0])?,
                self.value(Kind::Length, &xy[1])?,
            )))),
            (Kind::Point, Raw::Ref { node, spot, dx, dy }) => {
                let node = self.anchor(node)?;
                let spot = match spot {
                    parse::Spot::Along(v) => Spot::Along(v.clamp(0.0, 1.0)),
                    parse::Spot::Pin(p) => Spot::Pin(pin(p)),
                };
                Ok(Value::Ref(Ref {
                    node,
                    spot,
                    dx: *dx,
                    dy: *dy,
                }))
            }
            (Kind::Point, _) => Err("A point is x,y (points or %) or a spot on a node, such as east:42%.".into()),
            (Kind::Time, Raw::Num(v, Unit::Ms | Unit::None)) => Ok(Value::Ms(*v)),
            (Kind::Time, Raw::Num(v, Unit::S)) => Ok(Value::Ms(v * 1000.0)),
            (Kind::Angle, Raw::Num(v, Unit::Deg | Unit::None)) => Ok(Value::Deg(*v)),
            (Kind::Word(words), Raw::Word(w)) if words.contains(&w.as_str()) => Ok(Value::Word(w.clone())),
            (Kind::Word(words), _) => Err(format!("Use one of {}.", words.join(", "))),
            (Kind::Tone, Raw::Word(w)) if w == "signal" || w == "amber" => Err(
                "Amber means \"waiting on you\" and belongs to the queue's own chips; use copper to draw the eye.".into(),
            ),
            (Kind::Tone, Raw::Word(w)) if TONES.contains(&w.as_str()) => Ok(Value::Word(w.clone())),
            (Kind::Tone, _) => Err(format!("A tone is one of {}.", TONES.join(", "))),
            (Kind::Text, Raw::Str(s)) => Ok(Value::Text(s.clone())),
            (Kind::Text, Raw::Word(w)) if STYLES.contains(&w.as_str()) => Ok(Value::Word(w.clone())),
            (Kind::Text, Raw::Word(w) | Raw::Key(w)) => Ok(Value::Text(w.clone())),
            (Kind::Text, Raw::Num(v, _)) => Ok(Value::Text(format_num(*v))),
            (Kind::List, Raw::List(items)) => items.iter().map(list_item).collect::<Result<_, _>>().map(Value::List),
            (Kind::List, Raw::Live(text)) => Ok(Value::Live(expr::binding(text)?)),
            (Kind::List, other) => Ok(Value::List(vec![list_item(other)?])),
            (Kind::Bool, Raw::Word(w)) if w == "true" || w == "false" => Ok(Value::Bool(w == "true")),
            (Kind::Bool, _) => Err("Use true or false.".into()),
            (_, other) => Err(format!("That value doesn't fit here: {other:?}.")),
        }
    }
}

/// One item of a list: `api:"API schema"`, `cap>api`, `0.4:Now`, a word, words or a number.
fn list_item(raw: &Raw) -> Result<Value, String> {
    match raw {
        Raw::Str(s) | Raw::Word(s) | Raw::Key(s) => Ok(Value::Text(s.clone())),
        Raw::Num(v, _) => Ok(Value::Num(*v)),
        _ => {
            Err("A list holds words, keys such as api:\"API schema\", edges such as a>b, or numbers.".into())
        }
    }
}

fn pin(p: &str) -> Pin {
    match p {
        "tl" => Pin::Tl,
        "t" => Pin::T,
        "tr" => Pin::Tr,
        "l" => Pin::L,
        "r" => Pin::R,
        "bl" => Pin::Bl,
        "b" => Pin::B,
        "br" => Pin::Br,
        _ => Pin::C,
    }
}

fn key(raw: &Raw) -> Result<String, String> {
    match raw {
        Raw::Key(k) | Raw::Word(k) | Raw::Str(k) if !k.is_empty() && k.len() <= 200 => Ok(k.clone()),
        _ => {
            Err("Name it as written in the queue or the app, such as notice:route-west or swarm:ios.".into())
        }
    }
}

pub fn format_num(v: f32) -> String {
    if v.fract() == 0.0 && v.abs() < 1.0e9 {
        format!("{}", v as i64)
    } else {
        let s = format!("{v:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

/// The slot `name` sets: one of the block's own, or `text` for its first (`ctx -> text="…"`
/// rewords a text block, whose slot is `words`).
fn slot_named(block: &catalog::Block, name: &str) -> Option<usize> {
    block
        .slots
        .iter()
        .position(|s| *s == name)
        .or_else(|| (name == "text" && block.prop("text").is_none() && !block.slots.is_empty()).then_some(0))
}
