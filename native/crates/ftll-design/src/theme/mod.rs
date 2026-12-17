//! Lookout, the FTLL theme. Every colour, radius, shadow, blur, type style, spring and dither parameter the UI
//! uses comes from this module; the source lint (`audit::source`) fails any other file that names
//! one.

pub mod backdrop;
pub mod brand;
pub mod connection;
pub mod dither;
pub mod elevation;
pub mod files;
mod frost;
pub mod glass;
pub mod icon;
pub mod instrument;
pub mod logo;
pub mod mark;
pub mod motion;
pub mod onboarding;
pub mod photo;
pub mod provider;
pub mod station;
pub mod syntax;
pub mod terminal;
pub mod text;
// Agents' visuals (V1)
pub mod visual;
pub mod wallpaper;

use rune::{Color, Cx, El, el, oklch, oklcha};

/// The 4 pt grid.
/// The macOS traffic lights' colours (close, minimise, zoom), for the stand-ins a headless render
/// draws where the OS draws the real buttons (`window::stand_ins`).
pub const TRAFFIC_LIGHT_COLOURS: [&str; 3] = ["#ff5f57", "#febc2e", "#28c840"];

/// The stand-in for traffic light `i` (0 close, 1 minimise, 2 zoom): its fill and its rim.
pub fn traffic_light(i: usize) -> (Color, Color) {
    let fill = rune::color::hex(TRAFFIC_LIGHT_COLOURS[i % 3]).unwrap_or(Color::BLACK);
    (fill, Color::BLACK.alpha(0.18))
}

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
    pub const X12: f32 = 48.0;
}

pub mod size {
    pub const ROW: f32 = 28.0;
    /// A two-line row: a title over its meta (sidebar threads).
    pub const ROW_TWO: f32 = 44.0;
    pub const CONTROL: f32 = 30.0;
    /// Onboarding and dialog buttons.
    pub const CONTROL_LG: f32 = 38.0;
    /// The title row of a region: the sidebar's and the main column's bars, a pane's head.
    pub const BAR: f32 = 44.0;
    pub const SIDEBAR: f32 = 288.0;
    /// Two lines at the default greeting size, beside the observatory.
    pub const GREETING: f32 = 440.0;
    /// Minimum width of a machine column and its load meter.
    pub const MACHINE: f32 = 300.0;
    /// The icon rail beside the sidebar's list: a 36 pt button and 8 on either side.
    pub const RAIL: f32 = 52.0;
    /// Home and Inbox in Paper.
    pub const INBOX_ROW: f32 = 62.;
    pub const HOME_WIDTH: f32 = 836.;
    pub const HOME_SYMBOL: f32 = 110.;
    pub const HOME_DETAIL: f32 = 66.;
    pub const HOME_RECENT: f32 = 49.;
    pub const EMPTY_SYMBOL: f32 = 152.;
    pub const EMPTY_COPY: f32 = 505.;
    pub const NEW_THREAD_WIDTH: f32 = 770.;
    pub const NEW_THREAD_TOP: f32 = 135.;
    pub const NEW_THREAD_GAP: f32 = 27.;
    pub const NEW_THREAD_ROW: f32 = 68.;
    pub const LIST_MARGIN: f32 = 10.0;
    pub const LIST_INSET: f32 = 12.0;
    /// From a sidebar section's header to its first row, in every section.
    pub const SECTION_GAP: f32 = 4.0;
    /// Paper's ThreadRow, with and without a second line.
    pub const THREAD: f32 = 34.0;
    pub const THREAD_TWO: f32 = 50.0;
    pub const THREAD_LOCATION: f32 = 62.;
    /// Project workspace thread rows in Paper (bH4L).
    pub const SWARM_AGENT: f32 = 64.;
    pub const SWARM_USER: f32 = 60.;
    /// A tab in the titlebar while the sidebar is closed.
    pub const TAB: f32 = 30.0;
    /// Transcript and composer.
    pub const MEASURE: f32 = 770.0;
    /// Running prose: the whole measure, so prose, cards and your messages share one right edge.
    /// About 90 characters at 15 pt Geist.
    pub const PROSE: f32 = MEASURE;
    pub const PANEL: f32 = 460.0;
    /// The right panel shrinks to this before it stops docking.
    pub const PANEL_MIN: f32 = 360.0;
    /// The main column never gets narrower: the narrowest the conversation still reads at (a
    /// 432 pt measure inside its padding), with approval actions and a one-line composer toolbar.
    /// A docked side panel may narrow the column to this, never further; below it the panel
    /// floats over a scrim, so nothing reads half hidden under it.
    pub const MAIN_MIN: f32 = 480.0;
    /// A comfortable reading measure: below it the composer's Stop drops its word and a user
    /// message stops widening. The column itself may go narrower, to [`MAIN_MIN`].
    pub const MEASURE_MIN: f32 = 560.0;
    /// The narrowest window that keeps the sidebar open.
    pub const SIDEBAR_FROM: f32 = 820.0;
    /// A tool line in the transcript.
    pub const TOOL_LINE: f32 = 26.0;
    /// Palette items.
    pub const ITEM: f32 = 36.0;
    /// A step of a captain's plan.
    pub const STEP: f32 = 40.0;
    /// One pixel of the machine layer: status marks, meters, the thinking strip.
    pub const PIXEL: f32 = 2.0;
    /// A status mark: 5 by 5 pixels.
    pub const MARK: f32 = 5.0 * PIXEL;
    pub const GLYPH: f32 = 14.0;
    pub const KEY_CAP: f32 = 20.0;
    pub const CHIP: f32 = 22.0;
    pub const PILL: f32 = 26.0;
    pub const FIELD: f32 = 36.0;
    pub const PALETTE: f32 = 640.0;
    pub const DIALOG: f32 = 480.0;
    pub const TOAST: f32 = 360.0;
    pub const MENU: f32 = 200.0;
    /// The send button.
    pub const SEND: f32 = 30.0;
    /// An icon-only button in a bar or a toolbar.
    pub const ICON_BUTTON: f32 = 28.0;
    /// The block cursor's width.
    pub const CURSOR: f32 = 7.0;
    /// Corner ticks: arm length, stroke, and how far outside the box they sit.
    pub const TICK: f32 = 9.0;
    pub const TICK_STROKE: f32 = 1.5;
    pub const TICK_OUT: f32 = 5.0;
    /// A machine's load history.
    pub const METER: f32 = 44.0;
    /// The signal sweep: 23 by 5 pixels.
    pub const THINKING: (f32, f32) = (23.0 * PIXEL, 5.0 * PIXEL);
    /// A dither band across the top of a card.
    pub const BAND: f32 = 120.0;
    /// A plan step as a pixel square.
    pub const PLAN_PIXEL: f32 = 3.0 * PIXEL;
}

