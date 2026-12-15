//! Live mirrors (F1, docs/FLEET.md §5.2): a leased device's screen while it is on screen. Each
//! mirror the view shows gets a [`Watch`]: the commander streams Simlock's frames to it
//! ([`ftll_client::Outbox::screen`]), a thread of its own decodes them (`ftll-video`), keeps only
//! the newest picture and wakes the window. [`poll`] moves that picture into the mirror's
//! `rune::Pixels`, which is all a new frame costs the UI thread. A mirror that leaves the screen
//! drops its watch, which ends the stream and the host's capture.

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use ftll_client::{ScreenEvent, ScreenEvents, ScreenHandle};
use ftll_protocol::fleet::{Input, Touch};

use crate::app::State;

/// The newest decoded picture, or why there will be none.
#[derive(Default)]
struct Latest {
    picture: Option<ftll_video::Picture>,
    /// A picture failed to decode and the next good keyframe hasn't come yet.
    interrupted: bool,
    failed: Option<String>,
}

/// One watched device.
pub struct Watch {
    handle: ScreenHandle,
    latest: Arc<Mutex<Latest>>,
    fed: Arc<AtomicU64>,
    seen: u64,
    /// What the mirror draws; replaced in place as frames come.
    pub pixels: Option<rune::Pixels>,
    /// The picture's size in device pixels, for mapping a pointer onto the device.
    pub size: (u32, u32),
    pub failed: Option<String>,
    /// A bad picture: the last good one shows, marked, until a keyframe decodes.
    pub interrupted: bool,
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
    latest: Arc<Mutex<Latest>>,
    fed: Arc<AtomicU64>,
    wake: Option<rune::Waker>,
) {
    let mut splitter = ftll_video::FrameSplitter::new();
    let mut decoder = ftll_video::Decoder::new();
    let fail = |why: String| publish(&latest, &fed, wake.as_ref(), |l| l.failed = Some(why));
    let mut interrupted = false;
    while let Some(event) = events.blocking_recv() {
        match event {
            ScreenEvent::Watching => {
                splitter = ftll_video::FrameSplitter::new();
                decoder = ftll_video::Decoder::new();
            }
            ScreenEvent::Bytes(bytes) => {
                let frames = match splitter.push(&bytes) {
                    Ok(frames) => frames,
                    Err(error) => return fail(format!("The device's screen couldn't be read: {error}")),
                };
                let (mut newest, was) = (None, interrupted);
                for frame in &frames {
                    match decoder.push(frame) {
                        Ok(Some(picture)) => {
                            newest = Some(picture);
                            interrupted = false;
                        }
                        Ok(None) => {}
                        Err(ftll_video::Error::Ended(reason)) => {
                            return fail(format!("The device's lease ended ({reason})."));
                        }
                        // A bad picture: the last good one stays, marked, until the decoder picks
                        // up again at the next keyframe.
                        Err(error) if error.recoverable() => interrupted = true,
                        Err(error) => {
                            return fail(format!("The device's screen couldn't be decoded: {error}"));
                        }
                    }
                }
                if newest.is_some() || interrupted != was {
                    publish(&latest, &fed, wake.as_ref(), |l| {
                        if let Some(picture) = newest {
                            l.picture = Some(picture);
                        }
                        l.interrupted = interrupted;
                    });
                }
            }
            ScreenEvent::Interrupted => {}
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
        let (thread_latest, thread_fed, wake) = (latest.clone(), fed.clone(), s.fleet.waker.clone());
        let spawned = std::thread::Builder::new()
            .name(format!("mirror {lease}"))
            .spawn(move || decode(events, thread_latest, thread_fed, wake));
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
                pixels: None,
                size: (0, 0),
                failed: None,
                interrupted: false,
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
        // A new picture of the same size is only new pixels: `Pixels::set` wakes the window and
        // its next frame uploads them, so the view isn't built again for it. Only what the view
        // reads (the first picture, its size, interrupted, failed) rebuilds it (Q2).
        if let Some(picture) = latest.picture.take() {
            let size = (picture.width, picture.height);
            changed |= watch.size != size;
            watch.size = size;
            match &watch.pixels {
                Some(pixels) => pixels.set(picture.width, picture.height, picture.rgba),
                None => {
                    watch.pixels = Some(rune::Pixels::from_rgba(
                        picture.width,
                        picture.height,
                        picture.rgba,
                    ));
                    changed = true;
                }
            }
        }
        changed |= watch.interrupted != latest.interrupted;
        watch.interrupted = latest.interrupted;
        if let Some(failed) = latest.failed.take() {
            watch.failed = Some(failed);
            changed = true;
        }
    }
    changed
}
