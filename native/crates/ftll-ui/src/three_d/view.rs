//! The 3D tab's view (B1, docs/FLEET.md §9.4): a line saying what Baku is doing, the newest frame
//! (drag to turn it), what that take changed, and the filmstrip of takes.

use crate::i18n::Translate;
use ftll_design::theme::brand;
use rune::{Drag, El, Phase, SurfaceFit, col, el, row};

use super::{Frame, Watch};
use crate::app::State;
use crate::theme::parts::{Lamp, Tone};
use crate::theme::{self, Theme, icon, motion, parts, text};

/// The camera's shape: square, which suits the tall docked panel and a wide one alike.
pub const ASPECT: f32 = 1.0;
const STRIP: usize = 6;
const INSET: f32 = 24.;

pub fn tab(s: &State, th: &Theme) -> El {
    let Some(watch) = s
        .three_d
        .watch
        .as_ref()
        .filter(|w| s.selected.as_ref() == Some(&w.thread))
    else {
        return empty(th);
    };
    if watch.closed && watch.frames.is_empty() {
        return empty(th);
    }
    col()
        .key("scene-tab")
        .w_full()
        .grow(1.)
        .h(0.)
        .padding(INSET)
        .gap(18.)
        .child(status(th, watch))
        .child(frame(th, watch))
        .child(controls(th, watch))
        .children(watch.display().and_then(|shown| {
            let take = watch.stage.takes.iter().find(|t| t.n == shown.take)?;
            Some(
                row().key("scene-take").w_full().child(motion::words(
                    th,
                    text::clipped(th, &take.summary, brand::geist(13., 400., 20.))
                        .key(format!("scene-summary-{}", take.n))
                        .color(brand::palette(th).muted_foreground)
                        .shrink()
                        .help(take.summary.clone()),
                )),
            )
        }))
        .children(strip(th, watch))
}

/// The source and number of takes the satellite reported. A new scene has no filename yet.
pub(crate) fn scene_row(s: &State, th: &Theme) -> Option<El> {
    let watch = s.three_d.watch.as_ref()?;
    if !s.git.open || s.git.tab != crate::git::Tab::Scene || Some(&watch.thread) != s.selected.as_ref() {
        return None;
    }
    let n = watch.stage.takes.last()?.n;
    let p = brand::palette(th);
    let name = watch
        .stage
        .name
        .clone()
        .unwrap_or_else(|| localized!(th, "Untitled scene", "Escena sin título"));
    let host = crate::machines::thread::of_selected(s).map(|id| crate::machines::name_of(s, &id));
    let byline = host.map_or_else(|| "Baku".into(), |host| format!("{host} · Baku"));
    let count = if n == 1 {
        localized!(th, "1 take", "1 toma")
    } else {
        localized!(th, "{n} takes", "{n} tomas")
    };
    Some(
        row()
            .key("thread-scene")
            .w_full()
            .max_w(theme::size::MEASURE)
            .min_h(70.)
            .gap(13.)
            .center_y()
            .border_sides(theme::glass::TOP, p.border)
            .child(icon::icon(&icon::FILE_TEXT, p.muted_foreground))
            .child(
                col()
                    .w(0.)
                    .grow(1.)
                    .gap(3.)
                    .child(
                        text::clipped(th, &name, brand::geist(15., 500., 23.))
                            .key("scene-name")
                            .help(name.clone())
                            .color(p.foreground),
                    )
                    .child(
                        text::clipped(th, &byline, brand::geist(13., 400., 20.)).color(p.muted_foreground),
                    ),
            )
            .child(motion::words(
                th,
                text::line(th, count, brand::mono(12., 400., 18.))
                    .key(format!("scene-total-{n}"))
                    .color(p.muted_foreground),
            )),
    )
}

