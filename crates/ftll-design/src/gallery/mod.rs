//! The gallery: every component of DESIGN.md section 5 in every state, the rune-kit bridge and
//! the reference screens, as scenes named `area/component/state`. The `ftll-gallery` binary
//! opens it; the design tests render every scene through `rune::Runtime`.

mod data;
mod fixtures;
pub mod meter;
mod scenes;
mod screens;

pub use scenes::{INDEX, SCENES, draw};

use rune::{App, AppSpec, Cx, El, Key, KeyEvent, TextEdit, Tx};
use rune_kit::diff::DiffState;

use crate::theme::glass::{Admission, BlurSlot};
use crate::theme::{self, Theme, motion};
use crate::window::{self, FAMILIES, FONTS, WindowLook};

/// What a scene draws into besides its root: the window's width, and the overlay layer rune-kit
/// puts menus, popovers and dialogs on.
pub struct Frame {
    pub width: f32,
    pub height: f32,
    pub overlays: Vec<El>,
}

/// The thread's last reply: settled mid-sentence for stills, or streaming for the perf runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reply {
    Settled,
    Streaming { shown: usize, started: Option<f64> },
}

impl Reply {
    fn streaming() -> Reply {
        Reply::Streaming {
            shown: 0,
            started: None,
        }
    }

    /// Words of the reply on screen.
    pub fn words(self) -> usize {
        match self {
            Reply::Settled => data::MID_STREAM,
            Reply::Streaming { shown, .. } => shown,
        }
    }
}

/// Events a timed native run schedules, in seconds from launch.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TimedRun {
    pub palette_at: Option<f64>,
    pub quit_at: Option<f64>,
}

pub struct G {
    pub scene: &'static str,
    pub palette: bool,
    /// The window's one transient blur, and what the palette and side overlay draw with.
    pub blur: BlurSlot,
    pub palette_glass: Admission,
    pub panel_glass: Admission,
    pub approval: bool,
    /// The right panel, opened over main in a window too narrow to dock it.
    pub panel_open: bool,
    pub reply: Reply,
    pub focused: bool,
    /// No mark breathes: the layout with nothing running, for the idle run.
    pub still: bool,
    pub no_blur: bool,
    pub timed: TimedRun,
    pub look: WindowLook,
    pub diff: DiffState,
    /// What is typed in the palette.
    pub query: TextEdit,
}

impl Default for G {
    fn default() -> G {
        G {
            scene: scenes::INDEX,
            palette: false,
            blur: BlurSlot::default(),
            palette_glass: Admission::Pending,
            panel_glass: Admission::Pending,
            approval: true,
            panel_open: false,
            reply: Reply::Settled,
            focused: true,
            still: false,
            no_blur: false,
            timed: TimedRun::default(),
            look: WindowLook::default(),
            diff: data::diff(),
            query: TextEdit::new("out"),
        }
    }
}

impl G {
    pub fn open(&mut self, scene: &'static str) {
        self.scene = scene;
        self.palette = scene == "screen/palette";
        self.reply = if scene.starts_with("perf/thread-streaming") {
            Reply::streaming()
        } else {
            Reply::Settled
        };
        self.approval = scene != "motion/approval/arrive";
        self.still = scene == "perf/idle";
        self.panel_open = scene == "screen/thread-narrow-panel";
    }

    /// The palette's glass's seat in the window's blur slot.
    pub fn palette_seat(&mut self) -> (&mut BlurSlot, &mut Admission) {
        (&mut self.blur, &mut self.palette_glass)
    }

    /// The side overlay's glass's seat in the window's blur slot.
    pub fn panel_seat(&mut self) -> (&mut BlurSlot, &mut Admission) {
        (&mut self.blur, &mut self.panel_glass)
    }
}

/// The theme for this view: the system's, unless the run prices the glass.
pub fn theme(s: &G, cx: &Cx<G>) -> Theme {
    let th = Theme::from_cx(cx).focused(s.focused && !s.still);
    if s.no_blur { th.without_blur() } else { th }
}

pub fn view(s: &G, cx: &mut Cx<G>) -> El {
    let th = theme(s, cx);
    theme::install(&th, cx);
    let (width, height) = cx.window_size();
    let mut frame = Frame {
        width,
        height,
        overlays: Vec::new(),
    };
    let body = scenes::draw(s.scene, &th, s, &mut frame);
    rune::el().w_full().h_full().child(body).children(frame.overlays)
}

pub fn poll(s: &mut G, now: f64, tx: &mut Tx) -> bool {
    BlurSlot::poll(s, tx, |s: &mut G| &mut s.blur);
    let mut changed = false;
    if let Some(at) = s.timed.palette_at {
        if now >= at {
            s.timed.palette_at = None;
            s.palette = true;
            changed = true;
        } else {
            tx.wake_at(at);
        }
    }
    if let Some(at) = s.timed.quit_at {
        if now >= at { tx.quit() } else { tx.wake_at(at) }
    }
    stream(s, now, tx) || changed
}

fn stream(s: &mut G, now: f64, tx: &mut Tx) -> bool {
    let Reply::Streaming { shown, started } = &mut s.reply else {
        return false;
    };
    let start = *started.get_or_insert(now);
    let want = (((now - start) * data::WORDS_PER_SECOND) as usize).min(data::STREAM_WORDS);
    if want < data::STREAM_WORDS {
        tx.wake_at(now + motion::STREAM_FLUSH);
    }
    if want == *shown {
        return false;
    }
    *shown = want;
    true
}

pub fn on_key(s: &mut G, ev: &KeyEvent, _: &mut Tx) -> bool {
    match &ev.key {
        Key::Text(t) if t.eq_ignore_ascii_case("k") => s.palette = !s.palette,
        Key::Text(t) if t.eq_ignore_ascii_case("a") => s.approval = !s.approval,
        Key::Text(t) if t.eq_ignore_ascii_case("p") => s.panel_open = !s.panel_open,
        Key::Text(t) if t.eq_ignore_ascii_case("s") => s.reply = Reply::streaming(),
        Key::Escape if s.palette => s.palette = false,
        Key::Escape if s.panel_open => s.panel_open = false,
        _ => return false,
    }
    true
}

pub fn on_focus(s: &mut G, focused: bool, _: &mut Tx) {
    s.focused = focused;
}

/// The gallery as an app: every scene, the bundled fonts, the stream and the keys, with the
/// design's window setup. `init` makes the starting state.
pub fn app(init: fn() -> G, look: WindowLook) -> App<G> {
    let spec = AppSpec::<G> {
        scenes: SCENES,
        fonts: FONTS,
        families: FAMILIES,
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new("FTLL gallery", (1440.0, 900.0), init, view)
    };
    window::apply(App::new(spec).on_focus(on_focus), look)
}

/// The window size a scene is drawn at; `ftll-gallery --scene-sizes` lists them.
pub fn size(scene: &str) -> (f32, f32) {
    let area = |p: &str| scene.starts_with(p);
    if scene.starts_with("screen/thread-narrow") {
        (1000.0, 760.0)
    } else if area("screen/") || area("perf/") || area("float/") || area("motion/") {
        (1440.0, 900.0)
    } else if area("kit/markdown/")
        || area("kit/code/")
        || area("kit/diff/")
        || scene == "transcript/markdown/settled"
    {
        (960.0, 720.0)
    } else if area("dock/") || area("transcript/") || area("fleet/decision/") || area("bar/") || area("kit/")
    {
        (960.0, 460.0)
    } else if area("fleet/machine/") || area("board/lane/") || area("empty/") {
        (720.0, 360.0)
    } else {
        (560.0, 240.0)
    }
}
