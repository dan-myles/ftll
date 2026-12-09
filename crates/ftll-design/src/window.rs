//! What a host sets on its `App` so the design holds: the bundled fonts, the title bar, effect
//! prewarming, the dither compositor, and window translucency.

use rune::{App, Chrome, WindowOptions};

/// Geist and Geist Mono (variable, weight 100 to 900), for `AppSpec::fonts`. SIL Open Font
/// License 1.1, Copyright the Geist Project Authors; the licence is `assets/fonts/OFL.txt`.
pub const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Geist-Variable.ttf"),
    include_bytes!("../assets/fonts/GeistMono-Variable.ttf"),
];

/// `AppSpec::families`: (sans, mono).
pub const FAMILIES: (&str, &str) = ("Geist", "Geist Mono");

/// The licence the fonts ship under, for an about screen or a bundle's notices.
pub const FONT_LICENSE: &str = include_str!("../assets/fonts/OFL.txt");

/// Where macOS draws the first traffic light, in window points: in the sidebar's title row.
pub const TRAFFIC_LIGHTS: (f32, f32) = (18.0, 18.0);

/// The macOS traffic lights' rects `[x, y, w, h]` for [`TRAFFIC_LIGHTS`]: three 12 pt discs,
/// 20 pt apart (AppKit's metrics), so tests can check nothing is drawn within 4 pt of them.
pub fn traffic_light_rects() -> [[f32; 4]; 3] {
    let (x, y) = TRAFFIC_LIGHTS;
    [0.0, 20.0, 40.0].map(|dx| [x + dx, y, 12.0, 12.0])
}

/// Where the sidebar's title row starts, past the traffic lights and their clearance.
pub const TITLE_INSET: f32 = 86.0;

/// The window appearance a user can change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowLook {
    /// The desktop shows through the sidebar (macOS `NSVisualEffectView`). The window turns
    /// transparent and the sidebar becomes a native material.
    pub translucent: bool,
}

/// Applies the design's window setup to `app`: full-size content with the traffic lights in the
/// sidebar's title row, drag regions, effects prewarmed after the first frame, the dither
/// compositor (`theme::dither::Dither`), and translucency when `look` asks for it (one native
/// material: the sidebar).
pub fn apply<S: 'static>(app: App<S>, look: WindowLook) -> App<S> {
    let app = app
        .chrome(Chrome {
            full_size_content: true,
            traffic_lights: Some(TRAFFIC_LIGHTS),
            drag_regions: true,
        })
        .prewarm_effects(true)
        .compositor(crate::theme::dither::Dither::default());
    if look.translucent {
        app.window_options(WindowOptions {
            transparent: true,
            ..WindowOptions::default()
        })
        .max_native_materials(1)
    } else {
        app
    }
}
