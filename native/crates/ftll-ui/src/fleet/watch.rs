//! Live mirrors (F1, docs/FLEET.md §5.2): a leased device's screen while it is on screen. Each
//! mirror the view shows gets a [`Watch`]: the commander streams Simlock's frames to it
//! ([`ftll_client::Outbox::screen`]), and a thread of its own decodes them (`ftll-video`) straight
//! into the mirror's `rune::NativeSurface` and wakes the window. On macOS the surface takes
//! VideoToolbox's own buffers, so a picture is never copied on the CPU; elsewhere it gets NV12
//! the GPU converts. The UI thread does nothing for a new picture but draw it: only a new size or rate,
//! "interrupted" or a failure reaches [`poll`]. A mirror that leaves the screen drops its watch,
//! which ends the stream and the host's capture.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use ftll_client::{ScreenEvent, ScreenEvents, ScreenHandle};
use ftll_protocol::fleet::{Input, Touch};

use super::mirror::Interruption;
use crate::app::State;

/// What the view needs to know of the stream: the picture's size, and why there will be none.
#[derive(Default)]
struct Latest {
    size: Option<(u32, u32)>,
    fps: Option<f64>,
    interrupted: Option<Interruption>,
    failed: Option<String>,
}

/// One watched device.
pub struct Watch {
    handle: ScreenHandle,
    latest: Arc<Mutex<Latest>>,
    fed: Arc<AtomicU64>,
    seen: u64,
    /// What the mirror draws: the decode thread puts each picture in it.
    pub surface: rune::NativeSurface,
    /// A picture has come, so the mirror draws the surface instead of "Opening the screen…".
    pub shown: bool,
    /// The picture's size in device pixels, for mapping a pointer onto the device.
    pub size: (u32, u32),
    pub failed: Option<String>,
    /// Frames per second declared by the stream's metadata.
    pub fps: Option<f64>,
    pub interrupted: Option<Interruption>,
    /// Turned to landscape by Rotate.
    pub landscape: bool,
}

impl Watch {
    pub fn input(&self, input: Input) {
        self.handle.input(input);
    }
}

