//! Presses into effects: the only way anything on the canvas causes one
//! (`docs/GENERATIVE-CANVAS.md` §5).
//!
//! An [`Effect`] can't be made outside this module: only [`press`] makes one, and the app calls it
//! only from a press handler. A `decide` chip's words and answer come from the decision queue the
//! app holds, never from the document; a `say` chip's words are read again by the Construct from
//! its own document ([`said`]).

use ftll_protocol::canvas::{Document, Intent, Node, NodeId, Source, Value};
use ftll_protocol::queue::{Entry, Kind};

/// What a chip shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chip {
    pub words: String,
    /// The one filled chip: a decision's recommended option, or a `say` marked primary.
    pub primary: bool,
}

/// What the person's press does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Effect {
    kind: EffectKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectKind {
    /// `canvas.act` for this node as drawn at this revision.
    Say { node: NodeId, revision: u64 },
    /// `queue.answer` with one of the entry's own options.
    Answer { entry: String, option: String },
    /// Open the entry's card in the Inbox: approvals and anything with a command or a secret.
    Review { entry: String },
    /// Open something in the app.
    Open { source: Source, id: String },
}

impl Effect {
    pub fn kind(&self) -> &EffectKind {
        &self.kind
    }
}

/// Whether an entry is answered on its own card rather than by a chip.
fn needs_card(entry: &Entry) -> bool {
    entry.kind == Kind::Approval
        || entry.options.is_empty()
        || entry.in_thread
        || entry.secret_name.is_some()
        || entry.push_hooks.is_some()
        || entry.approval.is_some()
}

fn decision<'a>(
    entry: &str,
    option: Option<u32>,
    queue: &'a [Entry],
) -> Option<(&'a Entry, Option<&'a String>)> {
    let entry = queue.iter().find(|e| e.key == entry)?;
    if needs_card(entry) {
        return Some((entry, None));
    }
    let k = option.or(entry.recommended).unwrap_or(0) as usize;
    Some((entry, Some(entry.options.get(k)?)))
}

/// Whether an option can't be taken back: never the default focus, even when recommended.
fn one_way(node: &Node) -> bool {
    matches!(node.props.get("undo"), Some(Value::Word(w)) if w == "one-way")
}

fn flag(node: &Node, name: &str) -> bool {
    matches!(node.props.get(name), Some(Value::Bool(true)))
}

/// What the chip shows, or `None` when it shows nothing (a decision no longer waiting, an intent
/// this app doesn't know). For an option it is its confirm; a whatif's confirm is
/// [`confirm_chip`], at the step the person dragged to.
pub fn chip(node: &Node, queue: &[Entry]) -> Option<Chip> {
    if node.kind == "whatif" {
        return None;
    }
    if node.kind == "option" {
        let words = match node.act.as_ref()? {
            Intent::Decide { entry, option } => decision(entry, *option, queue)?.1?.clone(),
            Intent::Say => node.text.first()?.clone(),
            _ => return None,
        };
        return Some(Chip {
            words,
            primary: flag(node, "recommended") && !one_way(node),
        });
    }
    let primary = flag(node, "primary");
    match node.act.as_ref()? {
        Intent::Say | Intent::Open { .. } => Some(Chip {
            words: node.text.first()?.clone(),
            primary: primary && matches!(node.act, Some(Intent::Say)),
        }),
        Intent::Decide { entry, option } => {
            let (entry, words) = decision(entry, *option, queue)?;
            Some(match words {
                Some(words) => Chip {
                    words: words.clone(),
                    primary: true,
                },
                None => Chip {
                    words: entry.title.clone(),
                    primary: true,
                },
            })
        }
        Intent::Inert => None,
    }
}

/// The person pressed `node`, drawn at `revision`. `armed` says it has been drawn unchanged for
/// [`ftll_protocol::canvas::ARM_MS`]; before that a press does nothing.
pub fn press(node: &Node, revision: u64, queue: &[Entry], armed: bool) -> Option<Effect> {
    // A whatif's control only previews; its confirm is `confirm`.
    if !armed || node.kind == "whatif" {
        return None;
    }
    let kind = match node.act.as_ref()? {
        Intent::Say => {
            node.text.first().filter(|t| !t.trim().is_empty())?;
            EffectKind::Say {
                node: node.id.clone(),
                revision,
            }
        }
        Intent::Decide { entry, option } => {
            let (entry, words) = decision(entry, *option, queue)?;
            match words {
                Some(option) => EffectKind::Answer {
                    entry: entry.key.clone(),
                    option: option.clone(),
                },
                None => EffectKind::Review {
                    entry: entry.key.clone(),
                },
            }
        }
        Intent::Open { source, id } => EffectKind::Open {
            source: *source,
            id: id.clone(),
        },
        Intent::Inert => return None,
    };
    Some(Effect { kind })
}

/// The words of a whatif's confirm at `step`: the queue entry's option there.
pub fn confirm_chip(node: &Node, step: usize, queue: &[Entry]) -> Option<Chip> {
    if node.kind != "whatif" {
        return None;
    }
    let Intent::Decide { entry, .. } = node.act.as_ref()? else {
        return None;
    };
    let (entry, words) = decision(entry, Some(u32::try_from(step).ok()?), queue)?;
    Some(Chip {
        words: words.map_or_else(|| entry.title.clone(), Clone::clone),
        primary: true,
    })
}

/// The person confirmed a whatif at `step`, the step they dragged to. Dragging never comes here;
/// only the confirm's press does.
pub fn confirm(node: &Node, step: usize, queue: &[Entry], armed: bool) -> Option<Effect> {
    if !armed || node.kind != "whatif" {
        return None;
    }
    let Intent::Decide { entry, .. } = node.act.as_ref()? else {
        return None;
    };
    let (entry, words) = decision(entry, Some(u32::try_from(step).ok()?), queue)?;
    Some(Effect {
        kind: match words {
            Some(option) => EffectKind::Answer {
                entry: entry.key.clone(),
                option: option.clone(),
            },
            None => EffectKind::Review {
                entry: entry.key.clone(),
            },
        },
    })
}

/// On the Construct: the words a `say` press sends, read from its own document. Refused when the
/// node isn't a `say` chip, or changed after the revision the person saw.
pub fn said(doc: &Document, node: &NodeId, seen: u64) -> Result<String, String> {
    let n = doc.node(node).ok_or("That chip is gone from the canvas.")?;
    if n.act != Some(Intent::Say) {
        return Err("That isn't a chip that says something.".into());
    }
    if n.rev > seen {
        return Err("That chip changed after it was pressed; look again.".into());
    }
    n.text
        .first()
        .filter(|t| !t.trim().is_empty())
        .cloned()
        .ok_or_else(|| "That chip has no words.".into())
}