fn empty(th: &Theme) -> El {
    let p = brand::palette(th);
    let request = localized!(th, "Build a 3D scene with Baku.", "Crea una escena 3D con Baku.");
    col()
        .key("scene-empty")
        .w_full()
        .grow(1.)
        .h(0.)
        .center()
        .gap(16.)
        .padding(INSET)
        .pb(64.)
        .child(rune::icon(&icon::MAXIMIZE, icon::EMPTY).color(p.muted_foreground))
        .child(
            text::line(
                th,
                localized!(th, "No scene yet", "Aún no hay escena"),
                brand::FLEET_TITLE,
            )
            .color(p.foreground),
        )
        .child(
            text::para(
                th,
                localized!(
                    th,
                    "Ask the agent to build a 3D scene with Baku.",
                    "Pídele al agente que cree una escena 3D con Baku."
                ),
                brand::geist(15., 400., 23.),
            )
            .max_w(505.)
            .color(p.muted_foreground),
        )
        .child(
            row().pt(10.).child(
                theme::button(
                    th,
                    "scene-ask",
                    &localized!(th, "Ask the agent", "Pedir al agente"),
                    Tone::Secondary,
                )
                .on_press_tx(move |s: &mut State, tx: &mut rune::Tx| {
                    let draft = &s.composer.draft.text;
                    if !draft.trim_end().ends_with(&request) {
                        let value = if draft.is_empty() {
                            request.clone()
                        } else {
                            format!("{draft}\n\n{request}")
                        };
                        s.composer.set_draft(value);
                        s.draft_changed();
                    }
                    s.git.open = false;
                    tx.focus("composer-input", false);
                }),
            ),
        )
}

fn status(th: &Theme, w: &Watch) -> El {
    let p = brand::palette(th);
    let picked = w.picked.is_some();
    let (lamp, doing) = if let Some(why) = &w.failed {
        (Lamp::Fault, why.clone())
    } else if w.interrupted {
        (Lamp::Offline, th.tr("Reconnecting…").into())
    } else if picked {
        (
            Lamp::Live,
            localized!(th, "Viewing earlier take", "Viendo una toma anterior"),
        )
    } else if let Some(busy) = w.stage.busy.as_deref() {
        let label = if busy == "run" {
            localized!(th, "Building next take…", "Creando la siguiente toma…")
        } else {
            localized!(th, "Rendering…", "Renderizando…")
        };
        (Lamp::Signal, label)
    } else if w
        .display()
        .zip(w.stage.takes.last())
        .is_some_and(|(f, t)| f.take < t.n)
    {
        (Lamp::Signal, localized!(th, "Rendering…", "Renderizando…"))
    } else if w.display().is_none() {
        (Lamp::On, localized!(th, "Preparing scene…", "Preparando escena…"))
    } else {
        (Lamp::Live, localized!(th, "Complete", "Completada"))
    };
    let button = if picked {
        theme::button(
            th,
            "scene-live",
            &localized!(th, "Back to live", "Volver al directo"),
            Tone::Secondary,
        )
        .on_press(State::scene_live)
    } else {
        theme::button(
            th,
            "scene-reset",
            &localized!(th, "Reset view", "Restablecer vista"),
            Tone::Secondary,
        )
        .on_press(State::scene_reset)
    };
    row()
        .key("scene-status")
        .w_full()
        .gap(10.)
        .center_y()
        .child(row().size(11., 11.).child(motion::swap(
            "scene-lamp",
            format!("{lamp:?}"),
            parts::lamp(th, lamp, 7.),
        )))
        .child(motion::words(
            th,
            text::para(th, &doing, brand::geist(13., 400., 20.))
                .key(format!("scene-doing.{doing}"))
                .grow(1.)
                .shrink()
                .color(p.muted_foreground),
        ))
        .children(w.display().map(|shown| {
            let n = shown.take;
            let total = w.stage.takes.last().map_or(n, |t| t.n.max(n));
            motion::words(
                th,
                text::line(
                    th,
                    localized!(th, "Take {n} of {total}", "Toma {n} de {total}"),
                    brand::mono(12., 400., 18.),
                )
                .key(format!("scene-caption-{n}-{total}"))
                .color(p.muted_foreground),
            )
        }))
        .child(button)
}

