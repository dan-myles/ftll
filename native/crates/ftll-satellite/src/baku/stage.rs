//! A thread's 3D scene on a stage lane (B1, docs/FLEET.md §9.4): its takes as they happen, and a
//! frame of each from FTLL's viewport camera, only while someone watches.
//!
//! - **Nothing renders unwatched.** The pump lives exactly as long as its lane; with no lane
//!   open, takes are counted ([`super::scene::Scene::stage`]) and nothing renders.
//! - **Newest only.** Orbits and new takes that arrive while a frame renders are folded into the
//!   next one: a drag renders where the camera is now, not every step it passed.
//! - **Draft, then final.** A drag renders Workbench (a few milliseconds); its end and every new
//!   take render EEVEE.

use std::path::PathBuf;
use std::sync::Arc;

use ftll_link::{Lane, Link};
use ftll_protocol::lane::{LaneKind, LaneTicket};
use ftll_protocol::scene::{Down, FrameHead, MAX_TAKES, MAX_VIEW, Quality, Stage, Take, Up};
use ftll_protocol::{ErrorCode, RpcError, ThreadId};

use super::scene::{self, Scene};

/// Where the viewport camera starts: three quarters round, a little above.
pub const START: (f32, f32) = (-0.9, 0.42);
/// The frame size before the viewer says its own: square, as the 3D tab shows them.
const FIRST_VIEW: (u32, u32) = (720, 720);

/// Opens a stage lane for `thread`'s scene on `link` and pumps it once the viewer takes it.
pub async fn watch(link: &Link, thread: &ThreadId) -> Result<LaneTicket, RpcError> {
    let home = super::home()
        .ok_or_else(|| RpcError::new(ErrorCode::Unsupported, "3D isn't available on this machine"))?;
    let open = match scene::scenes().get(thread) {
        Some(open) => open,
        None if scene::listed(home).await.contains(&scene::session_name(thread)) => {
            scene::scenes().adopt(thread);
            scene::scenes()
                .get(thread)
                .ok_or_else(|| RpcError::new(ErrorCode::Internal, "the scene went away"))?
        }
        None => {
            return Err(RpcError::new(
                ErrorCode::NotFound,
                "This thread has no 3D scene. Its agent starts one with ftll_3d.",
            ));
        }
    };
    let (ticket, pending) = link
        .open_lane(LaneKind::Stage, None)
        .map_err(|error| RpcError::new(ErrorCode::Internal, error.to_string()))?;
    let thread = thread.clone();
    tokio::spawn(async move {
        let Ok(lane) = pending.accepted().await else {
            tracing::debug!(%thread, "nobody took the stage lane");
            return;
        };
        pump(home, open, lane).await;
        tracing::debug!(%thread, "a scene stopped being watched");
    });
    Ok(ticket)
}

/// The scene's takes as the lane carries them.
fn stage_of(scene: &Scene) -> Stage {
    let now = scene.stage().borrow().clone();
    let skip = now.takes.len().saturating_sub(MAX_TAKES);
    Stage {
        name: now.name,
        takes: now
            .takes
            .iter()
            .skip(skip)
            .map(|t| Take {
                n: t.n,
                tool: t.tool.clone(),
                summary: t.summary.clone(),
                at: t.at,
            })
            .collect(),
        busy: now.busy.clone(),
        baku: crate::fleet::cached()
            .into_iter()
            .find(|l| l.key == "baku")
            .and_then(|l| l.value),
    }
}

