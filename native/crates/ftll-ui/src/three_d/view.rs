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
        // Motion (A1): the count changes as words.
        .child(
            row().key("scene-caption").shrink().child(motion::words(
                th,
                text::clipped(th, what.clone(), text::UI_STRONG)
                    .key(format!("scene-caption.{what}"))
                    .color(th.ink),
            )),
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

/// The newest frame, or the picked take's, fitted into the well. A drag turns the viewport camera.
///
/// Motion (A1): a new take fades in over the last, which stays drawn under it, so the well never
/// shows between takes; a new picture of the same take (a turn of the camera, a draft made final)
/// changes in place. A take still decoding waits, and the one drawn stays.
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
    match watch.display() {
        Some(shown) => {
            // The take drawn before, solid under the new one while it fades in; one element a
            // take, so changing which take is under is a cut nobody sees.
            // Between two framings (B1's `reframed`) the new take cuts in: two framings
            // cross-faded read as a ghosted double.
            let cut = watch
                .behind
                .is_some_and(|t| t != shown.take && !watch.same_framing(t, shown.take));
            if let Some(under) = watch
                .behind
                .filter(|t| *t != shown.take && !cut)
                .and_then(|t| watch.frame_of(t))
            {
                well = well.child(motion::replace(
                    el().key(format!("scene-under.{}", under.take))
                        .absolute(0.0, 0.0)
                        .w_full()
                        .h_full()
                        .pixels_fit(under.image.pixels(), SurfaceFit::Fit), // design: the scene's own render, not texture
                ));
            }
            well = well.child(picture(shown));
            // Across framings the whole well lands at once: the old take leaves as the new one
            // arrives, with nothing between. A deliberate cut, for the motion checks too.
            if cut {
                well = well
                    .instant_changes()
                    .motion_intent(rune::MotionIntent::CUT | rune::MotionIntent::STEP);
            }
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
    // A picture may leave by a cut (the next take reframed): the motion checks read that as one.
    motion::swap(
        "scene-picture",
        shown.take,
        el().absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .pixels_fit(shown.image.pixels(), SurfaceFit::Fit), // design: the scene's own render, not texture
    )
    .motion_intent(rune::MotionIntent::CUT)
}

/// What the shown take changed: "Take 7: added Tower, Lamp".
fn take_line(th: &Theme, watch: &Watch) -> Option<El> {
    let shown = watch.display()?;
    let take = watch.stage.takes.iter().find(|t| t.n == shown.take)?;
    let n = take.n;
    let summary = take.summary.clone();
    let mut words = localized!(th, "Take {n}: {summary}", "Toma {n}: {summary}");
    if watch.picked.is_some() {
        words.push_str(th.tr(" (an earlier take)"));
    }
    // Motion (A1): it changes as words with the take.
    Some(
        col().key("scene-take").w_full().child(motion::words(
            th,
            text::para(th, words, text::UI)
                .key(format!("scene-take.{n}.{}", watch.picked.is_some()))
                .color(th.ink2),
        )),
    )
}

/// The takes seen while watching, newest last, with step back and forward.
fn strip(th: &Theme, watch: &Watch) -> Option<El> {
    // Motion (A1): a take joins the strip once its picture has decoded, so it never shows as an
    // empty box first.
    let decoded: Vec<&Frame> = watch
        .frames
        .iter()
        .filter(|f| f.image.is_ready() && f.image.error().is_none())
        .collect();
    if decoded.len() < 2 {
        return None;
    }
    let shown = watch.display().map(|f| f.take);
    let stepped = watch.stepped;
    let start = decoded.len().saturating_sub(STRIP);
    let mut thumbs = row().key("scene-strip").w(0.0).gap(space::X1).grow(1.0);
    for frame in &decoded[start..] {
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
            .border(1.0, th.line)
            .clip_rounded(radius::CONTROL)
            .hit()
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut State| s.scene_pick(take));
        thumb = thumb.child(
            el().key(format!("scene-thumb-picture-{take}"))
                .w_full()
                .h_full()
                .pixels_fit(frame.image.pixels(), SurfaceFit::Fit), // design: a take's own render, not texture
        );
        // Motion (A1): one outline. When you step or pick, it moves to the take shown; when a new
        // take arrives while you follow the newest, it lands with that take's thumb.
        if chosen {
            let outline = el()
                .key("scene-thumb-outline")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(radius::CONTROL)
                .border(2.0, th.ink);
            thumb = thumb.child(if stepped {
                outline.matched("scene-thumb-outline").matched_in_place()
            } else {
                motion::replace(outline)
            });
        }
        // A new take shows at the strip's end once the take before has moved out of its place;
        // the oldest shown leaves at once as the rest move along.
        thumbs = thumbs.child(motion::after_room(thumb));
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
