//! The 3D tab (B1, docs/FLEET.md §9.4): a thread's Baku scene as its agent builds it, a frame per
//! committed edit, live while the tab is on screen.
//!
//! - **Watching costs nothing hidden.** The tab on screen holds one [`Watch`]; anything else drops
//!   it, which closes the stage lane, which stops the machine rendering.
//! - **Off the UI thread.** A small thread moves the stage lane's events into [`Watch::inbox`] and
//!   wakes the window; Rune's image cache decodes each PNG off the UI thread too. The UI thread
//!   only takes what arrived and draws.
//! - **The filmstrip** keeps the last [`MAX_FRAMES`] takes' frames. Stepping through them only
//!   looks; it never touches the agent's scene.

pub mod scenes;
#[cfg(test)]
mod tests;
pub mod view;

use std::sync::{Arc, Mutex, PoisonError};

use ftll_client::{StageEvent, StageHandle};
use ftll_protocol::scene::{Quality, Stage, Up};
use ftll_protocol::{ItemStatus, ThreadId, TurnItem, TurnItemBody};

use crate::app::State;

/// Frames kept for the filmstrip, one per take, newest last.
pub const MAX_FRAMES: usize = 60;
/// How far a point of drag turns the camera, in radians.
pub const TURN: f32 = 0.012;
/// The tool an agent builds scenes with, as OpenCode names it.
pub const TOOL: &str = "ftll_3d";

/// One take's newest frame.
#[derive(Clone)]
pub struct Frame {
    pub take: u32,
    pub image: rune::Image,
    pub draft: bool,
    /// A serial, so each new picture is a new element and cross-fades in.
    pub serial: u64,
    /// The camera framed anew for it (the model outgrew the frames before it): a cut, not a
    /// cross-fade between two framings (`ftll_protocol::scene::FrameHead::reframed`).
    pub reframed: bool,
}

impl Frame {
    fn ready(&self) -> bool {
        self.image.is_ready() && self.image.error().is_none()
    }
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Frame")
            .field("take", &self.take)
            .field("draft", &self.draft)
            .field("serial", &self.serial)
            .field("reframed", &self.reframed)
            .finish()
    }
}

/// The scene on screen.
pub struct Watch {
    pub thread: ThreadId,
    handle: Option<StageHandle>,
    inbox: Arc<Mutex<Vec<StageEvent>>>,
    pub stage: Stage,
    pub frames: Vec<Frame>,
    /// The filmstrip frame looked at, by take; `None` follows the newest.
    pub picked: Option<u32>,
    pub failed: Option<String>,
    pub interrupted: bool,
    pub yaw: f32,
    pub pitch: f32,
    /// Magnification of the decoded image, including a picked historical frame.
    pub zoom: f32,
    pub closed: bool,
    /// The camera where a drag began.
    grab: (f32, f32),
    /// The frame size last sent up.
    sent: (u32, u32),
    /// The camera has turned once: the drag hint has done its job.
    pub orbited: bool,
    serial: u64,
    decoded: Option<u64>,
    /// Motion (A1): the take drawn now, and the one drawn before it, which stays under the new
    /// one while it fades in, so a change of take never shows the empty well between.
    pub drawn: Option<u32>,
    pub behind: Option<u32>,
    /// The last change of take was yours (a pick, a step, a turn), not a new take arriving: the
    /// filmstrip's outline moves to it rather than arriving with the new take.
    pub stepped: bool,
}

/// The 3D tab's state.
#[derive(Default)]
pub struct ThreeD {
    pub waker: Option<rune::Waker>,
    pub images: Option<Arc<rune::ImageCache>>,
    pub watch: Option<Watch>,
    history: Option<History>,
}

/// Only new calls and calls still in flight can change the tab. A tool's
/// completion can update its item in place without growing the transcript.
struct History {
    thread: ThreadId,
    seen: usize,
    pending: Vec<usize>,
    has_scene: bool,
}

impl History {
    fn update(&mut self, items: &[TurnItem]) -> bool {
        self.pending.extend(
            (self.seen..items.len())
                .filter(|&i| matches!(&items[i].body, TurnItemBody::Tool { name, .. } if name == TOOL)),
        );
        self.seen = items.len();
        let mut opened = false;
        self.pending.retain(|&i| {
            let item = &items[i];
            let TurnItemBody::Tool { name, input, .. } = &item.body else {
                return false;
            };
            if name != TOOL || input["action"] == "describe" {
                return false;
            }
            if item.status == ItemStatus::Completed {
                self.has_scene = true;
                opened |= input["action"] == "open";
            }
            item.status == ItemStatus::Running
        });
        opened
    }
}

