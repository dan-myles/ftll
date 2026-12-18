//! One drawer per block in the catalog, dispatched by its name in [`draw`]. Every colour, type
//! style and material is a design token. A new block is an entry in `catalog::BLOCKS`, a drawer
//! in a file here, and its arm in [`draw`].

mod chart;
mod chips;
mod circle;
pub(crate) mod decision;
pub(super) mod dial;
mod grains;
pub(super) mod graph;
mod image;
mod line;
pub(super) mod path;
mod slabs;
pub(super) mod spark;
mod strand;
mod timeline;

pub use strand::DRAW_SECONDS;

use ftll_design::theme::brand::{self, Palette};
use ftll_design::theme::{Theme, radius, space, text};
use ftll_protocol::canvas::{Node, Value};
use rune::{El, TextStyle, col, el, row};

use super::layout::Geom;
use super::{Ctx, Motion};
use crate::catalog;

/// A tone's colour.
pub fn tone(th: &Theme, p: &Palette, name: Option<&str>, default: rune::Color) -> rune::Color {
    match name {
        Some("ink") => p.foreground,
        Some("muted") => p.muted_foreground,
        Some("faint") => p.faint_foreground,
        Some("silver") => p.silver,
        Some("copper") => p.copper,
        Some("sage") => p.sage,
        Some("live") => p.live,
        Some("fail") => p.destructive,
        Some("ok") => th.ok,
        _ => default,
    }
}

pub(super) fn word<'a>(node: &'a Node, name: &str) -> Option<&'a str> {
    match node.props.get(name) {
        Some(Value::Word(w)) => Some(w),
        _ => None,
    }
}

pub fn style(name: Option<&str>, default: TextStyle) -> TextStyle {
    match name {
        Some("display") => text::DISPLAY,
        Some("title") => brand::geist(22., 460., 30.),
        Some("heading") => brand::geist(16., 520., 24.),
        Some("body") => text::READ,
        Some("label") => text::UI,
        Some("caption") => text::CAPTION,
        Some("figure") => brand::pixel(28., 400., 36.),
        Some("mono") => text::CODE,
        _ => default,
    }
}

/// The words in positional slot `k`: live when bound, else as written.
pub(super) fn slot(cx: &Ctx<'_>, node: &Node, k: usize) -> String {
    let block = catalog::block(&node.kind);
    let name = block.and_then(|b| b.slots.get(k));
    match name.and_then(|n| node.props.get(*n)) {
        Some(Value::Live(b)) => cx
            .live
            .text(b)
            .or_else(|| cx.live.number(b).map(crate::lang::format_num))
            .unwrap_or_default(),
        Some(Value::Text(t)) => t.clone(),
        _ => node.text.get(k).cloned().unwrap_or_default(),
    }
}

