//! A document back into the language, for `describe`: Iris reads what is on the canvas in the
//! words it writes.

use std::fmt::Write as _;

use ftll_protocol::canvas::{ChatPlace, Document, Ground, Intent, Len, Pin, Side, Spot, Value};

use super::compile::format_num;

pub fn write(doc: &Document) -> String {
    let mut out = String::new();
    let ground = match doc.ground {
        Ground::Graphite => "graphite",
        Ground::Drift => "drift",
        Ground::Field => "field",
        Ground::None => "none",
    };
    let _ = writeln!(out, "ground {ground}");
    let _ = match doc.chat {
        ChatPlace::Dock { side, width } => writeln!(
            out,
            "chat {} w={}",
            if side == Side::Left { "left" } else { "right" },
            format_num(width)
        ),
        ChatPlace::Float { x, y, w, h } => {
            writeln!(
                out,
                "chat float at={},{} w={} h={}",
                len(x),
                len(y),
                len(w),
                len(h)
            )
        }
    };
    for d in &doc.defines {
        let _ = writeln!(out, "define {}({})", d.name, d.params.join(", "));
        for line in d.source.lines() {
            let _ = writeln!(out, "  {line}");
        }
        let _ = writeln!(out, "end");
    }
    for node in &doc.nodes {
        let _ = write!(out, "{} = {}", node.id, node.kind);
        let block = crate::catalog::block(&node.kind);
        for (k, t) in node.text.iter().enumerate() {
            let slot = block.and_then(|b| b.slots.get(k));
            match slot.and_then(|s| node.props.get(*s)) {
                Some(v) => {
                    let _ = write!(out, " {}", value(v));
                }
                None => {
                    let _ = write!(out, " {}", quote(t));
                }
            }
        }
        match &node.act {
            // A decide chip names its entry in its slot; an option or a whatif by `entry=`.
            Some(Intent::Decide { entry, option }) if node.kind == "decide" => {
                let _ = write!(out, " {entry}");
                if let Some(o) = option {
                    let _ = write!(out, " option={o}");
                }
            }
            Some(Intent::Decide { entry, option }) => {
                let _ = write!(out, " entry={entry}");
                if let Some(o) = option {
                    let _ = write!(out, " pick={o}");
                }
            }
            Some(Intent::Open { source, id }) => {
                let _ = write!(out, " {}:{id}", source.name());
            }
            _ => {}
        }
        for (name, v) in &node.props {
            let is_slot = block.is_some_and(|b| b.slots.contains(&name.as_str()));
            if !is_slot {
                let _ = write!(out, " {name}={}", value(v));
            }
        }
        out.push('\n');
    }
    out
}

fn quote(s: &str) -> String {
    format!(
        "\"{}\"",
        s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")
    )
}

fn len(l: Len) -> String {
    match l {
        Len::Pt(v) => format_num(v),
        Len::Pct(v) => format!("{}%", format_num(v)),
    }
}

/// One value as a line writes it.
pub(crate) fn value(v: &Value) -> String {
    match v {
        Value::Num(n) => format_num(*n),
        Value::Pt(n) => format_num(*n),
        Value::Pct(n) => format!("{}%", format_num(*n)),
        Value::Ms(n) => format!("{}ms", format_num(*n)),
        Value::Deg(n) => format!("{}deg", format_num(*n)),
        Value::Bool(b) => b.to_string(),
        Value::Text(t) => quote(t),
        Value::Word(w) => w.clone(),
        Value::Pair(p) => format!("{},{}", value(&p.0), value(&p.1)),
        Value::Ref(r) => {
            let spot = match r.spot {
                Spot::Along(a) => format!("{}%", format_num(a * 100.0)),
                Spot::Pin(p) => match p {
                    Pin::Tl => "tl",
                    Pin::T => "t",
                    Pin::Tr => "tr",
                    Pin::L => "l",
                    Pin::C => "c",
                    Pin::R => "r",
                    Pin::Bl => "bl",
                    Pin::B => "b",
                    Pin::Br => "br",
                }
                .to_owned(),
            };
            if r.dx == 0.0 && r.dy == 0.0 {
                format!("{}:{spot}", r.node)
            } else {
                format!("{}:{spot}+{},{}", r.node, format_num(r.dx), format_num(r.dy))
            }
        }
        Value::Live(b) => format!("@{}:{}.{}", b.source.name(), b.id, b.field),
        Value::Expr(e) => format!("{{{e}}}"),
        Value::List(items) => items.iter().map(value).collect::<Vec<_>>().join(","),
        Value::Unknown => "none".into(),
    }
}
