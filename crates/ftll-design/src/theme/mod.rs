//! FTLL's tokens, version 2: glass over a lit field. Every colour, radius, shadow, blur, type
//! style and spring the UI uses comes from this module; the source lint (`audit::source`) fails
//! any other file that names one.

pub mod elevation;
pub mod glass;
pub mod motion;
pub mod syntax;
pub mod text;

use rune::{Color, Cx, El, el, oklch, oklcha};

/// The 4 pt grid.
pub mod space {
    pub const X1: f32 = 4.0;
    pub const X2: f32 = 8.0;
    pub const X3: f32 = 12.0;
    pub const X4: f32 = 16.0;
    pub const X5: f32 = 20.0;
    pub const X6: f32 = 24.0;
    /// The content margin.
    pub const X8: f32 = 32.0;
    /// Onboarding card padding.
    pub const X10: f32 = 40.0;
}

pub mod size {
    /// Window edge to a pane, and pane to pane.
    pub const GUTTER: f32 = 8.0;
    pub const ROW: f32 = 30.0;
    pub const CONTROL: f32 = 30.0;
    /// The top band of a region; the floating bar is `BAR - GUTTER` tall inside it.
    pub const BAR: f32 = 52.0;
    pub const SIDEBAR: f32 = 264.0;
    /// Transcript and composer.
    pub const MEASURE: f32 = 720.0;
    /// Running prose, about 75 characters at 15 pt Geist.
    pub const PROSE: f32 = 640.0;
    pub const PANEL: f32 = 472.0;
    /// The right panel shrinks to this before it stops docking.
    pub const PANEL_MIN: f32 = 360.0;
    /// The main column never gets narrower: the approval actions and the composer's row fit.
    pub const MAIN_MIN: f32 = 520.0;
    /// The narrowest window that keeps the sidebar open.
    pub const SIDEBAR_FROM: f32 = 820.0;
    pub const TOOL_LINE: f32 = 28.0;
    /// Plan steps and palette items.
    pub const ITEM: f32 = 38.0;
    pub const MARK: f32 = 12.0;
    pub const GLYPH: f32 = 14.0;
    pub const KEY_CAP: f32 = 20.0;
    pub const CHIP: f32 = 24.0;
    pub const PILL: f32 = 26.0;
    pub const FIELD: f32 = 36.0;
    pub const PALETTE: f32 = 660.0;
    pub const DIALOG: f32 = 480.0;
    pub const TOAST: f32 = 360.0;
    pub const MENU: f32 = 200.0;
    /// The send button, round.
    pub const SEND: f32 = 30.0;
}

/// Continuous-corner radii. Nested shapes are concentric: inner = outer - inset.
pub mod radius {
    /// Key caps, chips, pickers.
    pub const CHIP: f32 = 6.0;
    /// Buttons, rows, fields, tab thumbs.
    pub const CONTROL: f32 = 9.0;
    /// Cards, option rows, the top bar.
    pub const CARD: f32 = 14.0;
    /// Sidebar, right panel, composer, approval dock.
    pub const PANE: f32 = 18.0;
    /// Palette, dialogs.
    pub const FLOAT: f32 = 22.0;
    /// Board cards, as DESIGN.md section 4.3 sets them.
    pub const BOARD_CARD: f32 = 11.0;
    /// The onboarding card, the one exception to the scale.
    pub const ONBOARDING: f32 = 28.0;
    pub const SCALE: [f32; 5] = [CHIP, CONTROL, CARD, PANE, FLOAT];
    /// Square: a surface flush with the window's own edge, which keeps the window's corners.
    pub const NONE: f32 = 0.0;
    /// Half the height: only for marks, the count and state pills and the send button.
    pub const fn round(height: f32) -> f32 {
        height / 2.0
    }
}

/// Backdrop blur, Gaussian sigma in points.
pub mod blur {
    /// Persistent surfaces content scrolls under: bar, composer, approval dock, toasts.
    pub const BAR: f32 = 20.0;
    /// Transient surfaces: palette, menus, pickers, dialogs.
    pub const FLOAT: f32 = 26.0;
    /// Persistent blurred surfaces together cover at most this share of the window.
    pub const PERSISTENT_SHARE: f32 = 0.15;
}

