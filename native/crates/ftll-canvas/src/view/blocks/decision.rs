//! The decision interface's blocks (Addendum 2): an option with what it changes, a whatif the
//! person drags to preview, what happens if they wait, the trail of what was decided, the calm
//! line, and the tag a decision out of focus waits as. Every commit goes through `act`.

use std::time::Instant;

use ftll_design::theme::brand::{self, Palette};
use ftll_design::theme::{mix, radius, space, text};
use ftll_protocol::canvas::{Node, NodeId, Value};
use rune::{El, Tx, col, el, row};

use crate::act::{Chip, Effect};
use crate::view::{Ctx, Local};

fn list(node: &Node, name: &str) -> Vec<String> {
    match node.props.get(name) {
        Some(Value::List(items)) => items
            .iter()
            .filter_map(|v| match v {
                Value::Text(t) | Value::Word(t) => Some(t.clone()),
                Value::Num(n) => Some(crate::lang::format_num(*n)),
                _ => None,
            })
            .collect(),
        Some(Value::Text(t)) => vec![t.clone()],
        _ => Vec::new(),
    }
}

fn words(node: &Node, name: &str) -> Option<String> {
    match node.props.get(name) {
        Some(Value::Text(t) | Value::Word(t)) => Some(t.clone()),
        _ => None,
    }
}

/// A chip's element: filled for the one default, a hairline otherwise. A decision's fill is
/// amber, which means waiting on you.
pub(crate) fn chip_el(cx: &Ctx<'_>, shown: Chip, amber: bool) -> El {
    let th = cx.theme;
    let p = brand::palette(th);
    let ink = if amber { p.signal } else { p.copper };
    let base = row()
        .role("button")
        .label(shown.words.clone())
        .focusable(true)
        .hit()
        .h(36.0)
        .px(space::X5)
        .center_y()
        .radius(radius::pill(36.0));
    let base = if shown.primary {
        base.fill(ink)
            .child(text::line(th, shown.words, brand::geist(14., 560., 20.)).color(p.background))
    } else {
        base.border(1.0, mix(p.border, p.foreground, 0.25))
            .child(text::line(th, shown.words, brand::geist(14., 520., 20.)).color(p.foreground))
    };
    ftll_design::theme::motion::press(base)
}

fn undo_line(cx: &Ctx<'_>, p: &Palette, undo: Option<String>) -> El {
    let (label, ink) = match undo.as_deref() {
        Some("undoable") => ("Undoable", p.live),
        Some("costly") => ("Costly to undo", p.muted_foreground),
        Some("oneway") => ("One way", p.destructive),
        _ => ("", p.muted_foreground),
    };
    text::line(cx.theme, label, text::CAPTION).color(ink)
}

/// One `key:value` delta as a row: the key quiet, the change in ink.
fn delta(cx: &Ctx<'_>, p: &Palette, item: &str) -> El {
    let (key, value) = item.split_once(':').unwrap_or(("", item));
    row()
        .w_full()
        .gap(space::X3)
        .child(
            text::line(cx.theme, key.to_owned(), text::CAPTION)
                .color(p.muted_foreground)
                .w(64.0),
        )
        .child(text::line(cx.theme, value.to_owned(), text::UI).color(p.foreground))
}