/// Changes `latest` and tells the window.
fn publish(
    latest: &Mutex<Latest>,
    fed: &AtomicU64,
    wake: Option<&rune::Waker>,
    change: impl FnOnce(&mut Latest),
) {
    change(&mut latest.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    fed.fetch_add(1, Ordering::SeqCst);
    if let Some(wake) = wake {
        wake();
    }
}

/// The watch's own thread: frames in, the newest picture out.
fn decode(
    mut events: ScreenEvents,
    surface: rune::NativeSurface,
    latest: Arc<Mutex<Latest>>,
    fed: Arc<AtomicU64>,
    wake: Option<rune::Waker>,
) {
    let mut splitter = ftll_video::FrameSplitter::new();
    let mut decoder = ftll_video::Decoder::for_surface(surface.clone());
    let fail = |why: String| publish(&latest, &fed, wake.as_ref(), |l| l.failed = Some(why));
    let (mut interrupted, mut size, mut fps) = (None, None, None);
    while let Some(event) = events.blocking_recv() {
        match event {
            ScreenEvent::Watching => {
                splitter = ftll_video::FrameSplitter::new();
                decoder = ftll_video::Decoder::for_surface(surface.clone());
            }
            ScreenEvent::Bytes(bytes) => {
                let frames = match splitter.push(&bytes) {
                    Ok(frames) => frames,
                    Err(error) => return fail(format!("The device's screen couldn't be read: {error}")),
                };
                let mut drew = false;
                let before = (size, fps, interrupted);
                for frame in &frames {
                    match decoder.push(frame) {
                        Ok(Some(picture)) => {
                            drew = true;
                            size = Some((picture.width, picture.height));
                            fps = decoder.meta().map(|m| m.fps).filter(|n| n.is_finite() && *n > 0.);
                            interrupted = None;
                        }
                        Ok(None) => {}
                        Err(ftll_video::Error::Ended(reason)) => {
                            return fail(format!("The device's lease ended ({reason})."));
                        }
                        // A bad picture: the last good one stays, marked, until the decoder picks
                        // up again at the next keyframe.
                        Err(error) if error.recoverable() => interrupted = Some(Interruption::Frame),
                        Err(error) => {
                            return fail(format!("The device's screen couldn't be decoded: {error}"));
                        }
                    }
                }
                if (size, fps, interrupted) != before {
                    publish(&latest, &fed, wake.as_ref(), |l| {
                        l.size = size;
                        l.fps = fps;
                        l.interrupted = interrupted;
                    });
                } else if drew && let Some(wake) = &wake {
                    // The picture is in the surface already: the window only draws it.
                    wake();
                }
            }
            ScreenEvent::Interrupted => {
                interrupted = Some(Interruption::Connection);
                publish(&latest, &fed, wake.as_ref(), |l| l.interrupted = interrupted);
            }
            ScreenEvent::Failed(error) => return fail(error.message),
        }
    }
}

impl State {
    /// A press, drag or release on `lease`'s mirror, as a touch at the same place on the device.
    pub fn mirror_touch(&mut self, lease: &str, drag: &rune::Drag) {
        let Some(watch) = self.fleet.watches.get(lease) else {
            return;
        };
        let (width, height) = (watch.size.0 as f32, watch.size.1 as f32);
        // Through the same fit the picture is drawn with: a press beside it touches nothing.
        let (left, top, scale) = super::mirror::fit(drag.w, drag.h, width, height);
        if scale <= 0.0 {
            return;
        }
        let (x, y) = ((drag.x - left) / scale, (drag.y - top) / scale);
        let outside = !(0.0..=width).contains(&x) || !(0.0..=height).contains(&y);
        if outside && drag.phase == rune::Phase::Down {
            return;
        }
        let (x, y) = (x.clamp(0.0, width), y.clamp(0.0, height));
        let phase = match drag.phase {
            rune::Phase::Down => Touch::Begin,
            rune::Phase::Move => Touch::Move,
            rune::Phase::Up => Touch::End,
        };
        watch.input(Input::Touch { phase, x, y });
    }

    /// A key pressed while `lease`'s mirror has the keyboard. True when the device took it.
    pub fn mirror_type(&mut self, lease: &str, key: &rune::KeyEvent) -> bool {
        let Some(watch) = self.fleet.watches.get(lease) else {
            return false;
        };
        let inputs = super::keyboard::inputs(key);
        let took = !inputs.is_empty();
        for input in inputs {
            watch.input(input);
        }
        took
    }

    /// A wheel or trackpad scroll over `lease`'s mirror, as a scroll at the device's middle, in
    /// device pixels. True when the device took it, so the page under it doesn't scroll.
    pub fn mirror_scroll(&mut self, lease: &str, wheel: &rune::WheelEvent) -> bool {
        let Some(watch) = self.fleet.watches.get(lease) else {
            return false;
        };
        let (width, height) = (watch.size.0 as f32, watch.size.1 as f32);
        if width <= 0.0 {
            return false;
        }
        // A phone is about 400 points wide: a point of wheel moves a point of screen.
        let pixels = width / 400.0;
        watch.input(Input::Scroll {
            dx: wheel.dx * pixels,
            dy: wheel.dy * pixels,
            x: width / 2.0,
            y: height / 2.0,
        });
        true
    }

    /// A hardware key under `lease`'s mirror.
    pub fn mirror_key(&mut self, lease: &str, key: super::mirror::Key) {
        let Some(watch) = self.fleet.watches.get_mut(lease) else {
            return;
        };
        match key {
            super::mirror::Key::Button(button) => watch.input(Input::Button { button }),
            super::mirror::Key::Rotate => {
                watch.landscape = !watch.landscape;
                let orientation = if watch.landscape {
                    "landscape-left"
                } else {
                    "portrait"
                };
                watch.input(Input::Orientation {
                    orientation: orientation.into(),
                });
            }
        }
    }

    /// The leases whose mirrors the window shows now.
    fn shown_mirrors(&self) -> HashSet<String> {
        let mut shown = HashSet::new();
        if self.git.open
            && self.git.tab == crate::git::Tab::Device
            && let Some(lease) = self.thread_lease()
        {
            shown.insert(lease.id.clone());
        }
        if self.machines.open && super::view::shown_tab(self) == super::Tab::Devices {
            match &self.fleet.focus {
                Some(lease) => {
                    shown.insert(lease.clone());
                }
                None => shown.extend(super::leases(self).iter().map(|l| l.id.clone())),
            }
        }
        shown
    }
}

/// Starts watches for mirrors that came on screen, drops those that left, and takes each watch's
/// newest picture. True when a mirror has a new picture or state.
pub fn poll(s: &mut State) -> bool {
    let shown = s.shown_mirrors();
    let before = s.fleet.watches.len();
    s.fleet.watches.retain(|lease, _| shown.contains(lease));
    let mut changed = s.fleet.watches.len() != before;
    for lease in shown {
        // A scene's stand-in picture needs no stream.
        if s.fleet.watches.contains_key(&lease) || s.fleet.pictures.contains_key(&lease) {
            continue;
        }
        let Some((handle, events)) = s.outbox.as_ref().and_then(|o| o.screen(lease.clone())) else {
            continue;
        };
        let latest = Arc::new(Mutex::new(Latest::default()));
        let fed = Arc::new(AtomicU64::new(0));
        let surface = rune::NativeSurface::new();
        let (thread_latest, thread_fed, wake) = (latest.clone(), fed.clone(), s.fleet.waker.clone());
        let thread_surface = surface.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("mirror {lease}"))
            .spawn(move || decode(events, thread_surface, thread_latest, thread_fed, wake));
        if spawned.is_err() {
            continue;
        }
        s.fleet.watches.insert(
            lease,
            Watch {
                handle,
                latest,
                fed,
                seen: 0,
                surface,
                shown: false,
                size: (0, 0),
                failed: None,
                fps: None,
                interrupted: None,
                landscape: false,
            },
        );
        changed = true;
    }
    for watch in s.fleet.watches.values_mut() {
        let fed = watch.fed.load(Ordering::SeqCst);
        if fed == watch.seen {
            continue;
        }
        watch.seen = fed;
        let mut latest = watch
            .latest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(size) = latest.size {
            changed |= watch.size != size || !watch.shown;
            watch.size = size;
            watch.shown = true;
        }
        changed |= watch.interrupted != latest.interrupted || watch.fps != latest.fps;
        watch.fps = latest.fps;
        watch.interrupted = latest.interrupted;
        if let Some(failed) = latest.failed.take() {
            watch.failed = Some(failed);
            changed = true;
        }
    }
    changed
}
