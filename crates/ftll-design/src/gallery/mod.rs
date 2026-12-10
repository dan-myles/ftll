//! The gallery: every v3 part in every state, the dither modes, the rune-kit bridge, the
//! reference screens and onboarding, as scenes named `area/component/state`. The `ftll-gallery`
//! binary opens it; the design tests render every scene through `rune::Runtime`.

mod data;
mod fixtures;
pub mod meter;
pub mod onboarding;
mod scenes;
mod screens;

pub use scenes::{INDEX, SCENES, draw};

use rune::{App, AppSpec, Cx, El, Key, KeyEvent, TextEdit, Tx};
use rune_kit::diff::DiffState;

use crate::parts::BrandPlace;
use crate::theme::glass::{Admission, BlurSlot};
use crate::theme::motion::{Decode, Pacer};
use crate::theme::{self, Texture, Theme, motion};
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
    /// The agent is writing: the thinking strip steps under the reply.
    pub writing: bool,
    /// Steps live dither at 12 fps while anything live is on screen.
    pub pacer: Pacer,
    /// The bar's waiting label, decoding after a state change (`w`).
    pub decode: Decode,
    /// Which of Fleet's decisions has the ticks (`j` moves them).
    pub decision_focus: usize,
    /// Where the sidebar shows the mark.
    pub brand: BrandPlace,
    /// The candidate dither placements DESIGN-v3 review asked for (Fleet's horizon band, the
    /// panel's dithered edge). Rendered for comparison and judged not clean, so off by default.
    pub presence: bool,
    pub texture: Texture,
    pub capitals: bool,
    /// The onboarding step on screen (`n` moves on).
    pub step: onboarding::Step,
    /// Frames polled since launch: the hero's card mounts on the second, because Rune lands an
    /// entrance on the first frame at once and the card must rise after the mark begins.
    pub polls: u32,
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
            writing: false,
            pacer: Pacer::default(),
            decode: Decode::default(),
            decision_focus: 0,
            brand: BrandPlace::default(),
            presence: false,
            texture: Texture::Full,
            capitals: false,
            step: onboarding::Step::Hero,
            polls: 0,
            no_blur: false,
            timed: TimedRun::default(),
            look: LOOK,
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
        self.panel_open = scene == "screen/thread-narrow-panel";
        self.writing = matches!(
            scene,
            "screen/thread" | "screen/thread-narrow" | "screen/palette" | "transcript/running/writing"
        ) || scene.starts_with("perf/thread-streaming")
            || scene == "perf/live";
        self.brand = if scene.ends_with("brand-title-row") {
            BrandPlace::TitleRow
        } else {
            BrandPlace::Header
        };
        self.presence = scene.ends_with("-presence");
        self.texture = match scene {
            "dither/texture/quiet" => Texture::Quiet,
            "dither/texture/off" => Texture::Off,
            _ => Texture::Full,
        };
        self.capitals = capitals(scene);
        self.step = match scene {
            "onboarding/providers" => onboarding::Step::Providers,
            "onboarding/installing" | "perf/live" => onboarding::Step::Installing,
            "onboarding/answered" => onboarding::Step::Answered,
            _ => onboarding::Step::Hero,
        };
    }

    /// Whether live dither is on screen, so the pacer steps it.
    pub fn live(&self) -> bool {
        let onboarding = self.scene.starts_with("onboarding/")
            || self.scene.starts_with("motion/onboarding")
            || self.scene == "perf/live";
        self.writing
            || (onboarding && self.step == onboarding::Step::Installing)
            || self.scene.starts_with("dither/progress")
            || self.scene.starts_with("dither/thinking")
            || self.scene == "dither/specimen"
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

/// The theme for this view: the system's, with the scene's texture and label case, unless the
/// run prices the glass.
pub fn theme(s: &G, cx: &Cx<G>) -> Theme {
    let th = Theme::from_cx(cx).texture(s.texture).capitals(s.capitals);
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
    if s.polls < 2 {
        s.polls += 1;
        if s.polls == 2 {
            // No input caused this commit, so ask Rune to play the card's entrance.
            tx.animated();
            changed = true;
        }
    }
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
    changed |= s.pacer.poll(s.live(), now, tx);
    changed |= s.decode.poll(now, tx);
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

pub fn on_key(s: &mut G, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match &ev.key {
        Key::Text(t) if t.eq_ignore_ascii_case("k") => s.palette = !s.palette,
        Key::Text(t) if t.eq_ignore_ascii_case("a") => s.approval = !s.approval,
        Key::Text(t) if t.eq_ignore_ascii_case("p") => s.panel_open = !s.panel_open,
        Key::Text(t) if t.eq_ignore_ascii_case("s") => s.reply = Reply::streaming(),
        Key::Text(t) if t.eq_ignore_ascii_case("j") => s.decision_focus = (s.decision_focus + 1) % 3,
        Key::Text(t) if t.eq_ignore_ascii_case("n") => s.step = s.step.next(),
        Key::Text(t) if t.eq_ignore_ascii_case("w") => s.decode.start(tx.clock()),
        Key::Escape if s.palette => s.palette = false,
        Key::Escape if s.panel_open => s.panel_open = false,
        _ => return false,
    }
    true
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
    window::apply(App::new(spec), look)
}

/// The window size a scene is drawn at; `ftll-gallery --scene-sizes` lists them.
pub fn size(scene: &str) -> (f32, f32) {
    let area = |p: &str| scene.starts_with(p);
    if scene == "logo/app-icon" {
        let side = crate::theme::logo::ICON_CANVAS;
        (side, side)
    } else if scene.starts_with("logo/") {
        (1200.0, 400.0)
    } else if scene.starts_with("screen/thread-narrow") {
        (1000.0, 760.0)
    } else if area("screen/") || area("perf/") || area("float/") || area("motion/") || area("onboarding/") {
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
    } else if area("pane/sidebar/") {
        (560.0, 760.0)
    } else if scene == "dither/specimen" || scene == "empty/state/needs-you" {
        (1200.0, 760.0)
    } else if area("dither/")
        || area("fleet/machine/")
        || area("board/lane/")
        || area("empty/")
        || area("pixel/")
    {
        (720.0, 360.0)
    } else {
        (560.0, 240.0)
    }
}

/// Whether `scene` shows labels in v3's mono capitals (the Settings option) rather than v3.1's
/// sentence case.
pub fn capitals(scene: &str) -> bool {
    matches!(scene, "pixel/label/caps" | "pixel/label/decode")
}

/// The gallery's window: v3's flush plane, so its screens stay the specimens they were drawn as.
/// The app puts its backdrop behind the sidebar (`ftll_ui::APP_LOOK`).
pub const LOOK: WindowLook = WindowLook {
    translucent: false,
    frame: crate::window::Frame::Flush,
    glass: crate::theme::wallpaper::Glass::Solid,
    emulate: None,
    backdrop: None,
    frost: crate::theme::backdrop::FROST,
    inset: crate::window::Inset::Shared,
    chrome: crate::window::ChromeMaterial::Solid,
    title: crate::window::TitlePlace::Bar,
};
