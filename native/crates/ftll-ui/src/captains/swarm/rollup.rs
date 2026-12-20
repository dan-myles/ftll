//! The named swarm's batch sidebar. Count actual worker threads by their assigned
//! machines. Queued tasks don't yet belong to a machine.
use crate::theme::font;
use std::collections::BTreeMap;

use ftll_design::theme::brand::{self, palette};
use ftll_protocol::captain::Captain;
use ftll_protocol::swarm::Batch;
use rune::{El, ScrollSpec, col, row};

use super::start::threads;
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{Theme, glass, motion, space, text};

pub(in crate::captains) fn overview(s: &State, th: &Theme, captain: &Captain, batch: &Batch) -> El {
    let p = palette(th);
    let mut hosts = BTreeMap::new();
    for item in &batch.items {
        if let (Some(machine), Some(_)) = (&item.machine, &item.thread) {
            hosts.entry(machine.as_str()).or_insert((machine, 0u32)).1 += 1;
        }
    }
    let count = hosts.values().map(|(_, n)| n).sum();
    let heading = |key: &'static str, name: &str, detail: String| {
        row()
            .key(key)
            .w_full()
            .gap(space::X3)
            .center_y()
            .child(
                text::clipped(th, name, brand::SECTION)
                    .grow(1.)
                    .color(p.foreground),
            )
            .child(motion::words(
                th,
                text::line(th, &detail, text::TIME)
                    .key(format!("{key}-count-{detail}"))
                    .color(p.muted_foreground),
            ))
    };
    let batches = || s.batches_of(&batch.project, &batch.owner);
    let active = batches().filter(|b| !b.settled()).count();
    let running = batch.rollup();
    let status = localized!(
        th,
        "{} running · {} waiting",
        "{} en curso · {} en espera",
        running.running,
        running.waiting
    );
    let goal = captain
        .settings
        .goal
        .as_deref()
        .filter(|g| !g.trim().is_empty())
        .unwrap_or(&batch.title);
    col()
        .key("batch-overview")
        .h_full()
        .fill(p.sidebar)
        .scroll(ScrollSpec { stick_bottom: false })
        .px(22.)
        .py(26.)
        .gap(22.)
        .child(
            col()
                .w_full()
                .gap(10.)
                .child(text::line(th, th.tr("Goal"), text::ACTIVITY).color(p.muted_foreground))
                .child(text::para(th, goal, font::HEADING).color(p.foreground))
                .children((!batch.settled()).then(|| {
                    motion::words(
                        th,
                        text::para(th, status, text::ACTIVITY)
                            .key(format!("batch-work-{}-{}", running.running, running.waiting))
                            .color(p.muted_foreground),
                    )
                })),
        )
        .child(heading("batch-machines", th.tr("Machines"), threads(th, count)))
        .children(hosts.into_values().map(|(machine, n)| {
            let os =
                crate::machines::machine(s, machine).map(|m| crate::machines::view::os_name(&m.machine.os));
            motion::unfold_late(row().key(format!("batch-host-{machine}")))
                .w_full()
                .gap(10.)
                .center_y()
                .pb(space::X4)
                .border_sides(glass::BOTTOM, p.border)
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .gap(space::X1)
                        .child(
                            text::clipped(th, crate::machines::name_of(s, machine), text::TURN_TITLE)
                                .w_full()
                                .color(p.foreground),
                        )
                        .children(os.map(|os| text::line(th, os, text::TIME).color(p.muted_foreground))),
                )
                .child(motion::words(
                    th,
                    text::line(th, threads(th, n), text::TIME)
                        .key(format!("batch-threads-{machine}-{n}"))
                        .color(p.muted_foreground),
                ))
        }))
        .child(heading(
            "batch-groups",
            th.tr("Batches"),
            localized!(th, "{active} active", "{active} activos"),
        ))
        .children(batches().filter(|b| !b.settled() || b.id == batch.id).map(|b| {
            let id = b.id.clone();
            let r = b.rollup();
            let mut progress = localized!(
                th,
                "{} done · {} running · {} waiting",
                "{} listas · {} en curso · {} en espera",
                r.done,
                r.running,
                r.waiting
            );
            if r.failed > 0 {
                progress.push_str(&localized!(th, " · {} failed", " · {} con error", r.failed));
            }
            if r.canceled > 0 {
                progress.push_str(&localized!(th, " · {} canceled", " · {} canceladas", r.canceled));
            }
            let entry = col()
                .key(format!("batch-card-{id}"))
                .w_full()
                .gap(space::X2)
                .child(
                    text::clipped(th, &b.title, text::TURN_TITLE)
                        .w_full()
                        .color(p.foreground),
                )
                .child(motion::words(
                    th,
                    text::para(th, &progress, text::TIME)
                        .key(format!("batch-progress-{}", rune::memo::digest(&progress).0))
                        .color(p.muted_foreground),
                ));
            if b.id == batch.id {
                entry
            } else {
                motion::hover(
                    motion::unfold_late(entry)
                        .press_fill(th.select)
                        .role("button")
                        .label(b.title.clone())
                        .hit()
                        .focusable(true),
                    p.accent,
                )
                .on_press(move |s: &mut State| s.open_batch(id.clone()))
            }
        }))
}