/// Panel joints are square. Controls have a two-point edge break.
pub mod radius {
    pub const CHOICE: f32 = super::brand::RADIUS_FIELD;
    pub const PIXEL: f32 = 0.0;
    pub const CHART: f32 = 1.0;
    pub const CHIP: f32 = 2.0;
    pub const CONTROL: f32 = CHIP;
    pub const BOARD: f32 = PIXEL;
    pub const CARD: f32 = PIXEL;
    pub const FLOAT: f32 = CONTROL;
    pub const STAGE: f32 = PIXEL;
    pub const DEVICE: f32 = 22.;
    pub const MESSAGE: f32 = 14.;
    pub const COMPOSER: f32 = MESSAGE;
    pub const BUBBLE: f32 = 11.;
    pub const PATCH: f32 = 8.;
    pub const EXCERPT: f32 = 5.;
    pub const ATTACHMENT: f32 = EXCERPT;
    pub const CHECKBOX: f32 = 4.;
    pub const SCALE: [f32; 14] = [
        PATCH,
        DEVICE,
        CHART,
        CHECKBOX,
        EXCERPT,
        MESSAGE,
        BUBBLE,
        PIXEL,
        CONTROL,
        super::brand::RADIUS_CARD,
        super::brand::RADIUS_FIELD,
        super::brand::RADIUS_PROJECT,
        super::brand::RADIUS_PHRASE,
        super::brand::RADIUS_SHEET,
    ];
    /// Round ends on switches, counters and other compact indicators.
    pub const fn pill(height: f32) -> f32 {
        height / 2.0
    }
}

/// Backdrop blur, Gaussian sigma in points. Scrolling text uses a shorter
/// filter so the shapes of the lines remain visible through the controls.
pub mod blur {
    pub const FLOAT: f32 = 12.0;
    pub const SCROLL: f32 = 5.0;
}