impl ThreeD {
    pub fn set_cache(&mut self, cache: rune::ImageCache, waker: rune::Waker) {
        self.images = Some(Arc::new(cache));
        self.waker = Some(waker);
    }
}

impl Watch {
    /// A watch of `thread` fed by `handle` (`None`: a scene's stand-in, fed by hand).
    pub fn new(thread: ThreadId, handle: Option<StageHandle>) -> Self {
        Self {
            thread,
            handle,
            inbox: Arc::default(),
            stage: Stage::default(),
            frames: Vec::new(),
            picked: None,
            failed: None,
            interrupted: false,
            yaw: START.0,
            pitch: START.1,
            zoom: 1.,
            closed: false,
            grab: START,
            sent: (0, 0),
            orbited: false,
            serial: 0,
            decoded: None,
            drawn: None,
            behind: None,
            stepped: false,
        }
    }

    /// The frame to draw: the picked take's, else the newest, whichever has decoded. While a new
    /// one decodes, the one drawn stays.
    pub fn display(&self) -> Option<&Frame> {
        let ready = |f: &&Frame| f.ready();
        let wanted = match self.picked {
            Some(take) => self.frames.iter().rev().filter(|f| f.take == take).find(ready),
            None => self.frames.iter().rev().find(ready),
        };
        wanted.or_else(|| self.frame_of(self.drawn?))
    }

    /// `take`'s newest decoded frame.
    pub fn frame_of(&self, take: u32) -> Option<&Frame> {
        self.frames
            .iter()
            .rev()
            .filter(|f| f.take == take)
            .find(|f| f.ready())
    }

    /// Whether takes `a` and `b` share a framing: no take after the earlier, up to and including
    /// the later, was reframed. A change of take between framings cuts rather than cross-fades.
    pub fn same_framing(&self, a: u32, b: u32) -> bool {
        let (lo, hi) = (a.min(b), a.max(b));
        !self
            .frames
            .iter()
            .any(|f| f.reframed && f.take > lo && f.take <= hi)
    }

    /// Keep the last take behind the new one and redraw when either the picture or strip changes.
    pub fn settle(&mut self) -> bool {
        // A new thumbnail can finish decoding while the viewer stays on a picked take.
        let decoded = self.frames.last().filter(|f| f.ready()).map(|f| f.serial);
        let arrived = decoded != self.decoded;
        self.decoded = decoded;
        let now = self.display().map(|f| f.take);
        if now == self.drawn {
            return arrived;
        }
        self.behind = self.drawn;
        self.drawn = now;
        true
    }

    /// The frame to show: the picked take's, else the newest.
    pub fn shown(&self) -> Option<&Frame> {
        match self.picked {
            Some(take) => self.frames.iter().rev().find(|f| f.take == take),
            None => self.frames.last(),
        }
    }

    /// Adds `image` as `take`'s frame: a newer picture of a take replaces its last one.
    pub fn add(&mut self, take: u32, image: rune::Image, quality: Quality) {
        self.add_framed(take, image, quality, false);
    }

    /// [`Watch::add`], saying whether the camera framed anew for this picture.
    pub fn add_framed(&mut self, take: u32, image: rune::Image, quality: Quality, reframed: bool) {
        self.serial += 1;
        let frame = Frame {
            take,
            image,
            draft: quality == Quality::Draft,
            serial: self.serial,
            reframed,
        };
        match self.frames.iter().position(|f| f.take == take) {
            Some(i) => {
                self.frames.remove(i);
            }
            None if self.frames.len() >= MAX_FRAMES => {
                // A long run must not evict the take someone is comparing.
                let oldest = usize::from(self.picked == Some(self.frames[0].take));
                self.frames.remove(oldest);
            }
            None => {}
        }
        self.frames.push(frame);
        self.stepped = false;
        self.settle();
    }

    fn send(&self, up: Up) {
        if let Some(handle) = &self.handle {
            handle.send(up);
        }
    }
}