/// How much of a role colour shows where it tints rather than fills: the only alphas the parts
/// and the kit bridge apply.
pub mod tint {
    /// A status colour behind its own text: a callout, a waiting chip.
    pub const WASH: f32 = 0.14;
    /// That status colour's border around the wash.
    pub const EDGE: f32 = 0.32;
    /// A row waiting on the commander.
    pub const WAITING_ROW: f32 = 0.10;
    /// Hover and press over a filled `action` control, in its own ink.
    pub const ON_ACTION_HOVER: f32 = 0.08;
    pub const ON_ACTION_PRESS: f32 = 0.14;
    /// A diff's changed words, over the changed line's tint.
    pub const CHANGED_WORDS: f32 = 0.28;
    /// The idle mark, quieter than the other states.
    pub const IDLE_MARK: f32 = 0.6;
    /// The breathing halo behind a running mark.
    pub const HALO: f32 = 0.22;
    /// The focus ring and a field's focus outline.
    pub const FOCUS: f32 = 0.5;
    /// The ring around a field whose value is invalid.
    pub const INVALID: f32 = 0.8;
    /// Key caps inside a button, against its label.
    pub const KEYS_IN_LABEL: f32 = 0.55;
}

/// The resolved tokens for one appearance and one set of system preferences.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub dark: bool,
    /// The system asked for less motion: no breath, no travel, no word fade.
    pub reduced_motion: bool,
    /// The system (or "Reduce glass") asked for less transparency: solid tints, no blur.
    pub solid: bool,
    /// `false` draws every material with its tint but no backdrop blur. For pricing the glass
    /// (`FTLL_NO_BLUR=1` in the gallery), never for users.
    pub blur: bool,
    /// The window has focus. Loops pause while it doesn't (`App::on_focus` feeds it).
    pub focused: bool,
    /// The system text size: every type size is multiplied by it.
    pub text_scale: f32,

    /// The window ground, under the field's light.
    pub base: Color,
    /// The field's one light, top left.
    pub light: Color,
    /// Opaque content surfaces: decisions, tiles, board cards, the plan.
    pub card: Color,
    pub ink: Color,
    pub ink2: Color,
    /// Meta only: times, counts, kinds. Done and offline marks.
    pub ink3: Color,
    /// Waiting on the commander. Nothing else is amber.
    pub signal: Color,
    /// `signal` as a small mark: darker in light mode, so a 12 pt mark reaches 3:1 on every
    /// light ground, transcript text under a bar included (DECISIONS, "Amber on light"). Fields
    /// and buttons keep `signal`.
    pub signal_mark: Color,
    pub on_signal: Color,
    /// Working.
    pub live: Color,
    /// Failed, removed lines.
    pub fail: Color,
    /// Added lines, passing checks. Not "done".
    pub ok: Color,
    /// The one filled button per surface.
    pub action: Color,
    pub on_action: Color,
    pub hover: Color,
    pub press: Color,
    pub select: Color,
    /// A recess in glass: code, fields, tracks, troughs.
    pub well: Color,
    pub add_bg: Color,
    pub del_bg: Color,
    /// Behind the palette and dialogs. Never blurs.
    pub scrim: Color,
    /// Glass tints, already solid when `solid` is set.
    pub pane: Color,
    pub bar: Color,
    pub float: Color,
    /// The rim light at the top of a surface's 1 pt edge.
    pub edge_hi: Color,
    /// The rim light at the bottom of the edge.
    pub edge_lo: Color,
    /// The neutral every shadow is drawn in.
    pub shadow: Color,
}

impl Theme {
    pub fn new(dark: bool) -> Theme {
        if dark { Self::dark() } else { Self::light() }
    }

    /// The theme for the window building this view, with the system's appearance, motion and
    /// transparency preferences.
    pub fn from_cx<S>(cx: &Cx<S>) -> Theme {
        Theme::new(cx.system_dark())
            .reduced_motion(cx.system_reduced_motion())
            .solid(cx.system_reduced_transparency())
            .text_scale(cx.system_text_scale())
    }

    pub fn reduced_motion(mut self, on: bool) -> Theme {
        self.reduced_motion = on;
        self
    }

    /// Solid tints and no blur in place of glass: the system's reduced transparency or the
    /// "Reduce glass" setting.
    pub fn solid(mut self, on: bool) -> Theme {
        if on && !self.solid {
            self.blur = false;
            let a = if self.dark { 0.94 } else { 0.96 };
            self.pane = self.pane.alpha(a);
            self.bar = self.bar.alpha(a);
            self.float = self.float.alpha(a);
        }
        self.solid |= on;
        self
    }

    pub fn text_scale(mut self, scale: f32) -> Theme {
        self.text_scale = scale;
        self
    }

