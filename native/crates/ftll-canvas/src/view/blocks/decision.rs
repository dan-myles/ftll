//! The decision interface's blocks (Addendum 2): an option with what it changes, a whatif the
//! person drags to preview, what happens if they wait, the trail of what was decided, the calm
//! line, and the tag a decision out of focus waits as. Every commit goes through `act`.

use std::time::Instant;

use ftll_design::theme::brand::{self, Palette};
use ftll_design::theme::{Texture, dither, mix, radius, space, text, wallpaper};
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

fn words(cx: &Ctx<'_>, node: &Node, name: &str) -> Option<String> {
    match node.props.get(name) {
        Some(Value::Text(t) | Value::Word(t)) => Some(t.clone()),
        Some(Value::Live(b)) => cx
            .live
            .text(b)
            .or_else(|| cx.live.number(b).map(crate::lang::format_num)),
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
        .min_h(36.0)
        .shrink()
        .px(space::X4)
        .py(space::X2)
        .center()
        .radius(radius::pill(36.0));
    let (base, colour) = if shown.primary {
        (base.fill(ink), p.background)
    } else {
        (base.border(1.0, mix(p.border, p.foreground, 0.25)), p.foreground)
    };
    // Keep the queue's entire answer visible even in a narrow comparison.
    let answer = text::para(th, shown.words, brand::geist(14., 540., 20.))
        .shrink()
        .wrap_anywhere()
        .align(rune::Align::Center)
        .color(colour);
    ftll_design::theme::motion::press(base.child(answer))
}

fn delta(cx: &Ctx<'_>, p: &Palette, key: &str, value: String) -> El {
    let label = match key {
        "time" => "Time",
        "cost" => "Cost",
        "risk" => "Risk",
        "waits" => "Waits",
        "load" => "Load",
        "data" => "Data",
        _ => key,
    };
    row()
        .w_full()
        .gap(space::X2)
        .child(
            text::line(cx.theme, label, text::CAPTION)
                .color(p.muted_foreground)
                .w(space::X12),
        )
        .child(
            text::para(cx.theme, value, text::UI)
                .shrink()
                .wrap_anywhere()
                .color(p.foreground),
        )
}

/// An option card: its title, what it changes, whether it can be undone, why, and its confirm.
pub(crate) fn option<S: 'static>(
    cx: &Ctx<'_>,
    node: &Node,
    revision: u64,
    armed_at: Instant,
    on_effect: fn(&mut S, Effect),
    width: f32,
    delta_rows: usize,
) -> El {
    let th = cx.theme;
    let p = brand::palette(th);
    let undo = super::word(node, "undo");
    let recommended = cx.primary == Some(&node.id);
    let (reversal, ink) = match undo {
        Some("undoable") => ("Can undo", p.sage),
        Some("costly") => ("Costly to undo", p.muted_foreground),
        Some("one-way") => ("Cannot undo", p.destructive),
        _ => ("", p.muted_foreground),
    };
    let why = super::slot(cx, node, 1);
    let mut card = wallpaper::glass_panel(th, wallpaper::Glass::Frosted, col(), brand::RADIUS_CARD);
    if recommended {
        // A fine copper edge and a few rows of print, clear of the title.
        let band = dither::Spec {
            lo: p.sage,
            hi: p.copper,
            ..dither::Spec::field(th, cx.seed(node))
                .place(dither::Place::Canvas)
                .fade(0.15)
                .intensity(0.65)
        };
        card = card
            .border_gradient(1., p.copper.alpha(0.62), p.copper.alpha(0.16))
            .children((th.texture != Texture::Off).then(|| {
                dither::slot(th, cx.slot_id(node), band)
                    .absolute(0., 0.)
                    .w_full()
                    .h(space::X4)
            }));
    }
    card = card
        .w(width)
        .gap(space::X3)
        .padding(space::X4)
        .child(
            col()
                .gap(space::X1)
                .child(
                    text::para(th, super::slot(cx, node, 0), brand::geist(16., 540., 24.))
                        .wrap_anywhere()
                        .color(p.foreground),
                )
                .children((!why.is_empty()).then(|| {
                    text::para(th, why, text::UI)
                        .wrap_anywhere()
                        .color(p.muted_foreground)
                })),
        )
        .child(
            col()
                .gap(space::X1)
                .min_h(
                    delta_rows as f32 * text::UI.line_height
                        + delta_rows.saturating_sub(1) as f32 * space::X1,
                )
                .children(
                    crate::catalog::DELTAS
                        .iter()
                        .filter_map(|key| words(cx, node, key).map(|value| delta(cx, p, key, value))),
                ),
        )
        .child(
            row()
                .flex_wrap()
                .gaps(space::X1, space::X2)
                .justify_between()
                .child(text::line(th, reversal, text::CAPTION).color(ink))
                .children(recommended.then(|| text::line(th, "Iris's pick", text::CAPTION).color(p.copper))),
        );
    if let Some(mut shown) = crate::act::chip(node, cx.queue) {
        shown.primary = recommended;
        let amber = matches!(node.act, Some(ftll_protocol::canvas::Intent::Decide { .. }));
        let (node, queue) = (node.clone(), cx.queue.to_vec());
        let confirm = chip_el(cx, shown, amber).on_press(move |s: &mut S| {
            if let Some(effect) = crate::act::press(&node, revision, &queue, Instant::now() >= armed_at) {
                on_effect(s, effect);
            }
        });
        card = card.child(confirm.w_full());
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
    let (steps, show): (Vec<String>, Vec<String>) = list(node, "stops")
        .into_iter()
        .map(|stop| match stop.split_once(':') {
            Some((value, projection)) => (value.trim().to_owned(), projection.trim().to_owned()),
            None => (stop, String::new()),
        })
        .unzip();
    let n = steps.len().max(1);
    let step = step.min(n - 1);
    let track_w = width.max(1.);
    let spacing = track_w / n.saturating_sub(1).max(1) as f32;
    let x = step as f32 * spacing;
    let title = super::slot(cx, node, 0);
    let dense = spacing < space::X10;
    let id: NodeId = node.id.clone();
    let pick = move |x: f32| -> usize {
        let share = (x / track_w).clamp(0.0, 1.0);
        (share * (n - 1) as f32).round() as usize
    };
    let drag_id = id.clone();
    let track = el()
        .key(format!("canvas.{}.track", node.id))
        .role("slider")
        .label(title.clone())
        .w(track_w)
        .h(28.0)
        .hit()
        .cursor(rune::Cursor::ResizeColumn)
        .child(el().absolute(0., 13.).w(track_w).h(2.).fill(p.input))
        .child(el().absolute(0., 13.).w(x).h(2.).fill(p.copper))
        .children((0..n).filter(|k| !dense || *k == 0 || *k == n - 1).map(|k| {
            let ink = if k <= step { p.copper } else { p.muted_foreground };
            el().absolute(k as f32 * spacing - 1., 9.).size(2., 10.).fill(ink)
        }))
        .child(
            el().key(format!("canvas.{}.handle", node.id))
                .absolute(x - 9., 5.)
                .size(18., 18.)
                .radius(radius::pill(18.))
                .fill(p.copper)
                .center()
                .child(el().size(6., 6.).radius(radius::pill(6.)).fill(p.background))
                .motion(ftll_design::theme::motion::SNAP),
        )
        .on_drag(move |s: &mut S, d: &mut rune::Drag, _tx: &mut Tx| {
            on_local(
                s,
                Local::Step {
                    node: drag_id.clone(),
                    step: pick(d.x),
                },
            );
        });
    // Each label owns the region halfway to the next tick, just like a drag.
    let labels = if dense {
        text::clipped(th, steps.get(step).cloned().unwrap_or_default(), text::CAPTION)
            .w(track_w)
            .align(rune::Align::Center)
            .color(p.copper)
    } else {
        row()
            .w(track_w)
            .children(steps.iter().enumerate().map(|(k, label)| {
                let (w, align) = if n == 1 {
                    (track_w, rune::Align::Start)
                } else if k == 0 {
                    (spacing / 2., rune::Align::Start)
                } else if k == n - 1 {
                    (spacing / 2., rune::Align::End)
                } else {
                    (spacing, rune::Align::Center)
                };
                let id = id.clone();
                text::clipped(th, label, text::CAPTION)
                    .w(w)
                    .align(align)
                    .color(if k == step { p.copper } else { p.muted_foreground })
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
            }))
    };
    let mut out = col()
        .w(width)
        .gap(space::X3)
        .child(text::para(th, title, brand::geist(16., 540., 24.)).color(p.foreground))
        .child(col().child(track).child(labels))
        .children(show.get(step).filter(|t| !t.is_empty()).map(|projection| {
            ftll_design::theme::motion::words(
                th,
                text::para(th, projection, brand::geist(20., 460., 28.))
                    .wrap_anywhere()
                    .key(format!("canvas.{}.show.{step}", node.id))
                    .color(p.foreground),
            )
        }));
    if let Some(mut shown) = crate::act::confirm_chip(node, step, cx.queue) {
        shown.primary = cx.primary == Some(&node.id);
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
    let title = super::slot(cx, node, 0);
    let outcome = super::slot(cx, node, 1);
    let by = words(cx, node, "by").filter(|v| !v.is_empty());
    col()
        .gap(space::X1)
        .child(
            row()
                .center_y()
                .flex_wrap()
                .gaps(space::X1, space::X2)
                .child(
                    text::para(th, title, text::CAPTION)
                        .shrink()
                        .color(if by.is_some() {
                            p.muted_foreground
                        } else {
                            p.signal
                        }),
                )
                .children(
                    by.map(|time| text::para(th, format!("by {time}"), text::UI_STRONG).color(p.signal)),
                ),
        )
        .children((!outcome.is_empty()).then(|| {
            text::para(th, outcome, text::READ)
                .wrap_anywhere()
                .color(p.foreground)
        }))
}

/// Who waits on the decision, and on what.
pub(crate) fn waiting_on(cx: &Ctx<'_>, node: &Node) -> El {
    let th = cx.theme;
    let p = brand::palette(th);
    let what = match node.props.get("what") {
        Some(Value::Live(b)) => cx
            .live
            .text(b)
            .or_else(|| cx.live.number(b).map(crate::lang::format_num)),
        _ => node.text.get(1).cloned(),
    };
    row()
        .gap(space::X2)
        .child(text::line(th, node.text.first().cloned().unwrap_or_default(), text::UI).color(p.foreground))
        .children(what.filter(|w| !w.is_empty()).map(|what| {
            text::line(th, format!("waiting on {what}"), text::CAPTION).color(p.muted_foreground)
        }))
}

/// Earlier decisions, newest last, each as written: when, what, why.
pub(crate) fn decided(cx: &Ctx<'_>, node: &Node) -> El {
    let th = cx.theme;
    let p = brand::palette(th);
    let items = list(node, "items");
    // Keep the full trail in one paragraph on crowded canvases instead of building
    // two text nodes and a row per entry.
    if items.len() * cx.index.len() > 600 {
        return text::para(th, items.join("\n"), text::UI)
            .wrap_anywhere()
            .color(p.muted_foreground);
    }
    // Both "14:52 kept ..." and "Yesterday: kept ..." have a short lead-in.
    fn parts(item: &str) -> Option<(&str, &str)> {
        item.split_once(' ').filter(|(lead, _)| {
            let clock = lead.split_once(':').is_some_and(|(h, m)| {
                (1..=2).contains(&h.len())
                    && m.len() == 2
                    && h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit())
            });
            clock || (lead.ends_with(':') && lead.chars().count() <= 12)
        })
    }
    let timed = items.iter().any(|item| parts(item).is_some());
    let latest = items.len().saturating_sub(1);
    col()
        .gap(space::X2)
        .children(items.into_iter().enumerate().map(|(i, item)| {
            let (when, what) = parts(&item).unwrap_or(("", &item));
            let ink = if i == latest {
                p.foreground
            } else {
                p.muted_foreground
            };
            row()
                .gap(space::X3)
                .children(timed.then(|| {
                    text::para(th, when.trim_end_matches(':'), text::CAPTION)
                        .w(76.)
                        .wrap_anywhere()
                        .color(p.muted_foreground)
                }))
                .child(text::para(th, what, text::UI).wrap_anywhere().shrink().color(ink))
        }))
}

/// Nothing needs deciding: one calm line, and what would change that.
pub(crate) fn calm(cx: &Ctx<'_>, node: &Node) -> El {
    let th = cx.theme;
    let p = brand::palette(th);
    let watch = super::slot(cx, node, 1);
    let align = if super::word(node, "pin") == Some("c") {
        rune::Align::Center
    } else {
        rune::Align::Start
    };
    col()
        .gap(space::X2)
        .child(
            text::para(th, super::slot(cx, node, 0), text::SHEET_TITLE)
                .align(align)
                .color(p.foreground),
        )
        .children((!watch.is_empty()).then(|| {
            text::para(th, watch, text::READ)
                .align(align)
                .color(p.muted_foreground)
        }))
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