impl State {
    /// Whether the open thread has a 3D scene: its agent called `ftll_3d`.
    pub fn thread_has_scene(&self) -> bool {
        self.three_d
            .history
            .as_ref()
            .is_some_and(|h| h.has_scene && Some(&h.thread) == self.selected.as_ref())
    }

    pub(crate) fn scene_available(&self) -> bool {
        self.thread_has_scene()
            || crate::machines::thread::of_selected(self)
                .and_then(|id| crate::fleet::host(self, &id))
                .is_some_and(|host| {
                    host.capabilities
                        .iter()
                        .any(|c| c.key == "3d" && c.state == ftll_protocol::fleet::CapState::Available)
                })
    }

    pub fn scene_reset(&mut self) {
        if let Some(w) = self.three_d.watch.as_mut() {
            w.zoom = 1.;
            w.orbited = false;
            if (w.yaw, w.pitch) != START && !w.closed {
                (w.yaw, w.pitch) = START;
                w.send(Up::Orbit {
                    yaw: w.yaw,
                    pitch: w.pitch,
                    done: true,
                });
            }
        }
    }

    pub fn scene_live(&mut self) {
        if let Some(watch) = self.three_d.watch.as_mut() {
            watch.picked = None;
            watch.stepped = true;
            watch.settle();
        }
    }

    /// Steps the filmstrip by `by` takes; past the newest follows the newest again.
    pub fn scene_step(&mut self, by: i32) {
        let Some(watch) = self.three_d.watch.as_mut() else {
            return;
        };
        let takes: Vec<u32> = watch
            .frames
            .iter()
            .filter(|f| f.ready())
            .map(|f| f.take)
            .collect();
        if takes.is_empty() {
            return;
        }
        let at = watch
            .picked
            .and_then(|t| takes.iter().position(|x| *x == t))
            .unwrap_or(takes.len() - 1) as i32;
        let to = (at + by).clamp(0, takes.len() as i32 - 1) as usize;
        self.scene_pick(takes[to]);
    }

    /// Looks at take `take` in the filmstrip.
    pub fn scene_pick(&mut self, take: u32) {
        if let Some(watch) = self.three_d.watch.as_mut() {
            let newest = watch.frames.iter().rev().find(|f| f.ready()).map(|f| f.take);
            watch.picked = (Some(take) != newest).then_some(take);
            watch.stepped = true;
            watch.settle();
        }
    }

    /// A drag on the frame turns the viewport camera. `phase` 0 starts, 1 moves, 2 ends.
    pub fn scene_orbit(&mut self, phase: u8, dx: f32, dy: f32) {
        let Some(watch) = self.three_d.watch.as_mut() else {
            return;
        };
        if watch.closed {
            return;
        }
        if phase == 0 {
            watch.grab = (watch.yaw, watch.pitch);
        }
        watch.orbited = true;
        watch.yaw = watch.grab.0 - dx * TURN;
        watch.pitch = (watch.grab.1 + dy * TURN).clamp(-1.4, 1.4);
        // Looking around is looking at the newest take.
        watch.picked = None;
        watch.stepped = true;
        watch.settle();
        let up = Up::Orbit {
            yaw: watch.yaw,
            pitch: watch.pitch,
            done: phase == 2,
        };
        watch.send(up);
    }

    /// Tells the machine the size frames are shown at.
    pub fn scene_view(&mut self, width: u32, height: u32) {
        if let Some(watch) = self.three_d.watch.as_mut()
            && watch.sent != (width, height)
        {
            watch.sent = (width, height);
            watch.send(Up::View { width, height });
        }
    }
}

