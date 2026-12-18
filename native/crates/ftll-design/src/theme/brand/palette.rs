//! The product colours in Paper's FTLL / Desktop file. Chrome is reserved for the artwork.
//! Aliases below follow Paper's CSS variables, including translucent fills.
use std::sync::LazyLock;

use rune::Color;

use super::super::{Theme, swatch};

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub background: Color,
    pub foreground: Color,
    pub sidebar: Color,
    pub card: Color,
    pub well: Color,
    pub border: Color,
    pub input: Color,
    pub muted_foreground: Color,
    /// Decorative separators and disabled marks only. Use muted_foreground for small text.
    pub faint_foreground: Color,
    /// Waiting text on the screen or a card.
    pub signal: Color,
    /// A filled answer or Inbox count, paired with `signal_foreground`.
    pub signal_fill: Color,
    pub live: Color,
    pub pink: Color,
    pub destructive: Color,
    pub card_foreground: Color,
    pub popover: Color,
    pub popover_foreground: Color,
    pub primary: Color,
    pub primary_foreground: Color,
    pub secondary: Color,
    pub secondary_foreground: Color,
    pub muted: Color,
    pub accent: Color,
    pub accent_foreground: Color,
    pub ring: Color,
    pub signal_foreground: Color,
    pub live_foreground: Color,
    pub sidebar_foreground: Color,
    pub sidebar_primary: Color,
    pub sidebar_primary_foreground: Color,
    pub sidebar_accent: Color,
    pub sidebar_accent_foreground: Color,
    pub sidebar_border: Color,
    pub sidebar_ring: Color,
    pub chart_1: Color,
    pub chart_2: Color,
    pub chart_3: Color,
    pub chart_4: Color,
    pub chart_5: Color,
    // The generative canvas (G1): the studies' grain, and the two marks that draw the eye.
    /// Grains and strands at rest.
    pub silver: Color,
    /// The one thing that changes on a canvas. Never "waiting on you"; that is `signal`.
    pub copper: Color,
    /// A second highlight, quieter than copper.
    pub sage: Color,
}

pub(in crate::theme) static NIGHT: LazyLock<Palette> = LazyLock::new(|| resolve(true));
pub(in crate::theme) static LIGHT: LazyLock<Palette> = LazyLock::new(|| resolve(false));

pub fn palette(th: &Theme) -> &'static Palette {
    if th.dark { &NIGHT } else { &LIGHT }
}

fn resolve(dark: bool) -> Palette {
    // Paper supplies night. Light uses the same warm paper and neutral ink, with darker lamps.
    let pair = |night: &str, light: &str| swatch(if dark { night } else { light });
    let background = pair("#0B0C0E", "#F8F7F4");
    let foreground = pair("#ECEAE4", "#121417");
    let sidebar = pair("#121417", "#ECEAE4");
    let card = pair("#1A1D21", "#FFFFFF");
    let border = pair("#25292E", "#D9D8D4");
    let muted_foreground = pair("#9A9DA2", "#555960");
    let signal_fill = swatch("#FFB224");
    let signal = if dark { signal_fill } else { swatch("#845700") };
    let live = pair("#7FE3B2", "#116747");
    let destructive = pair("#FF6B5B", "#AD352C");
    let accent = foreground.alpha(0.07);
    let ring = foreground.alpha(0.5);
    Palette {
        background,
        foreground,
        sidebar,
        card,
        border,
        muted_foreground,
        signal,
        signal_fill,
        live,
        destructive,
        pink: pair("#FF5FA2", "#AE2664"),
        well: pair("#08090A", "#E6E5E1"),
        input: pair("#363B42", "#B6B8BA"),
        faint_foreground: pair("#62666C", "#676B70"),
        card_foreground: foreground,
        popover: card.alpha(0.66),
        popover_foreground: foreground,
        primary: foreground,
        primary_foreground: background,
        secondary: card,
        secondary_foreground: foreground,
        muted: sidebar,
        accent,
        accent_foreground: foreground,
        ring,
        signal_foreground: if dark { background } else { swatch("#060400") },
        live_foreground: background,
        sidebar_foreground: foreground,
        sidebar_primary: foreground,
        sidebar_primary_foreground: background,
        sidebar_accent: accent,
        sidebar_accent_foreground: foreground,
        sidebar_border: border,
        sidebar_ring: ring,
        chart_1: live,
        chart_2: signal,
        chart_3: pair("#8FB8FF", "#305DA5"),
        chart_4: destructive,
        chart_5: muted_foreground,
        silver: pair("#B4B8BE", "#5D6168"),
        copper: pair("#EFA27D", "#9C4A22"),
        sage: pair("#BCD7AE", "#3D6B38"),
    }
}

impl Palette {
    // The rendered audit only needs the distinct colours. Aliases share a swatch.
    pub(crate) fn roles(&self) -> [(&'static str, Color); 19] {
        [
            ("launch-background", NIGHT.background),
            ("pink", self.pink),
            ("background", self.background),
            ("foreground", self.foreground),
            ("sidebar", self.sidebar),
            ("card", self.card),
            ("well", self.well),
            ("border", self.border),
            ("input", self.input),
            ("muted-foreground", self.muted_foreground),
            ("faint-foreground", self.faint_foreground),
            ("signal", self.signal),
            ("signal-fill", self.signal_fill),
            ("live", self.live),
            ("destructive", self.destructive),
            ("chart-3", self.chart_3),
            ("popover", self.popover),
            ("accent", self.accent),
            ("ring", self.ring),
        ]
    }
}