fn controls(th: &Theme, w: &Watch) -> El {
    let p = brand::palette(th);
    let hint = if w.closed {
        localized!(th, "Scroll to zoom", "Desplázate para ampliar")
    } else {
        localized!(
            th,
            "Drag to orbit · Scroll to zoom",
            "Arrastra para girar · Desplázate para ampliar"
        )
    };
    row()
        .w_full()
        .gap(10.)
        .center_y()
        .child(col().grow(1.).w(0.).children((!w.orbited).then(|| {
            motion::appear(
                text::para(th, hint, brand::geist(14., 400., 21.))
                    .key("scene-hint")
                    .color(p.muted_foreground),
            )
        })))
        .child(
            parts::icon_button(
                th,
                &icon::MAXIMIZE,
                &localized!(th, "Fit to view", "Ajustar a la vista"),
            )
            .key("scene-fit")
            .on_press(|s: &mut State| {
                if let Some(w) = s.three_d.watch.as_mut() {
                    w.zoom = 1.;
                }
            }),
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
        .max_h(481.)
        .radius(brand::RADIUS_FIELD)
        .fill(th.well)
        .clip_rounded(brand::RADIUS_FIELD)
        .hit()
        .cursor(rune::Cursor::Grab)
        .on_wheel(|s: &mut State, wheel: rune::WheelEvent, _| {
            let Some(w) = s.three_d.watch.as_mut() else {
                return false;
            };
            if w.display().is_none() {
                return false;
            }
            w.zoom = (w.zoom * (-wheel.dy * 0.0025).exp()).clamp(0.5, 4.);
            true
        })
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
                        .scale(watch.zoom)
                        .scale_motion(rune::Anim::INSTANT)
                        .pixels_fit(under.image.pixels(), SurfaceFit::Fit), // design: the scene's own render, not texture
                ));
            }
            well = well.child(picture(shown, watch.zoom));
            // Across framings the whole well lands at once: the old take leaves as the new one
            // arrives, with nothing between. A deliberate cut, for the motion checks too.
            if cut {
                well = well
                    .instant_changes()
                    .motion_intent(rune::MotionIntent::CUT | rune::MotionIntent::STEP);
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

fn picture(shown: &Frame, zoom: f32) -> El {
    // A picture may leave by a cut (the next take reframed): the motion checks read that as one.
    motion::swap(
        "scene-picture",
        shown.take,
        el().absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .scale(zoom)
            .scale_motion(rune::Anim::INSTANT)
            .pixels_fit(shown.image.pixels(), SurfaceFit::Fit), // design: the scene's own render, not texture
    )
    .motion_intent(rune::MotionIntent::CUT)
}

/// The takes seen while watching, newest last, with step back and forward.
fn strip(th: &Theme, watch: &Watch) -> Option<El> {
    // Motion (A1): a take joins the strip once its picture has decoded, so it never shows as an
    // empty box first.
    let decoded: Vec<&Frame> = watch.frames.iter().filter(|f| f.ready()).collect();
    if decoded.is_empty() {
        return None;
    }
    let shown = watch.display().map(|f| f.take);
    let stepped = watch.stepped;
    let start = decoded.len().saturating_sub(STRIP).min(
        decoded
            .iter()
            .position(|f| Some(f.take) == shown)
            .unwrap_or(decoded.len()),
    );
    let p = brand::palette(th);
    let mut thumbs = row().key("scene-strip").w(0.0).gap(10.).grow(1.0);
    for frame in decoded.iter().skip(start).take(STRIP) {
        let take = frame.take;
        let chosen = Some(take) == shown;
        let summary = watch
            .stage
            .takes
            .iter()
            .find(|t| t.n == take)
            .map(|t| t.summary.as_str())
            .unwrap_or_default();
        let mut thumb = col()
            .key(format!("scene-thumb-{take}"))
            .role("button")
            .label(localized!(th, "Take {take}", "Toma {take}"))
            .help(summary.to_owned())
            .items_center()
            .padding(4.)
            .w(0.0)
            .grow(1.0)
            .max_w(88.)
            .radius(brand::RADIUS_CARD)
            .border(1., p.border)
            .clip_rounded(brand::RADIUS_CARD)
            .hit()
            .cursor(rune::Cursor::Pointer)
            .on_press(move |s: &mut State| s.scene_pick(take));
        thumb = thumb.child(
            el().key(format!("scene-thumb-picture-{take}"))
                .w_full()
                .max_w(70.)
                .h(70.)
                .pixels_fit(frame.image.pixels(), SurfaceFit::Fit), // design: a take's own render, not texture
        );
        thumb = thumb.child(
            text::line(th, take.to_string(), brand::mono(12., 400., 18.)).color(if chosen {
                p.foreground
            } else {
                p.muted_foreground
            }),
        );
        // Motion (A1): one outline. When you step or pick, it moves to the take shown; when a new
        // take arrives while you follow the newest, it lands with that take's thumb.
        if chosen {
            let outline = el()
                .key("scene-thumb-outline")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(brand::RADIUS_CARD)
                .border(1., p.foreground);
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
            .gap(4.)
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
    let w = ((width - 2.0 * INSET).max(160.0) * scale.max(1.0)).round();
    let w = (w as u32)
        .min(ftll_protocol::scene::MAX_VIEW.0)
        .min(ftll_protocol::scene::MAX_VIEW.1);
    (
        w,
        ((w as f32 / ASPECT).round() as u32).min(ftll_protocol::scene::MAX_VIEW.1),
    )
}