/// A block's element, sized and placed by the caller. `None` for blocks drawn elsewhere (a
/// strand paints across the whole canvas).
pub fn draw(cx: &Ctx<'_>, node: &Node, g: &Geom, m: &Motion) -> Option<El> {
    let th = cx.theme;
    let p = brand::palette(th);
    let ink = tone(th, p, word(node, "tone"), p.foreground);
    let e = match node.kind.as_str() {
        "text" => {
            let s = style(word(node, "style"), text::READ);
            let words = slot(cx, node, 0);
            let t = if g.rect[2] > 0.0 {
                text::para(th, words, s).align(centred(node))
            } else {
                text::line(th, words, s)
            };
            t.color(ink)
        }
        "label" => centre_items(node, col().gap(2.0))
            .child(
                text::line(
                    th,
                    slot(cx, node, 0),
                    style(word(node, "style"), brand::geist(16., 520., 24.)),
                )
                .color(ink),
            )
            .children(
                Some(slot(cx, node, 1))
                    .filter(|s| !s.is_empty())
                    .map(|note| text::line(th, note, text::CAPTION).color(p.muted_foreground)),
            ),
        "tag" => {
            let ink = tone(th, p, word(node, "tone"), p.copper);
            row()
                .h(30.0)
                .px(space::X4)
                .center_y()
                .radius(radius::pill(30.0))
                .fill(ink)
                .child(text::line(th, slot(cx, node, 0), brand::geist(14., 540., 20.)).color(p.background))
        }
        "metric" => {
            let mut value = slot(cx, node, 1);
            // A share (0-1) shown with `unit="%"` reads as a percent: 0.82 is 82%.
            if let (Some(Value::Live(b)), Some(Value::Text(unit))) =
                (node.props.get("value"), node.props.get("unit"))
                && unit.starts_with('%')
                && catalog::unit(b.source, &b.field) == catalog::SHARE
                && let Some(share) = cx.live.number(b)
            {
                value = crate::lang::format_num((share * 100.0).round());
            }
            let metric = col()
                .gap(4.0)
                .child(text::line(th, slot(cx, node, 0), text::CAPTION).color(p.muted_foreground));
            if value.is_empty() && matches!(node.props.get("value"), Some(Value::Live(_))) {
                return Some(
                    metric.child(text::line(th, "Not reported", text::UI).color(p.muted_foreground)),
                );
            }
            if let Some(Value::Text(unit)) = node.props.get("unit")
                && !value.is_empty()
            {
                // 92%, 40 GB: a percent sign hugs its number.
                if !unit.starts_with('%') {
                    value.push(' ');
                }
                value.push_str(unit);
            }
            metric.child(
                row()
                    .gap(space::X2)
                    .child(text::line(th, value, brand::pixel(30., 400., 38.)).color(ink))
                    .children(match node.props.get("delta") {
                        Some(Value::Text(d)) => Some(text::line(th, d.clone(), text::CAPTION).color(p.live)),
                        _ => None,
                    }),
            )
        }
        "panel" => {
            let glass_kind = match word(node, "glass") {
                Some("smoked") => ftll_design::theme::wallpaper::Glass::Smoked,
                Some("solid") => ftll_design::theme::wallpaper::Glass::Solid,
                _ => ftll_design::theme::wallpaper::Glass::Frosted,
            };
            ftll_design::theme::wallpaper::glass_panel(th, glass_kind, el(), brand::RADIUS_CARD)
        }
        "rect" => {
            let r = match word(node, "r") {
                Some("key") => brand::RADIUS_KEY,
                Some("sheet") => brand::RADIUS_SHEET,
                Some("pill") => radius::pill(g.rect[3]),
                _ => brand::RADIUS_CARD,
            };
            let mut e = el().radius(r);
            if let Some(fill) = word(node, "fill") {
                e = e.fill(tone(th, p, Some(fill), p.card));
            }
            if let Some(line) = word(node, "line") {
                e = e.border(1.0, tone(th, p, Some(line), p.border));
            }
            e
        }
        "field" => {
            let spec = ftll_design::theme::dither::Spec::field(th, cx.seed(node))
                .place(ftll_design::theme::dither::Place::Canvas)
                .intensity(match node.props.get("density") {
                    Some(Value::Num(d)) => d.clamp(0.05, 1.0),
                    _ => 0.6,
                })
                .reveal(
                    th,
                    if m.entering {
                        ftll_design::theme::motion::FIELD_REVEAL
                    } else {
                        0.0
                    },
                );
            ftll_design::theme::dither::slot(th, cx.slot_id(node), spec)
        }
        "say" | "decide" | "open" => chips::chip(cx, node, p)?,
        "deadline" => decision::deadline(cx, node),
        "decided" => decision::decided(cx, node),
        "waiting" => decision::waiting_on(cx, node),
        "calm" => decision::calm(cx, node),
        // A compare is its options, drawn in columns.
        "compare" => {
            let title = slot(cx, node, 0);
            return (!title.is_empty())
                .then(|| text::clipped(th, title, brand::geist(20., 510., 28.)).color(ink));
        }
        "strand" => return Some(strand::strand(cx, node, g, m)),
        "dial" => dial::dial(cx, node, g),
        "timeline" => timeline::timeline(cx, node, g),
        "slabs" => slabs::slabs(cx, node, g),
        "graph" => graph::graph(cx, node, g)?,
        "chart" => chart::chart(cx, node, g),
        "spark" => spark::spark(cx, node, g),
        "line" => line::line(cx, node, g),
        "circle" => circle::circle(cx, node, g),
        "path" => path::path(cx, node, g, m)?,
        "image" => image::image(cx, node),
        "grains" => grains::grains(cx, node, g, m),
        _ => return None,
    };
    Some(e)
}

/// How a block's words line up: centred when it hangs from a centre pin (t, c or b).
pub(crate) fn centred(node: &Node) -> rune::Align {
    if matches!(word(node, "pin"), Some("t" | "c" | "b")) {
        rune::Align::Center
    } else {
        rune::Align::Start
    }
}

/// `e` with its children centred across it when the block hangs from a centre pin.
fn centre_items(node: &Node, e: El) -> El {
    if centred(node) == rune::Align::Center {
        e.items_center()
    } else {
        e
    }
}

/// The box a block's words take, padded, for knocking grain out under them; `None` for blocks
/// without words. A content-sized block's box is estimated from its words.
pub fn words_box(node: &Node, g: &Geom) -> Option<[f32; 4]> {
    let longest = node.text.iter().map(|t| t.chars().count()).max().unwrap_or(8) as f32;
    let (w, h) = match node.kind.as_str() {
        "text" => (longest * 9.0, 32.0),
        "label" => (longest * 8.6, if node.text.len() > 1 { 46.0 } else { 26.0 }),
        "metric" => (longest.max(6.0) * 12.0, 76.0),
        "tag" => (longest * 8.0 + 36.0, 30.0),
        "say" | "decide" | "open" => (longest * 8.4 + 44.0, 36.0),
        "calm" => {
            let watch = node.text.get(1).is_some_and(|s| !s.is_empty()) || node.props.contains_key("watch");
            let extra = if watch {
                space::X2 + text::READ.line_height
            } else {
                0.
            };
            (longest * 9., text::SHEET_TITLE.line_height + extra)
        }
        "deadline" | "waiting" => (longest * 9.0, 52.0),
        "decided" => (360.0, 80.0),
        _ => return None,
    };
    let [x, y, gw, gh] = g.rect;
    let (w, h) = (if gw > 0.0 { gw } else { w }, if gh > 0.0 { gh } else { h });
    const PAD: f32 = 12.0;
    Some([x - PAD, y - PAD, w + PAD * 2.0, h + PAD * 2.0])
}

/// Whether `p` falls in one of `holes`.
pub(super) fn covered(holes: &[[f32; 4]], p: [f32; 2]) -> bool {
    holes
        .iter()
        .any(|[x, y, w, h]| p[0] >= *x && p[0] <= x + w && p[1] >= *y && p[1] <= y + h)
}

/// A strand's speed for `flow` 1, in shares of its length a second: calm. A bound count of work
/// (threads, runs) multiplies it, up to [`MAX_FLOW`] times; 0 holds it still.
pub const FLOW_UNIT: f32 = 0.035;
pub const MAX_FLOW: f32 = 6.0;