/// How much of a role colour shows where it tints rather than fills: the only alphas the parts
/// and the kit bridge apply.
pub mod tint {
    /// The halo around a live connection or setup check.
    pub const LAMP_GLOW: f32 = 0.12;
    /// Fleet search tints the current message and dims the window behind the palette.
    pub const MATCH: f32 = 0.06;
    pub const PALETTE_SCRIM: f32 = 0.52;
    /// A status colour behind its own text, in the kit's callouts.
    pub const WASH: f32 = 0.14;
    /// That status colour's border around the wash.
    pub const EDGE: f32 = 0.32;
    /// Muted ink over a raised button gives its edge the weight of an input.
    pub const BUTTON_EDGE: f32 = 0.23;
    /// The edge of a surface waiting on you.
    pub const WAITING_EDGE: f32 = 0.5;
    /// Hover and press over a filled `action` control, in its own ink.
    pub const ON_ACTION_HOVER: f32 = 0.08;
    pub const ON_ACTION_PRESS: f32 = 0.14;
    /// Inline edits and an expanded reasoning summary in the transcript.
    pub const CHANGED_LINE: f32 = 0.09;
    pub const REASONING: f32 = 0.16;
    /// A diff's changed words, over the changed line's tint.
    pub const CHANGED_WORDS: f32 = 0.28;
    /// The focus ring and a field's focus outline.
    pub const FOCUS: f32 = 0.5;
    /// The ring around a field whose value is invalid.
    pub const INVALID: f32 = 0.8;
    /// Key hints inside a button, against its label.
    pub const KEYS_IN_LABEL: f32 = 0.6;
    /// The fleet map's live and quiet links, and the short trail behind each dot.
    pub const MAP_FIELD: f32 = 0.34;
    pub const MAP_ACTIVE: f32 = 0.8;
    pub const MAP_IDLE: f32 = 0.7;
    pub const MAP_TRAIL: f32 = 0.3;
    /// A chosen texture preview's edge.
    pub const CHOSEN_EDGE: f32 = 0.5;
    /// Hover on a filled primary button: a little lighter on light, a little darker on dark.
    pub const PRIMARY_HOVER_DARK: f32 = 0.92;
    pub const PRIMARY_HOVER_LIGHT: f32 = 1.25;
}

/// How much dither the app draws (Settings, Texture).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Texture {
    #[default]
    Full,
    /// Fields and bands at 45%; meters, progress and thinking unchanged.
    Quiet,
    /// No fields or bands: a flat `well` in their place. Meters, progress and thinking stay,
    /// because they measure something.
    Off,
}

/// The interface language of this window. Kept with other view preferences so
/// deferred rows and popovers use the same language as the rest of their window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Language {
    #[default]
    English,
    Spanish,
}