    /// `style` at the system text size.
    pub fn text(&self, style: rune::TextStyle) -> rune::TextStyle {
        let k = self.text_scale;
        if k == 1.0 {
            return style;
        }
        rune::TextStyle {
            size: style.size * k,
            line_height: style.line_height * k,
            tracking: style.tracking * k,
            ..style
        }
    }

    pub fn focused(mut self, on: bool) -> Theme {
        self.focused = on;
        self
    }

    pub fn without_blur(mut self) -> Theme {
        self.blur = false;
        self
    }

    fn dark() -> Theme {
        let ink = oklch(0.965, 0.003, 262.0);
        let ok = oklch(0.80, 0.16, 155.0);
        let fail = oklch(0.70, 0.19, 24.0);
        Theme {
            dark: true,
            reduced_motion: false,
            solid: false,
            blur: true,
            focused: true,
            text_scale: 1.0,
            base: oklch(0.125, 0.004, 262.0),
            light: oklcha(0.50, 0.06, 256.0, 0.40),
            card: oklch(0.185, 0.005, 262.0),
            ink,
            ink2: oklch(0.78, 0.008, 262.0),
            ink3: oklch(0.64, 0.010, 262.0),
            signal: oklch(0.83, 0.155, 78.0),
            signal_mark: oklch(0.83, 0.155, 78.0),
            on_signal: oklch(0.20, 0.04, 78.0),
            live: oklch(0.76, 0.13, 240.0),
            fail,
            ok,
            action: oklch(0.975, 0.002, 262.0),
            on_action: oklch(0.16, 0.006, 262.0),
            hover: Color::WHITE.alpha(0.06),
            press: Color::WHITE.alpha(0.10),
            select: Color::WHITE.alpha(0.09),
            well: Color::BLACK.alpha(0.28),
            add_bg: ok.alpha(0.14),
            del_bg: fail.alpha(0.14),
            scrim: oklcha(0.08, 0.01, 262.0, 0.38),
            pane: oklcha(0.26, 0.006, 262.0, 0.46),
            bar: oklcha(0.22, 0.006, 262.0, 0.50),
            float: oklcha(0.27, 0.006, 262.0, 0.46),
            edge_hi: Color::WHITE.alpha(0.16),
            edge_lo: Color::WHITE.alpha(0.045),
            shadow: Color::BLACK,
        }
    }

    fn light() -> Theme {
        let ink = oklch(0.20, 0.010, 262.0);
        let ok = oklch(0.50, 0.14, 155.0);
        let fail = oklch(0.53, 0.21, 27.0);
        Theme {
            dark: false,
            reduced_motion: false,
            solid: false,
            blur: true,
            focused: true,
            text_scale: 1.0,
            base: oklch(0.955, 0.004, 262.0),
            light: oklcha(0.82, 0.05, 252.0, 0.50),
            card: oklch(0.995, 0.0, 0.0),
            ink,
            ink2: oklch(0.40, 0.012, 262.0),
            ink3: oklch(0.50, 0.012, 262.0),
            signal: oklch(0.62, 0.160, 58.0),
            signal_mark: oklch(0.58, 0.160, 56.0),
            on_signal: Color::WHITE,
            live: oklch(0.55, 0.17, 252.0),
            fail,
            ok,
            action: oklch(0.20, 0.010, 262.0),
            on_action: oklch(0.985, 0.0, 0.0),
            hover: ink.alpha(0.05),
            press: ink.alpha(0.09),
            select: ink.alpha(0.07),
            well: ink.alpha(0.045),
            add_bg: ok.alpha(0.14),
            del_bg: fail.alpha(0.14),
            scrim: oklcha(0.30, 0.02, 262.0, 0.22),
            pane: Color::WHITE.alpha(0.62),
            bar: Color::WHITE.alpha(0.70),
            float: Color::WHITE.alpha(0.72),
            edge_hi: Color::WHITE.alpha(0.95),
            edge_lo: Color::WHITE.alpha(0.40),
            shadow: oklch(0.25, 0.03, 262.0),
        }
    }