/// An option card: its title, what it changes, whether it can be undone, why, and its confirm.
pub(crate) fn option<S: 'static>(
    cx: &Ctx<'_>,
    node: &Node,
    revision: u64,
    armed_at: Instant,
    on_effect: fn(&mut S, Effect),
    width: f32,
) -> El {
    let th = cx.theme;
    let p = brand::palette(th);
    let recommended = matches!(node.props.get("recommended"), Some(Value::Bool(true)));
    let mut card = col()
        .w(width)
        .gap(space::X2)
        .padding(space::X5)
        .radius(brand::RADIUS_CARD)
        .fill(p.card.alpha(0.94))
        .border(
            1.0,
            if recommended {
                p.copper.alpha(0.7)
            } else {
                p.border
            },
        )
        .child(
            text::para(
                th,
                node.text.first().cloned().unwrap_or_default(),
                brand::geist(16., 540., 24.),
            )
            .color(p.foreground),
        )
        .children(list(node, "deltas").iter().map(|d| delta(cx, p, d)))
        .child(undo_line(cx, p, words(node, "undo")))
        .children(words(node, "why").map(|why| text::para(th, why, text::CAPTION).color(p.muted_foreground)));
    if recommended {
        card = card.child(text::line(th, "Iris recommends this", text::CAPTION).color(p.copper));
    }
    if let Some(shown) = crate::act::chip(node, cx.queue) {
        let amber = matches!(node.act, Some(ftll_protocol::canvas::Intent::Decide { .. }));
        let (node, queue) = (node.clone(), cx.queue.to_vec());
        let confirm = chip_el(cx, shown, amber).on_press(move |s: &mut S| {
            if let Some(effect) = crate::act::press(&node, revision, &queue, Instant::now() >= armed_at) {
                on_effect(s, effect);
            }
        });
        card = card.child(row().pt(space::X2).child(confirm));
    }
    card
}

/// A whatif: the steps to drag across, Iris's projection at the step shown, and a confirm that
/// answers the queue at that step. The drag only moves the step, in this app.
pub(crate) fn whatif<S: 'static>(
    cx: &Ctx<'_>,
    node: &Node,
    step: usize,
    armed_at: Instant,
    on_effect: fn(&mut S, Effect),
    on_local: fn(&mut S, Local),
    width: f32,
) -> El {
    let th = cx.theme;
    let p = brand::palette(th);
    let steps = list(node, "steps");
    let show = list(node, "show");
    let n = steps.len().max(1);
    let step = step.min(n - 1);
    let track_w = width;
    let id: NodeId = node.id.clone();
    let pick = move |x: f32| -> usize {
        let share = (x / track_w).clamp(0.0, 1.0);
        (share * (n - 1) as f32).round() as usize
    };
    let drag_id = id.clone();
    let track = el()
        .key(format!("canvas.{}.track", node.id))
        .role("slider")
        .label(node.text.first().cloned().unwrap_or_default())
        .w(track_w)
        .h(28.0)
        .hit()
        .cursor(rune::Cursor::ResizeColumn)
        .child(el().absolute(0.0, 13.0).w(track_w).h(2.0).fill(p.border))
        .children((0..n).map(|k| {
            let x = if n > 1 {
                k as f32 / (n - 1) as f32 * track_w
            } else {
                0.0
            };
            el().absolute(x - 1.0, 9.0)
                .w(2.0)
                .h(10.0)
                .fill(p.muted_foreground)
        }))
        .child({
            let x = if n > 1 {
                step as f32 / (n - 1) as f32 * track_w
            } else {
                0.0
            };
            el().key(format!("canvas.{}.handle", node.id))
                .absolute(x - 9.0, 5.0)
                .w(18.0)
                .h(18.0)
                .radius(radius::pill(18.0))
                .fill(p.copper)
                .motion(ftll_design::theme::motion::SNAP)
        })
        .on_drag(move |s: &mut S, d: &mut rune::Drag, _tx: &mut Tx| {
            on_local(
                s,
                Local::Step {
                    node: drag_id.clone(),
                    step: pick(d.x),
                },
            );
        });
    let labels = row()
        .w(track_w)
        .children(steps.iter().enumerate().map(|(k, label)| {
            let ink = if k == step {
                p.foreground
            } else {
                p.muted_foreground
            };
            let id = id.clone();
            text::line(th, label.clone(), text::CAPTION)
                .color(ink)
                .grow(1.0)
                .hit()
                .on_press(move |s: &mut S| {
                    on_local(
                        s,
                        Local::Step {
                            node: id.clone(),
                            step: k,
                        },
                    )
                })
        }));
    let mut out = col()
        .w(width)
        .gap(space::X3)
        .child(
            text::line(
                th,
                node.text.first().cloned().unwrap_or_default(),
                brand::geist(16., 540., 24.),
            )
            .color(p.foreground),
        )
        .child(track)
        .child(labels)
        .children(show.get(step).map(|projection| {
            ftll_design::theme::motion::words(
                th,
                text::line(th, projection.clone(), brand::pixel(28., 400., 36.))
                    .key(format!("canvas.{}.show.{step}", node.id))
                    .color(p.foreground),
            )
        }));
    if let Some(shown) = crate::act::confirm_chip(node, step, cx.queue) {
        let (node, queue) = (node.clone(), cx.queue.to_vec());
        out = out.child(
            row()
                .pt(space::X2)
                .child(chip_el(cx, shown, true).on_press(move |s: &mut S| {
                    if let Some(effect) = crate::act::confirm(&node, step, &queue, Instant::now() >= armed_at)
                    {
                        on_effect(s, effect);
                    }
                })),
        );
    }
    out
}