impl Theme {
    /// Copy supplied by the design parts themselves. Caller-provided labels pass through unchanged.
    pub(crate) fn word(&self, english: &'static str) -> &'static str {
        self.language.word(english)
    }
}

impl Language {
    pub(crate) fn word(self, english: &'static str) -> &'static str {
        if self == Self::English {
            return english;
        }
        match english {
            ", checks failing" => ", verificaciones fallidas",
            ", checks passing" => ", verificaciones correctas",
            ", checks running" => ", verificaciones en curso",
            "Allow once" => "Permitir una vez",
            "Allowed once" => "Permitido una vez",
            "Always in this thread" => "Siempre en este hilo",
            "Cancel" => "Cancelar",
            "Command palette" => "Paleta de comandos",
            "Construct" => "Constructo",
            "Construct · Another machine" => "Constructo · Otro equipo",
            "Copy" => "Copiar",
            "Denied" => "Denegado",
            "Deny" => "Denegar",
            "Drop to attach" => "Suelta para adjuntar",
            "Edit" => "Editar",
            "Fork" => "Bifurcar",
            "Message" => "Mensaje",
            "More" => "Más",
            "New thread with this text" => "Nuevo hilo con este texto",
            "No longer waiting" => "Ya no está esperando",
            "Nothing matches." => "No hay coincidencias.",
            "Open" => "Abrir",
            "Open beside" => "Abrir al lado",
            "Or answer in your own words" => "O responde con tus propias palabras",
            "Phrase" => "Frase",
            "Pull request" => "Solicitud de cambio",
            "QR code of the pairing link" => "Código QR del enlace de vinculación",
            "Queued, goes in after this turn" => "En cola para después de este turno",
            "Search" => "Buscar",
            "Search or run" => "Buscar o ejecutar",
            "Search threads, swarms, commands" => "Buscar hilos, enjambres o comandos",
            "Send" => "Enviar",
            "Send edit" => "Enviar cambio",
            "Side panel" => "Panel lateral",
            "Stop" => "Detener",
            "The agent stopped waiting. Ask it again from the composer." => {
                "El agente dejó de esperar. Vuelve a pedírselo en el cuadro de mensaje."
            }
            "Waiting on you" => "Pendiente de ti",
            "You answered:" => "Respondiste:",
            "You chose" => "Elegiste",
            "Your answer" => "Tu respuesta",
            "closed" => "cerrada",
            "done" => "terminado",
            "draft" => "borrador",
            "failed" => "error",
            "idle" => "inactivo",
            "landed" => "finalizados",
            "load, last hour" => "carga de la última hora",
            "merged" => "integrada",
            "of" => "de",
            "offline" => "sin conexión",
            "open" => "abierta",
            "running" => "en curso",
            "waiting" => "en espera",
            "steps" => "pasos",
            "writing" => "escribiendo",
            "agent" => "agente",
            "agents" => "agentes",
            "paused" => "en pausa",
            "online" => "en línea",
            "working" => "en curso",
            "waiting on you" => "pendientes de ti",
            "new" => "sin leer",
            _ => english,
        }
    }
}

/// The resolved tokens for one appearance and one set of system preferences.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub language: Language,
    pub dark: bool,
    /// The system asked for less motion: reveals settle at once, live dither holds one pose,
    /// label decodes are skipped, ticks jump.
    pub reduced_motion: bool,
    /// The system asked for less transparency: floats draw solid, nothing blurs.
    pub solid: bool,
    /// `false` draws floats with their tint but no backdrop blur. For pricing the glass
    /// (`FTLL_NO_BLUR=1` in the gallery), never for users.
    pub blur: bool,
    /// The system text size: every type size is multiplied by it.
    pub text_scale: f32,
    pub texture: Texture,

