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

/// Where macOS draws the first traffic light, in window points: in our titlebar band, centred
/// on the bar's 48 pt row (macOS 26 draws 14 pt buttons), inside the floating sidebar.
pub const TRAFFIC_LIGHTS: (f32, f32) = (18.0, 17.0);

/// The macOS traffic lights' rects `[x, y, w, h]` for [`TRAFFIC_LIGHTS`]: three 14 pt discs on a
/// 23 pt pitch (macOS 26, as `rune::Chrome` draws them under `--chrome`), so tests can check
/// nothing is drawn within 4 pt of them.
pub fn traffic_light_rects() -> [[f32; 4]; 3] {
    let (x, y) = TRAFFIC_LIGHTS;
    let (d, pitch) = (rune::Chrome::TRAFFIC_LIGHT, rune::Chrome::TRAFFIC_PITCH);
    [0.0, pitch, 2.0 * pitch].map(|dx| [x + dx, y, d, d])
}

/// Where the sidebar's title row starts, past the traffic lights and their clearance.
pub const TITLE_INSET: f32 = 86.0;

/// The window appearance a user can change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WindowLook {
    /// The desktop shows through the sidebar (macOS `NSVisualEffectView`). The window turns
    /// transparent and the sidebar becomes a native material.
    pub translucent: bool,
    /// How the sidebar and the main column sit on the window.
    pub frame: Frame,
    /// What the floating sidebar is made of: opaque, or glass on the OS's vibrancy.
    pub glass: crate::theme::wallpaper::Glass,
    /// Snapshots only: draw this wallpaper behind the window and emulate the OS's blur over it,
    /// since a headless render can't capture the real material.
    pub emulate: Option<crate::theme::wallpaper::Wallpaper>,
}

/// How the window's panes sit on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Frame {
    /// One flat plane divided by hairlines (v3).
    Flush,
    /// Flat, with the sidebar a step lighter (dark) or darker (light) than the main column.
    Tinted,
    /// The sidebar floats: a rounded, lifted panel inset from the window's edges over the main
    /// column's ground. v3.1's default, the sidebar tournament's winner (docs/DESIGN.md §14).
    #[default]
    FloatSidebar,
    /// Both panes float over a quieter window ground, a gap between them.
    FloatBoth,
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
    // Glass needs the window clear where the OS draws its material.
    if look.translucent || look.glass != crate::theme::wallpaper::Glass::Solid {
        app.window_options(WindowOptions {
            transparent: true,
            ..WindowOptions::default()
        })
        .max_native_materials(1)
    } else {
        app
    }
}
