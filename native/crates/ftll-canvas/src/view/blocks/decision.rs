//! The decision interface's blocks (Addendum 2): an option with what it changes, a whatif the
//! person drags to preview, what happens if they wait, the trail of what was decided, the calm
//! line, and the tag a decision out of focus waits as. Every commit goes through `act`.

use std::time::Instant;

use ftll_design::theme::brand::{self, Palette};
use ftll_design::theme::{Texture, dither, icon, mix, motion, radius, space, text, wallpaper};
use ftll_protocol::canvas::{Document, Intent, Node, NodeId, Value};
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
    chip_on(cx.theme, shown, amber)
}

/// [`chip_el`] from the theme alone, for the confirms by the conversation.
pub(crate) fn chip_on(th: &ftll_design::theme::Theme, shown: Chip, amber: bool) -> El {
    let p = brand::palette(th);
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
    let (base, colour) = if shown.primary && amber {
        (base.fill(p.signal_fill), p.signal_foreground)
    } else if shown.primary {
        (base.fill(p.copper), p.background)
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
    let confirm = crate::act::chip(node, cx.queue);
    let title = super::slot(cx, node, 0);
    let why = super::slot(cx, node, 1);
    let show_title = !title.is_empty()
        && confirm
            .as_ref()
            .is_none_or(|chip| chip.words.trim() != title.trim());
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
        .children((show_title || !why.is_empty()).then(|| {
            col()
                .gap(space::X1)
                .children(show_title.then(|| {
                    text::para(th, title, brand::geist(16., 540., 24.))
                        .wrap_anywhere()
                        .color(p.foreground)
                }))
                .children((!why.is_empty()).then(|| {
                    text::para(th, why, text::UI)
                        .wrap_anywhere()
                        .color(if show_title {
                            p.muted_foreground
                        } else {
                            p.foreground
                        })
                }))
        }))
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
    if let Some(mut shown) = confirm.filter(|_| !cx.docked) {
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
    // Values drive the preview. The person chooses between the outcomes.
    let stops = list(node, "stops");
    let projections: Vec<_> = stops
        .iter()
        .map(|s| {
            s.split_once(':')
                .map_or(s.as_str(), |(_, outcome)| outcome.trim())
        })
        .collect();
    let n = projections.len().max(1);
    let step = step.min(n - 1);
    let title = super::slot(cx, node, 0);
    let inset = space::X4.min(width / 8.);
    let track_w = (width - 2. * inset).max(1.);
    let cell = track_w / n as f32;
    // A wide control gives each stop a column under its tick. When the words no
    // longer fit, show the current projection in full and keep the whole travel.
    let dense = cell < 84.
        || projections
            .iter()
            .any(|s| s.chars().count() as f32 * 7. > cell * 2.);
    let end = if dense { 9. } else { cell / 2. };
    let travel = (track_w - end * 2.).max(1.);
    let spacing = travel / n.saturating_sub(1).max(1) as f32;
    let x = step as f32 * spacing;
    let id: NodeId = node.id.clone();
    let pick = move |x: f32| -> usize { ((x - end) / spacing).round().clamp(0., (n - 1) as f32) as usize };
    let drag_id = id.clone();
    let reduced = th.reduced_motion;
    let track = el()
        .key(format!("canvas.{}.track", node.id))
        .role("slider")
        .label(format!(
            "{title}, {}",
            projections.get(step).copied().unwrap_or_default()
        ))
        .w(track_w)
        .h(32.)
        .hit()
        .cursor(rune::Cursor::ResizeColumn)
        .child(el().absolute(end, 15.).w(travel).h(2.).fill(p.input))
        .child(motion::moves(
            el().key(format!("canvas.{}.progress", node.id))
                .absolute(end, 15.)
                .w(x)
                .h(2.)
                .fill(p.copper),
        ))
        .children((0..n).filter(|k| !dense || *k == 0 || *k == n - 1).map(|k| {
            let ink = if k <= step { p.copper } else { p.sage };
            el().absolute(end + k as f32 * spacing - 3., 13.)
                .size(6., 6.)
                .radius(radius::pill(6.))
                .fill(ink)
        }))
        .child(motion::moves(
            el().key(format!("canvas.{}.handle", node.id))
                .absolute(end + x - 9., 7.)
                .size(18., 18.)
                .radius(radius::pill(18.))
                .fill(p.copper)
                .center()
                .child(el().size(6., 6.).radius(radius::pill(6.)).fill(p.background)),
        ))
        .on_drag(move |s: &mut S, d: &mut rune::Drag, tx: &mut Tx| {
            // Rune otherwise applies drag moves immediately, bypassing the thumb's spring.
            if !reduced {
                tx.animated();
            }
            on_local(
                s,
                Local::Step {
                    node: drag_id.clone(),
                    step: pick(d.x),
                },
            );
        });
    let labels = if dense {
        motion::words(
            th,
            text::para(th, projections.get(step).copied().unwrap_or_default(), text::READ)
                .key(format!("canvas.{}.show.{step}", node.id))
                .w(track_w)
                .wrap_anywhere()
                .align(rune::Align::Center)
                .color(p.foreground),
        )
    } else {
        row()
            .w(track_w)
            .children(projections.iter().enumerate().map(|(k, label)| {
                let id = id.clone();
                // Keep paired readings together, such as "Forge 84%, atlas 30%".
                let words = text::para(th, label.replacen(", ", ",\n", 1), text::CAPTION)
                    .wrap_anywhere()
                    .align(rune::Align::Center)
                    .color(if k == step { p.copper } else { p.muted_foreground });
                motion::moves(
                    col()
                        .key(format!("canvas.{id}.stop.{k}"))
                        .w(cell)
                        .px(space::X1)
                        .child(words)
                        .hit()
                        .on_press(move |s: &mut S| {
                            on_local(
                                s,
                                Local::Step {
                                    node: id.clone(),
                                    step: k,
                                },
                            )
                        }),
                )
            }))
    };
    let mut out = wallpaper::glass_panel(th, wallpaper::Glass::Frosted, col(), brand::RADIUS_CARD)
        .w(width)
        .padding(inset)
        .gap(space::X2)
        .child(text::para(th, title, brand::geist(16., 540., 24.)).color(p.foreground))
        .child(col().child(track).child(labels));
    if let Some(mut shown) = crate::act::confirm_chip(node, step, cx.queue).filter(|_| !cx.docked) {
        shown.primary = cx.primary == Some(&node.id);
        let (node, queue) = (node.clone(), cx.queue.to_vec());
        out = out.child(
            row()
                .pt(space::X2)
                .justify_center()
                .child(chip_el(cx, shown, true).on_press(move |s: &mut S| {
                    if let Some(effect) = crate::act::confirm(&node, step, &queue, Instant::now() >= armed_at)
                    {
                        on_effect(s, effect);
                    }
                })),
        );
    }
    if reduced { out.instant_changes() } else { out }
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
                .children(by.map(|time| {
                    let time = text::para(th, format!("by {time}"), text::UI_STRONG).color(p.signal);
                    if th.dark {
                        time
                    } else {
                        time.px(space::X1).fill(th.signal_wash)
                    }
                })),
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
    let who = super::slot(cx, node, 0);
    let what = super::slot(cx, node, 1);
    row()
        .center_y()
        .gap(space::X2)
        .child(ftll_design::parts::mark_in(ftll_design::Status::Waiting, p.sage))
        .child(
            col()
                .shrink()
                .child(
                    text::para(th, who, text::UI_STRONG)
                        .wrap_anywhere()
                        .color(p.foreground),
                )
                .children((!what.is_empty()).then(|| {
                    text::para(th, format!("Waiting on {what}"), text::CAPTION)
                        .wrap_anywhere()
                        .color(p.muted_foreground)
                })),
        )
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
    let align = super::centred(node);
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

/// Prefer the queue's question to a bare entry key or an untitled comparison.
fn waiting_label(cx: &Ctx<'_>, doc: &Document, node: &Node) -> String {
    let title = super::slot(cx, node, 0);
    if node.kind != "decide" && !title.trim().is_empty() {
        return title;
    }
    let choice = if node.kind == "compare" {
        doc.nodes
            .iter()
            .find(|n| n.kind == "option" && n.id.parent().as_ref() == Some(&node.id))
    } else {
        Some(node)
    };
    if let Some(Intent::Decide { entry, .. }) = choice.and_then(|n| n.act.as_ref())
        && let Some(item) = cx.queue.iter().find(|e| &e.key == entry)
        && !item.title.trim().is_empty()
    {
        return item.title.clone();
    }
    if let Some(option) = choice.filter(|n| n.kind == "option") {
        let name = super::slot(cx, option, 0);
        if !name.is_empty() {
            return name;
        }
    }
    "Another decision".into()
}

/// A waiting tag brings its decision forward without selecting an answer.
pub(crate) fn waiting<S: 'static>(
    cx: &Ctx<'_>,
    doc: &Document,
    node: &Node,
    on_local: fn(&mut S, Local),
) -> El {
    let th = cx.theme;
    let p = brand::palette(th);
    let id = node.id.clone();
    let label = waiting_label(cx, doc, node);
    let tag = wallpaper::glass_panel(th, wallpaper::Glass::Frosted, row(), radius::pill(32.))
        .key(format!("canvas.{id}.waiting"))
        .role("button")
        .label(format!("Bring forward: {label}"))
        .focusable(true)
        .hit()
        .h(32.)
        .max_w(264.)
        .px(space::X3)
        .gap(space::X2)
        .center_y()
        .hover_fill(mix(p.card, p.copper, 0.10))
        .child(ftll_design::parts::mark(th, ftll_design::Status::Waiting))
        .child(
            text::clipped(th, label, text::CAPTION)
                .shrink()
                .color(p.foreground),
        )
        .child(icon::small(&icon::CHEVRON_RIGHT, p.muted_foreground))
        .on_press(move |s: &mut S| on_local(s, Local::Focus(id.clone())));
    if th.reduced_motion {
        motion::replace(tag).instant_changes()
    } else {
        motion::press_only(motion::between(motion::moves(tag)))
    }
}