    /// Every colour role, by name: what the rendered lint accepts as a fill or text colour,
    /// alone or composited.
    pub fn roles(&self) -> Vec<(&'static str, Color)> {
        let mut roles = vec![
            ("base", self.base),
            ("light", self.light),
            ("card", self.card),
            ("ink", self.ink),
            ("ink2", self.ink2),
            ("ink3", self.ink3),
            ("signal", self.signal),
            ("signal_mark", self.signal_mark),
            ("on_signal", self.on_signal),
            ("live", self.live),
            ("fail", self.fail),
            ("ok", self.ok),
            ("action", self.action),
            ("on_action", self.on_action),
            ("hover", self.hover),
            ("press", self.press),
            ("select", self.select),
            ("well", self.well),
            ("add_bg", self.add_bg),
            ("del_bg", self.del_bg),
            ("scrim", self.scrim),
            ("pane", self.pane),
            ("bar", self.bar),
            ("float", self.float),
            ("edge_hi", self.edge_hi),
            ("edge_lo", self.edge_lo),
            ("shadow", self.shadow),
        ];
        roles.extend(syntax::roles(self));
        roles
    }

    /// The colour a status mark draws in.
    pub fn status(&self, s: Status) -> Color {
        match s {
            Status::Waiting => self.signal_mark,
            Status::Running | Status::Online => self.live,
            Status::Failed => self.fail,
            Status::Done | Status::Offline | Status::Idle => self.ink3,
        }
    }
}

/// The status vocabulary (DESIGN.md section 3.1). The silhouette carries the state; colour
/// repeats it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Status {
    /// Waiting on the commander: a ring with a centre dot, amber, still.
    Waiting,
    /// A thread working: a solid dot, blue; breathes at its primary position only.
    Running,
    /// A machine that is up: a solid dot, blue, still.
    Online,
    /// A cross, red, still.
    Failed,
    /// A check, `ink3`, still.
    Done,
    /// An open ring, `ink3`, still.
    Offline,
    /// Not started: a small dot at 60%, still.
    Idle,
}

impl Status {
    pub const ALL: [Status; 7] = [
        Status::Waiting,
        Status::Running,
        Status::Online,
        Status::Failed,
        Status::Done,
        Status::Offline,
        Status::Idle,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Status::Waiting => "waiting",
            Status::Running => "running",
            Status::Online => "online",
            Status::Failed => "failed",
            Status::Done => "done",
            Status::Offline => "offline",
            Status::Idle => "idle",
        }
    }
}

/// The window ground: one flat tone and one wide, still light from the top left. Nothing in it
/// moves, so glass over it never needs a blur.
pub fn field(th: &Theme) -> El {
    let light = th.light;
    el().absolute(0.0, 0.0).w_full().h_full().fill(th.base).child(
        el().absolute(0.0, 0.0).w_full().h_full().radial_gradient(
            [0.16, -0.08],
            [1000.0, 760.0],
            [
                (0.0, light),
                (0.55, light.alpha(light.a * 0.28)),
                (1.0, light.alpha(0.0)),
            ],
        ),
    )
}

/// The focus ring: 2 pt of `ink` at half strength, 2 pt out, for keyboard focus only.
pub const FOCUS_RING: (f32, f32, f32) = (2.0, 2.0, tint::FOCUS);

/// Sets the view's defaults from the theme: the keyboard focus ring and the text colour of
/// elements that don't set one. Call once per view build.
pub fn install<S>(th: &Theme, cx: &mut Cx<S>) {
    let (w, offset, a) = FOCUS_RING;
    cx.focus_ring(w, offset, th.ink.alpha(a));
    cx.foreground(th.ink);
}

/// Draws the focus ring on `e` as though it had keyboard focus: for gallery states.
pub fn focus_ring(th: &Theme, e: El) -> El {
    let (w, offset, a) = FOCUS_RING;
    e.outline(w, offset, th.ink.alpha(a))
}

/// `top` composited onto `under` as the renderer blends by default: in encoded sRGB. Colours
/// hold linear sRGB, so this encodes, blends and decodes.
pub fn over(top: Color, under: Color) -> Color {
    use rune::theme::{srgb_decode as decode, srgb_encode as encode};
    let a = top.a + under.a * (1.0 - top.a);
    if a <= 0.0 {
        return Color::TRANSPARENT;
    }
    let blend = |t: f32, u: f32| decode((encode(t) * top.a + encode(u) * under.a * (1.0 - top.a)) / a);
    Color {
        r: blend(top.r, under.r),
        g: blend(top.g, under.g),
        b: blend(top.b, under.b),
        a,
    }
}

/// `a` mixed `t` of the way toward `b`, in encoded sRGB as the renderer blends.
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    use rune::theme::{srgb_decode as decode, srgb_encode as encode};
    let l = |x: f32, y: f32| decode(encode(x) + (encode(y) - encode(x)) * t);
    Color {
        r: l(a.r, b.r),
        g: l(a.g, b.g),
        b: l(a.b, b.b),
        a: a.a + (b.a - a.a) * t,
    }
}