async fn pump(home: &'static super::Home, scene: Arc<Scene>, lane: Lane) {
    let (mut down, mut up) = lane.split();
    let mut stage = scene.stage();
    let mut buffer: Vec<u8> = Vec::new();
    let mut size = FIRST_VIEW;
    let (mut yaw, mut pitch) = START;
    // A frame wanted, and of what quality: one now for the scene as it is.
    let mut want: Option<Quality> = Some(Quality::Final);
    let mut flip = false;
    // The take the last frame showed.
    let mut framed: Option<u32> = None;
    // The framing this viewer's frames share, once the first set it.
    let mut framing: Option<scene::Framing> = None;
    let dir = home.data.join("baku").join(&scene.session);
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if down.send(&Down::Stage(stage_of(&scene)).framed()).await.is_err() {
        return;
    }
    stage.borrow_and_update();
    loop {
        // Fold in whatever the viewer already sent, so a drag renders where it is now.
        loop {
            match Up::take(&mut buffer) {
                Ok(Some(message)) => apply(message, &mut size, &mut yaw, &mut pitch, &mut want),
                Ok(None) => break,
                Err(why) => {
                    tracing::warn!(%why, "a viewer sent something a stage lane can't read");
                    return;
                }
            }
        }
        if let Some(quality) = want.take() {
            let take = scene.stage().borrow().takes.last().map_or(0, |t| t.n);
            framed = Some(take);
            flip = !flip;
            let path: PathBuf = dir.join(if flip { "view-a.png" } else { "view-b.png" });
            let draft = quality == Quality::Draft;
            match scene::view(home, &scene, &path, size, yaw, pitch, draft, framing).await {
                Ok(viewed) => {
                    // The framing carries to the next take, so it appears in place.
                    framing = Some(viewed.framing);
                    let png = match tokio::fs::read(&path).await {
                        Ok(png) => png,
                        Err(error) => {
                            tracing::debug!(%error, "a viewport frame wasn't there to read");
                            continue;
                        }
                    };
                    let head = FrameHead {
                        take,
                        width: size.0,
                        height: size.1,
                        yaw,
                        pitch,
                        quality,
                        render_ms: viewed.ms,
                        reframed: viewed.reframed,
                    };
                    if down.send(&Down::Frame(head, png).framed()).await.is_err() {
                        return;
                    }
                }
                Err(why) => tracing::debug!(%why, "a viewport frame didn't render"),
            }
            continue;
        }
        tokio::select! {
            changed = stage.changed() => {
                if changed.is_err() {
                    return;
                }
                let newest = Some(stage.borrow_and_update().takes.last().map_or(0, |t| t.n));
                if down.send(&Down::Stage(stage_of(&scene)).framed()).await.is_err() {
                    return;
                }
                // A frame for a new take only: the agent's call starting or ending changes
                // nothing to see.
                if newest != framed {
                    want = Some(Quality::Final);
                }
            }
            chunk = up.recv() => match chunk {
                Ok(Some(bytes)) => buffer.extend(bytes),
                // The viewer sends no more; frames go on for new takes until the lane closes.
                Ok(None) => {
                    let mut stage = scene.stage();
                    loop {
                        if stage.changed().await.is_err() {
                            return;
                        }
                        let _ = stage.borrow_and_update();
                        if down.send(&Down::Stage(stage_of(&scene)).framed()).await.is_err() {
                            return;
                        }
                    }
                }
                Err(_) => return,
            },
            // A watched scene that the agent closed: the lane ends with it.
            () = gone(&scene) => {
                let _ = down.finish();
                return;
            }
        }
    }
}

fn apply(message: Up, size: &mut (u32, u32), yaw: &mut f32, pitch: &mut f32, want: &mut Option<Quality>) {
    match message {
        Up::View { width, height } => {
            let fit = (width.clamp(64, MAX_VIEW.0), height.clamp(64, MAX_VIEW.1));
            if fit != *size {
                *size = fit;
                *want = Some(Quality::Final);
            }
        }
        Up::Orbit {
            yaw: y,
            pitch: p,
            done,
        } => {
            *yaw = if y.is_finite() { y } else { *yaw };
            *pitch = if p.is_finite() { p.clamp(-1.4, 1.4) } else { *pitch };
            // A final frame asked for wins over a draft until it is rendered.
            *want = match (*want, done) {
                (_, true) | (Some(Quality::Final), false) => Some(Quality::Final),
                _ => Some(Quality::Draft),
            };
        }
    }
}

/// Resolves when `scene` is no longer this satellite's (closed or settled).
async fn gone(scene: &Arc<Scene>) {
    let mut changes = scene::scenes().changes();
    loop {
        if scene::scenes()
            .get(&scene.thread)
            .is_none_or(|now| !Arc::ptr_eq(&now, scene))
        {
            return;
        }
        if changes.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_folds_into_one_frame_and_its_end_is_final() {
        let (mut size, mut yaw, mut pitch, mut want) = (FIRST_VIEW, 0.0, 0.0, None);
        for y in [0.1, 0.2, 0.3] {
            apply(
                Up::Orbit {
                    yaw: y,
                    pitch: 0.2,
                    done: false,
                },
                &mut size,
                &mut yaw,
                &mut pitch,
                &mut want,
            );
        }
        assert_eq!(
            (yaw, want),
            (0.3, Some(Quality::Draft)),
            "the newest place, a draft"
        );
        apply(
            Up::Orbit {
                yaw: 0.4,
                pitch: 9.0,
                done: true,
            },
            &mut size,
            &mut yaw,
            &mut pitch,
            &mut want,
        );
        assert_eq!(
            (pitch, want),
            (1.4, Some(Quality::Final)),
            "clamped, and final at the end"
        );
        apply(
            Up::View {
                width: 99_999,
                height: 10,
            },
            &mut size,
            &mut yaw,
            &mut pitch,
            &mut want,
        );
        assert_eq!(size, (MAX_VIEW.0, 64));
        apply(
            Up::Orbit {
                yaw: f32::NAN,
                pitch: 0.0,
                done: false,
            },
            &mut size,
            &mut yaw,
            &mut pitch,
            &mut want,
        );
        assert_eq!(yaw, 0.4, "a hostile number changes nothing");
    }
}
