//! The 3D tab's view (B1, docs/FLEET.md §9.4): a line saying what Baku is doing, the newest frame
//! (drag to turn it), what that take changed, and the filmstrip of takes.

use crate::i18n::Translate;
use rune::{Drag, El, Phase, SurfaceFit, col, el, row};

use super::{Frame, Watch};
use crate::app::State;
use crate::theme::{Status, Theme, icon, motion, parts, radius, space, text};

/// The camera's shape: square, which suits the tall docked panel and a wide one alike.
pub const ASPECT: f32 = 1.0;
/// A filmstrip thumbnail's height, in points.
const THUMB: f32 = 44.0;
/// Thumbnails the strip shows, newest last; they share its width.
const STRIP: usize = 6;

/// The tab's body.
pub fn tab(s: &State, th: &Theme) -> El {
    let Some(watch) = s.three_d.watch.as_ref() else {
        return empty(th);
    };
    col()
        .key("scene-tab")
        .w_full()
        .grow(1.0)
        .h(0.0)
        .padding(space::X5)
        .gap(space::X4)
        .child(status(th, watch))
        .child(frame(th, watch))
        .children(take_line(th, watch))
        .children(strip(th, watch))
}

fn empty(th: &Theme) -> El {
    col()
        .key("scene-empty")
        .w_full()
        .padding(space::X5)
        .gap(space::X2)
        .child(text::line(th, th.tr("No 3D scene"), text::UI_STRONG).color(th.ink))
        .child(
            text::para(
                th,
                th.tr("The agent builds a scene with ftll_3d when it models something. You watch it here as it goes."),
                text::UI,
            )
            .color(th.ink2),
        )
}

/// What Baku is doing, on one line: the scene's take count and the call running now.
fn status(th: &Theme, watch: &Watch) -> El {
    let takes = watch.stage.takes.len();
    let (mark, doing) = match (
        watch.failed.as_ref(),
        watch.interrupted,
        watch.stage.busy.as_deref(),
    ) {
        (Some(why), _, _) => (Status::Failed, why.clone()),
        (None, true, _) => (Status::Offline, th.tr("Reconnecting…").to_owned()),
        (None, false, Some("run")) => (Status::Running, th.tr("The agent is editing").to_owned()),
        (None, false, Some("render")) => (Status::Running, th.tr("The agent is rendering").to_owned()),
        (None, false, _) => (Status::Online, th.tr("Up to date").to_owned()),
    };
    let what = match (&watch.stage.baku, takes) {
        (Some(baku), 1) => localized!(th, "Baku {baku}, 1 edit", "Baku {baku}, 1 cambio"),
        (Some(baku), n) => localized!(th, "Baku {baku}, {n} edits", "Baku {baku}, {n} cambios"),
        (None, 1) => th.tr("1 edit").to_owned(),
        (None, n) => localized!(th, "{n} edits", "{n} cambios"),
    };
    row()
        .key("scene-status")
        .w_full()
        .gap(space::X2)
        .center_y()
        .child(parts::mark(th, mark))
        .child(
            text::clipped(th, what, text::UI_STRONG)
                .key("scene-caption")
                .color(th.ink)
                .shrink(),
        )
        .child(el().grow(1.0))
        .child(
            motion::words(
                th,
                text::caption(th, doing).key(format!("scene-doing-{}", mark as u8)),
            )
            .color(if mark == Status::Running { th.live } else { th.ink2 }),
        )
}

/// The newest frame, or the picked take's, fitted into a 16:9 well. A new frame fades in over the
/// last (A1's `swap`: no travel). A drag turns the viewport camera.
fn frame(th: &Theme, watch: &Watch) -> El {
    let mut well = el()
        .key("scene-frame")
        .role("img")
        .label(th.tr("The 3D scene. Drag to turn it."))
        .w_full()
        // All the height the panel has; the picture keeps the camera's aspect inside it.
        .grow(1.0)
        .h(0.0)
        .min_h(160.0)
        .radius(radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line)
        .clip_rounded(radius::CONTROL)
        .hit()
        .cursor(rune::Cursor::Grab)
        .on_drag(|s: &mut State, d: &mut Drag, _: &mut rune::Tx| {
            let phase = match d.phase {
                Phase::Down => 0,
                Phase::Move => 1,
                Phase::Up => 2,
            };
            s.scene_orbit(phase, d.dx, d.dy);
        });
    match watch.shown() {
        Some(shown) if shown.image.is_ready() && shown.image.error().is_none() => {
            well = well.child(picture(shown));
            // A quiet hint, once: it fades the first time the camera turns.
            if !watch.orbited {
                well = well.child(motion::appear(
                    text::caption(th, th.tr("Drag to orbit"))
                        .key("scene-hint")
                        .absolute(space::X3, space::X3)
                        .color(th.ink3),
                ));
            }
        }
        _ => {
            let words = if watch.failed.is_some() {
                th.tr("No frame")
            } else {
                th.tr("Rendering the first frame…")
            };
            well = well.child(
                col()
                    .key("scene-frame-wait")
                    .w_full()
                    .h_full()
                    .center()
                    .child(text::caption(th, words).color(th.ink3)),
            );
        }
    }
    well
}