    /// The window ground, the sidebar, bars.
    pub base: Color,
    /// Cards, tables, the composer, the approval: one step up, opaque.
    pub raised: Color,
    /// A recess: code, commands, fields.
    pub well: Color,
    /// A filled shape with no edge, one step off the ground: your messages. Lighter than `base`
    /// in dark, darker in light.
    pub bubble: Color,
    /// A pane floating on the window's ground (the sidebar): one step lighter than `base`, in
    /// its temperature.
    pub panel: Color,
    /// Every hairline.
    pub line: Color,
    /// A secondary pill's outline, key caps, a float's edge.
    pub line_strong: Color,
    pub ink: Color,
    pub ink2: Color,
    /// Meta and labels at rest. Done and offline marks.
    pub ink3: Color,
    /// Waiting on you. Nothing else is amber.
    pub signal: Color,
    /// The same amber for marks and the Inbox badge. Lighter in day mode,
    /// where the badge uses dark digits. Use `signal` for text.
    pub signal_mark: Color,
    pub on_signal: Color,
    /// The focused waiting row.
    pub signal_wash: Color,
    /// Running, online.
    pub live: Color,
    /// Failed, removed lines.
    pub fail: Color,
    /// A merged pull request: violet, the colour code hosts give it.
    pub merged: Color,
    /// Added lines, passing checks. Not "done".
    pub ok: Color,
    // The fleet map (V2)
    /// Traffic on the fleet map, one muted instrument hue per kind: turns, files, logs,
    /// terminals, devices, 3D. Never amber, which waits on you.
    pub flow: [Color; 6],
    /// The primary action and its foreground.
    pub action: Color,
    pub on_action: Color,
    pub hover: Color,
    /// What a sidebar row lays under its text over a backdrop that needs it (the light theme's
    /// landmark): a paper wash, so the picture can run strong in the gaps and still let every
    /// row read. Transparent otherwise.
    pub row_ground: Color,
    pub press: Color,
    pub select: Color,
    /// N2: selected text in a reply or a document, as the composer's field draws its own: ink
    /// at a fifth, so a quoted passage reads as picked. `select` is a row's, kept faint.
    pub text_select: Color,
    pub add_bg: Color,
    pub del_bg: Color,
    /// Behind the palette and dialogs. Never blurs.
    pub scrim: Color,
    /// The sidebar's icon rail over the backdrop: a step deeper than the list beside it, so the
    /// two layers read as two.
    pub rail: Color,
    /// The palette, menus, toasts: the only glass, already solid when `solid` is set.
    pub float: Color,
    /// The neutral every shadow is drawn in.
    pub shadow: Color,
    /// The dither pair: body and ridge highlight. Warm, low chroma, never `signal`. Texture,
    /// never text.
    pub dither_lo: Color,
    pub dither_hi: Color,
}

fn swatch(rgb: &str) -> Color {
    rune::color::hex(rgb).expect("a six-digit sRGB theme colour")
}

impl Theme {
    pub fn new(dark: bool) -> Theme {
        // Resolve the two palettes once. Text size, texture and system preferences apply to a copy.
        static DARK: std::sync::LazyLock<Theme> = std::sync::LazyLock::new(Theme::dark);
        static LIGHT: std::sync::LazyLock<Theme> = std::sync::LazyLock::new(Theme::light);
        if dark { *DARK } else { *LIGHT }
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

    /// Solid floats and no blur: the system's reduced transparency.
    pub fn solid(mut self, on: bool) -> Theme {
        if on && !self.solid {
            self.blur = false;
            self.float = self.float.alpha(1.0);
        }
        self.solid |= on;
        self
    }

    pub fn text_scale(mut self, scale: f32) -> Theme {
        self.text_scale = scale;
        self
    }

    pub fn texture(mut self, t: Texture) -> Theme {
        self.texture = t;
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

    /// The theme for text on glass ([`wallpaper::Glass`]): whatever shows through the blur can
    /// be bright, so meta (`ink3`) moves most of the way to `ink2`, keeping 4.5:1 over any
    /// wallpaper (`wallpaper::tests`).
    /// The theme for rows over a backdrop that washes them (`backdrop::row_wash`): the wash as
    /// the sheet's ground ([`sheet`]), and hover and selection laid over it, so no state of a row
    /// loses it.
    pub fn with_row_ground(mut self, wash: Color) -> Theme {
        self.row_ground = wash;
        self.hover = over(self.hover, wash);
        // On paper the selection is laid twice: once is close to the frosted picture behind it.
        let select = if self.dark {
            self.select
        } else {
            over(self.select, self.select)
        };
        self.select = over(select, wash);
        self
    }

    pub fn on_glass(mut self) -> Theme {
        self.ink3 = mix(self.ink3, self.ink2, 0.85);
        self
    }

    pub fn without_blur(mut self) -> Theme {
        self.blur = false;
        self
    }

    fn dark() -> Theme {
        let p = &*brand::NIGHT;
        let ink = p.foreground;
        let ok = oklch(0.8, 0.069, 152.0);
        let fail = p.destructive;
        let signal = p.signal;
        let action = p.primary;
        Theme {
            dark: true,
            reduced_motion: false,
            solid: false,
            blur: true,
            text_scale: 1.0,
            texture: Texture::Full,
            language: Language::English,
            base: p.background,
            raised: p.card,
            well: p.well,
            bubble: p.card,
            panel: p.sidebar,
            line: p.border,
            // An opaque edge throughout the transition from a rule to a selected field.
            line_strong: p.input,
            ink,
            ink2: swatch("#C9C8C3"),
            ink3: p.muted_foreground,
            signal,
            signal_mark: signal,
            on_signal: p.signal_foreground,
            signal_wash: signal.alpha(0.07),
            live: p.live,
            fail,
            merged: oklch(0.79, 0.036, 300.0),
            ok,
            flow: [
                oklch(0.90, 0.0, 0.0),
                oklch(0.78, 0.10, 152.0),
                oklch(0.66, 0.0, 0.0),
                oklch(0.78, 0.08, 195.0),
                oklch(0.76, 0.10, 245.0),
                oklch(0.76, 0.10, 310.0),
            ],
            action,
            on_action: p.primary_foreground,
            hover: Color::WHITE.alpha(0.045),
            row_ground: Color::TRANSPARENT,
            press: Color::WHITE.alpha(0.08),
            select: p.accent,
            text_select: ink.alpha(0.2),
            add_bg: ok.alpha(0.12),
            del_bg: fail.alpha(0.12),
            scrim: oklcha(0.10, 0.0, 0.0, 0.32),
            rail: oklcha(0.0, 0.0, 0.0, 0.16),
            float: p.card.alpha(0.90),
            shadow: Color::BLACK,
            dither_lo: oklcha(0.56, 0.005, 90.0, 0.55),
            dither_hi: oklcha(0.82, 0.008, 90.0, 0.85),
        }
    }

    fn light() -> Theme {
        let ink = swatch("#171816");
        let ok = oklch(0.44, 0.074, 152.0);
        let fail = oklch(0.49, 0.126, 27.0);
        let signal = swatch("#8c4c00");
        let action = swatch("#1b1c19");
        Theme {
            dark: false,
            reduced_motion: false,
            solid: false,
            blur: true,
            text_scale: 1.0,
            texture: Texture::Full,
            language: Language::English,
            base: swatch("#f7f6f1"),
            raised: swatch("#ffffff"),
            well: swatch("#e4e3dd"),
            bubble: swatch("#e5e5df"),
            panel: swatch("#efeee9"),
            line: ink.alpha(0.13),
            line_strong: ink.alpha(0.27),
            ink,
            ink2: swatch("#40413c"),
            ink3: swatch("#575953"),
            signal,
            signal_mark: swatch("#b56600"),
            on_signal: swatch("#060400"),
            signal_wash: signal.alpha(0.07),
            live: swatch("#252727"),
            fail,
            merged: oklch(0.47, 0.044, 300.0),
            ok,
            flow: [
                oklch(0.30, 0.0, 0.0),
                oklch(0.52, 0.11, 152.0),
                oklch(0.55, 0.0, 0.0),
                oklch(0.52, 0.09, 195.0),
                oklch(0.50, 0.12, 245.0),
                oklch(0.50, 0.12, 310.0),
            ],
            action,
            on_action: swatch("#fffefa"),
            hover: ink.alpha(0.04),
            row_ground: Color::TRANSPARENT,
            press: ink.alpha(0.075),
            select: ink.alpha(0.085),
            text_select: ink.alpha(0.2),
            add_bg: ok.alpha(0.11),
            del_bg: fail.alpha(0.10),
            scrim: oklcha(0.30, 0.01, 85.0, 0.16),
            rail: oklcha(0.30, 0.01, 85.0, 0.035),
            float: swatch("#ffffff").alpha(0.90),
            shadow: oklch(0.30, 0.02, 85.0),
            dither_lo: oklcha(0.60, 0.005, 90.0, 0.50),
            dither_hi: oklcha(0.40, 0.007, 90.0, 0.75),
        }
    }

    /// Every colour role, by name: what the rendered lint accepts as a fill or text colour,
    /// alone or composited.
    pub fn roles(&self) -> Vec<(&'static str, Color)> {
        let mut roles = vec![
            ("base", self.base),
            ("raised", self.raised),
            ("well", self.well),
            ("bubble", self.bubble),
            ("panel", self.panel),
            ("line", self.line),
            ("line_strong", self.line_strong),
            ("ink", self.ink),
            ("ink2", self.ink2),
            ("ink3", self.ink3),
            ("signal", self.signal),
            ("signal_mark", self.signal_mark),
            ("on_signal", self.on_signal),
            ("signal_wash", self.signal_wash),
            ("live", self.live),
            ("fail", self.fail),
            ("merged", self.merged),
            ("ok", self.ok),
            ("action", self.action),
            ("on_action", self.on_action),
            ("hover", self.hover),
            ("press", self.press),
            ("select", self.select),
            ("text_select", self.text_select),
            ("add_bg", self.add_bg),
            ("del_bg", self.del_bg),
            ("scrim", self.scrim),
            ("rail", self.rail),
            ("float", self.float),
            ("shadow", self.shadow),
            ("dither_lo", self.dither_lo),
            ("dither_hi", self.dither_hi),
        ];
        roles.extend(brand::palette(self).roles());
        roles.extend(
            [
                "project_mint",
                "project_blue",
                "project_coral",
                "project_gold",
                "project_mauve",
                "project_slate",
            ]
            .into_iter()
            .zip(brand::project_colors(self)),
        );
        roles.extend(syntax::roles(self));
        // The fleet map (V2): each traffic kind.
        for (i, c) in self.flow.into_iter().enumerate() {
            roles.push((
                [
                    "flow_turns",
                    "flow_files",
                    "flow_logs",
                    "flow_terminals",
                    "flow_devices",
                    "flow_3d",
                ][i],
                c,
            ));
        }
        // Agents' visuals (V1): the chart series.
        for (i, c) in visual::series(self).into_iter().enumerate() {
            roles.push((["series_1", "series_2", "series_3", "series_4"][i], c));
        }
        // Glass: each tint, and meta text lifted for it.
        roles.push(("ink3_on_glass", self.on_glass().ink3));
        for (name, g) in [
            ("glass_frosted", wallpaper::Glass::Frosted),
            ("glass_smoked", wallpaper::Glass::Smoked),
            ("glass_clear", wallpaper::Glass::Clear),
        ] {
            roles.push((name, g.tint(self)));
        }
        // The row wash over the theme's own backdrop, and the hover and selection laid over it.
        if let Some(wash) = backdrop::row_wash(backdrop::Backdrop::Default, self) {
            let washed = self.with_row_ground(wash);
            roles.push(("row_ground", washed.row_ground));
            roles.push(("hover_on_wash", washed.hover));
            roles.push(("select_on_wash", washed.select));
        }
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

/// The status vocabulary. The silhouette carries the state; colour repeats it. Every mark is a
/// 5 by 5 pixel bitmap (`parts::mark`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Status {
    /// Waiting on you: a ring with a centre, amber.
    Waiting,
    /// A thread working: three rising bars.
    Running,
    /// A machine that is up: a solid block.
    Online,
    /// An X, red.
    Failed,
    /// A stair check, `ink3`.
    Done,
    /// A dotted ring, `ink3`.
    Offline,
    /// Not started: one pixel, `ink3`.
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

    /// The 5 by 5 bitmap, rows top first, `#` a pixel.
    pub fn bitmap(self) -> [&'static str; 5] {
        match self {
            Status::Waiting => ["#####", "#...#", "#.#.#", "#...#", "#####"],
            Status::Running => ["....#", "....#", "..#.#", "..#.#", "#.#.#"],
            Status::Online => [".....", ".###.", ".###.", ".###.", "....."],
            // A bold check whose arms join edge to edge: a corner-only join reads as broken at
            // 2 pt pixels.
            Status::Done => [".....", "....#", "#..##", "####.", ".##.."],
            Status::Failed => ["#...#", ".#.#.", "..#..", ".#.#.", "#...#"],
            Status::Offline => ["#.#.#", ".....", "#...#", ".....", "#.#.#"],
            Status::Idle => [".....", ".....", "..#..", ".....", "....."],
        }
    }
}

/// The window ground: one flat `base`. Nothing in it moves or glows.
pub fn field(th: &Theme) -> El {
    el().absolute(0.0, 0.0).w_full().h_full().fill(th.base)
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

/// The sidebar's sheet over a backdrop that needs one (`backdrop::row_wash`): one continuous
/// layer of the wash under every row and header, its top edge feathered into the picture above,
/// so the list reads as one sheet of glass rather than a pill per row. Nothing when the backdrop
/// needs no wash.
pub fn sheet(th: &Theme, e: El) -> El {
    if th.row_ground.a <= 0.0 {
        return e;
    }
    e.fill(th.row_ground)
}

/// The sheet's soft top: its colour from nothing to full over `SHEET_FADE`, ending at `top`.
/// Laid in before whatever sits over it (the wordmark), so it never greys what is drawn above.
pub fn sheet_fade(th: &Theme, top: f32) -> Option<El> {
    (th.row_ground.a > 0.0).then(|| {
        el().pin(Some(0.0), Some(top - SHEET_FADE), Some(0.0), None)
            .h(SHEET_FADE)
            .gradient(th.row_ground.alpha(0.0), th.row_ground)
    })
}

/// How far above the sidebar's sheet its colour fades in ([`sheet_fade`]).
pub const SHEET_FADE: f32 = 28.0;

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