/// Starts the watch when the 3D tab comes on screen, drops it when it leaves, and takes what
/// arrived. True when the tab has something new to draw.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let mut changed = false;
    // The tab strip's question, answered once per transcript change (a scene's stand-in answers
    // it itself).
    let stand_in = s.three_d.watch.as_ref().is_some_and(|w| w.handle.is_none());
    if !stand_in && let Some(thread) = s.selected.as_ref().and_then(|id| s.store.threads.get(id)) {
        let history = &mut s.three_d.history;
        let had = history.as_ref().is_some_and(|h| h.has_scene);
        if history
            .as_ref()
            .is_some_and(|h| h.thread != thread.thread.id || h.seen > thread.items.len())
        {
            *history = None;
        }
        let history = history.get_or_insert_with(|| History {
            thread: thread.thread.id.clone(),
            seen: 0,
            pending: Vec::new(),
            has_scene: false,
        });
        let opened = history.update(&thread.items);
        changed |= had != history.has_scene;
        if opened
            && s.three_d
                .watch
                .as_ref()
                .is_some_and(|w| w.closed || w.failed.is_some())
        {
            s.three_d.watch = None;
        }
    }
    let shown = (s.git.open
        && s.git.tab == crate::git::Tab::Scene
        && s.thread_has_scene()
        && crate::home::conversation_visible(s)
        && s.git.overview.is_none())
    .then(|| s.thread().map(|t| t.thread.id.clone()))
    .flatten();
    let keep = shown.is_some() && s.three_d.watch.as_ref().map(|w| &w.thread) == shown.as_ref();
    if !keep {
        if !stand_in || shown.is_none() {
            changed |= s.three_d.watch.take().is_some();
        }
        if let Some(thread) = shown
            && s.three_d.watch.is_none()
            && let Some((handle, mut events)) = s.outbox.as_ref().and_then(|o| o.stage(thread.clone()))
        {
            let inbox = Arc::new(Mutex::new(Vec::new()));
            let (into, wake) = (inbox.clone(), s.three_d.waker.clone());
            let spawned = std::thread::Builder::new()
                .name(format!("stage {thread}"))
                .spawn(move || {
                    while let Some(event) = events.blocking_recv() {
                        into.lock().unwrap_or_else(PoisonError::into_inner).push(event);
                        if let Some(wake) = &wake {
                            wake();
                        }
                    }
                });
            if spawned.is_ok() {
                let mut watch = Watch::new(thread, Some(handle));
                watch.inbox = inbox;
                s.three_d.watch = Some(watch);
                changed = true;
            }
        }
    }
    if s.three_d.watch.as_ref().is_some_and(|w| w.handle.is_some()) {
        let (w, h) = view::view_size(s.panel_wanted(), 2.0);
        s.scene_view(w, h);
    }
    // The app's setup gives the cache its waker; without one (a test), it is made here.
    if s.three_d.images.is_none() {
        let wake = s.three_d.waker.clone();
        s.three_d.images = Some(Arc::new(rune::ImageCache::new(Arc::new(move || {
            if let Some(wake) = &wake {
                wake();
            }
        }))));
    }
    let images = s.three_d.images.clone();
    let Some(watch) = s.three_d.watch.as_mut() else {
        return changed;
    };
    let arrived: Vec<StageEvent> =
        std::mem::take(&mut *watch.inbox.lock().unwrap_or_else(PoisonError::into_inner));
    for event in arrived {
        changed = true;
        match event {
            StageEvent::Watching => {
                watch.interrupted = false;
                watch.failed = None;
            }
            StageEvent::Stage(stage) => watch.stage = stage,
            StageEvent::Frame(head, png) => {
                if let Some(images) = &images {
                    watch.add_framed(head.take, images.load(png), head.quality, head.reframed);
                }
            }
            StageEvent::Interrupted => watch.interrupted = true,
            StageEvent::Failed(error) if error.code == ftll_protocol::ErrorCode::NotFound => {
                watch.interrupted = false;
                watch.stage.busy = None;
                watch.closed = true;
            }
            StageEvent::Failed(error) => watch.failed = Some(error.message),
        }
    }
    // A picture still decoding is drawn when it is ready; the cache wakes the window for it.
    // Motion (A1): what the stage says and a newly decoded take are the scene's own beats: they
    // move (a take fading in over the last, the filmstrip making room), never land at once.
    if watch.settle() {
        changed = true;
    }
    if changed {
        tx.animated();
    }
    changed
}

/// A scene's stand-in: `watch` shown for the open thread, as if its agent had built a scene.
pub fn stand_in(s: &mut State, watch: Watch) {
    if let Some(thread) = s.thread() {
        let len = thread.items.len();
        s.three_d.history = Some(History {
            thread: thread.thread.id.clone(),
            seen: len,
            pending: Vec::new(),
            has_scene: true,
        });
    }
    s.three_d.watch = Some(watch);
}

/// Where the viewport camera starts, as the machine's own (`ftll_satellite::baku::stage::START`).
pub const START: (f32, f32) = (-0.9, 0.42);