fn picture(shown: &Frame) -> El {
    motion::swap(
        "scene-picture",
        shown.serial,
        el().w_full()
            .h_full()
            // design: the scene's own rendered picture, not texture
            .pixels_fit(shown.image.pixels(), SurfaceFit::Fit),
    )
}

/// What the shown take changed: "Take 7: added Tower, Lamp".
fn take_line(th: &Theme, watch: &Watch) -> Option<El> {
    let shown = watch.shown()?;
    let take = watch.stage.takes.iter().find(|t| t.n == shown.take)?;
    let n = take.n;
    let summary = take.summary.clone();
    let mut words = localized!(th, "Take {n}: {summary}", "Toma {n}: {summary}");
    if watch.picked.is_some() {
        words.push_str(th.tr(" (an earlier take)"));
    }
    Some(text::para(th, words, text::UI).key("scene-take").color(th.ink2))
}

/// The takes seen while watching, newest last, with step back and forward.
fn strip(th: &Theme, watch: &Watch) -> Option<El> {
    if watch.frames.len() < 2 {
        return None;
    }
    let shown = watch.shown().map(|f| f.take);
    let start = watch.frames.len().saturating_sub(STRIP);
    let mut thumbs = row().key("scene-strip").w(0.0).gap(space::X1).grow(1.0);
    for frame in &watch.frames[start..] {
        let take = frame.take;
        let chosen = Some(take) == shown;
        let mut thumb = el()
            .key(format!("scene-thumb-{take}"))
            .role("button")
            .label(localized!(th, "Take {take}", "Toma {take}"))
            .h(THUMB)
            .w(0.0)
            .grow(1.0)
            .max_w(THUMB * ASPECT)
            .radius(radius::CONTROL)
            .fill(th.well)
            .border(
                if chosen { 2.0 } else { 1.0 },
                if chosen { th.ink } else { th.line },
            )
            .clip_rounded(radius::CONTROL)
            .hit()
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut State| s.scene_pick(take));
        if frame.image.is_ready() && frame.image.error().is_none() {
            thumb = thumb.child(
                el().w_full()
                    .h_full()
                    // design: a take's own rendered picture, not texture
                    .pixels_fit(frame.image.pixels(), SurfaceFit::Fit),
            );
        }
        thumbs = thumbs.child(thumb);
    }
    Some(
        row()
            .key("scene-filmstrip")
            .w_full()
            .gap(space::X2)
            .center_y()
            .child(
                parts::icon_button(th, &icon::CHEVRON_LEFT, th.tr("Earlier take"))
                    .key("scene-back")
                    .on_press(|s: &mut State| s.scene_step(-1)),
            )
            .child(thumbs)
            .child(
                parts::icon_button(th, &icon::CHEVRON_RIGHT, th.tr("Later take"))
                    .key("scene-forward")
                    .on_press(|s: &mut State| s.scene_step(1)),
            ),
    )
}

/// The frame size to ask the machine for, for a panel `width` points wide on a `scale` display.
pub fn view_size(width: f32, scale: f32) -> (u32, u32) {
    let w = ((width - 2.0 * space::X5).max(160.0) * scale.max(1.0)).round();
    let w = (w as u32)
        .min(ftll_protocol::scene::MAX_VIEW.0)
        .min(ftll_protocol::scene::MAX_VIEW.1);
    (
        w,
        ((w as f32 / ASPECT).round() as u32).min(ftll_protocol::scene::MAX_VIEW.1),
    )
}