/// What happens if the person waits, and by when: amber, because it waits on them.
pub(crate) fn deadline(cx: &Ctx<'_>, node: &Node) -> El {
    let th = cx.theme;
    let p = brand::palette(th);
    row()
        .gap(space::X3)
        .center_y()
        .child(el().w(8.0).h(8.0).radius(radius::pill(8.0)).fill(p.signal))
        .child(
            text::para(th, node.text.first().cloned().unwrap_or_default(), text::UI)
                .color(p.foreground)
                .grow(1.0)
                .shrink(),
        )
        .children(
            words(node, "by").map(|by| text::line(th, format!("by {by}"), text::CAPTION).color(p.signal)),
        )
}

/// Earlier decisions, newest last, each with why.
pub(crate) fn decided(cx: &Ctx<'_>, node: &Node) -> El {
    let th = cx.theme;
    let p = brand::palette(th);
    col()
        .gap(space::X1)
        .children(list(node, "items").into_iter().map(|item| {
            let (what, why) = item.split_once(':').unwrap_or((item.as_str(), ""));
            row()
                .gap(space::X2)
                .child(text::line(th, what.to_owned(), text::CAPTION).color(p.foreground))
                .children(
                    (!why.is_empty())
                        .then(|| text::line(th, why.to_owned(), text::CAPTION).color(p.muted_foreground)),
                )
        }))
}

/// Nothing needs deciding: one calm line, and what would change that.
pub(crate) fn calm(cx: &Ctx<'_>, node: &Node) -> El {
    let th = cx.theme;
    let p = brand::palette(th);
    col()
        .gap(space::X1)
        .child(
            text::para(
                th,
                node.text.first().cloned().unwrap_or_default(),
                brand::geist(20., 460., 28.),
            )
            .color(p.foreground),
        )
        .children(
            node.text
                .get(1)
                .filter(|t| !t.is_empty())
                .map(|watch| text::para(th, watch.clone(), text::CAPTION).color(p.muted_foreground)),
        )
}

/// A decision out of focus, waiting as a small tag; pressing brings it forward.
pub(crate) fn waiting<S: 'static>(cx: &Ctx<'_>, node: &Node, on_local: fn(&mut S, Local)) -> El {
    let th = cx.theme;
    let p = brand::palette(th);
    let id = node.id.clone();
    let label = node
        .text
        .first()
        .cloned()
        .unwrap_or_else(|| "Another decision".into());
    row()
        .role("button")
        .label(format!("Bring forward: {label}"))
        .focusable(true)
        .hit()
        .h(28.0)
        .px(space::X3)
        .center_y()
        .radius(radius::pill(28.0))
        .border(1.0, p.border)
        .child(text::line(th, label, text::CAPTION).color(p.muted_foreground))
        .on_press(move |s: &mut S| on_local(s, Local::Focus(id.clone())))
}
