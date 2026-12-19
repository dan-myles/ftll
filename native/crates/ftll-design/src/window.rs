//! What a host sets on its `App` so the design holds: the bundled fonts, the title bar, effect
//! prewarming, the dither compositor, and window translucency.

use rune::{App, Chrome, WindowOptions};

/// The app registers all three Geist families. Pixel uses its own ELSH axis.
pub const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Geist-Variable.ttf"),
    include_bytes!("../assets/fonts/GeistMono-Variable.ttf"),
    include_bytes!("../assets/fonts/GeistPixel-Variable.ttf"),
];

/// Saved Studio documents specify these families in their own CSS.
pub const STUDIO_FONTS: [&[u8]; 2] = [
    include_bytes!("../assets/fonts/SpaceGrotesk-Variable.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Variable.ttf"),
];

/// `AppSpec::families`: (sans, mono).
pub const FAMILIES: (&str, &str) = ("Geist", "Geist Mono");

/// Include the licences for exported visuals as well as the native app.
pub const FONT_LICENSE: &str = concat!(
    include_str!("../assets/fonts/geist-OFL.txt"),
    "\n",
    include_str!("../assets/fonts/spacegrotesk-OFL.txt"),
    "\n",
    include_str!("../assets/fonts/jetbrainsmono-OFL.txt")
);

/// macOS draws the close button here, centred on Code's navigation row.
pub const TRAFFIC_LIGHTS: (f32, f32) = (20., 18.);

pub fn traffic_lights(th: &crate::theme::Theme) -> rune::El {
    rune::el()
        .key("window-controls")
        .absolute(0., 0.)
        .child(crate::theme::code::frost(
            th,
            rune::el().absolute(10., 7.).size(80., 36.),
            true,
        ))
        .children(stand_ins())
}

/// The macOS traffic lights' rects `[x, y, w, h]` for [`TRAFFIC_LIGHTS`]: three 14 pt discs on a
/// 23 pt pitch (macOS 26, as `rune::Chrome` draws them under `--chrome`), so tests can check
/// nothing is drawn within 4 pt of them.
pub fn traffic_light_rects() -> [[f32; 4]; 3] {
    let (x, y) = TRAFFIC_LIGHTS;
    let (d, pitch) = (rune::Chrome::TRAFFIC_LIGHT, rune::Chrome::TRAFFIC_PITCH);
    [0.0, pitch, 2.0 * pitch].map(|dx| [x + dx, y, d, d])
}

/// Stand-ins for the traffic lights, drawn only in a headless render (`--snap` and the like),
/// where no OS draws the real ones, so every render shows the window as it will look. In a real
/// window this is nothing: macOS draws the buttons at [`TRAFFIC_LIGHTS`].
pub fn stand_ins() -> Option<rune::El> {
    rune::is_headless().then(|| {
        let mut layer = rune::el().key("traffic-light-stand-ins").absolute(0.0, 0.0);
        for (i, r) in traffic_light_rects().into_iter().enumerate() {
            let (fill, rim) = crate::theme::traffic_light(i);
            layer = layer.child(
                rune::el()
                    .absolute(r[0], r[1])
                    .size(r[2], r[3])
                    .radius(r[2] / 2.0)
                    .fill(fill)
                    .border(0.5, rim),
            );
        }
        layer
    })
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
    /// The picture behind a flush sidebar, seen through the dithered material
    /// (`theme::backdrop`). `None` draws the sidebar on `base`.
    pub backdrop: Option<crate::theme::backdrop::Backdrop>,
    /// How the material frosts the backdrop.
    pub frost: crate::theme::backdrop::Frost,
    /// In the L frame: one inset surface for the sidebar and the main column, or two.
    pub inset: Inset,
    /// In the L frame: what the L itself (the rail and the top bar) is made of.
    pub chrome: ChromeMaterial,
    /// In the L frame: whether the thread's title row sits in the top bar or atop the content.
    pub title: TitlePlace,
}

impl WindowLook {
    /// Reduce Transparency and Texture Off use the solid panel and keep
    /// the saved choice for when the user turns pictures back on.
    pub fn sidebar_picture(self, th: &crate::theme::Theme) -> Option<crate::theme::backdrop::Backdrop> {
        self.backdrop
            .filter(|_| !th.solid && th.texture != crate::theme::Texture::Off)
    }
}

/// The L frame's inset surfaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Inset {
    /// The sidebar panel and the main column share one surface, a hairline between (Synara).
    #[default]
    Shared,
    /// Two surfaces, a gap of chrome between.
    Separate,
}

/// The L frame's own material.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChromeMaterial {
    /// A quiet solid a step below the ground.
    #[default]
    Solid,
    /// The backdrop's frost, running on into the sidebar panel.
    Frost,
}

/// Where the thread's title row sits in the L frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TitlePlace {
    /// In the top bar, over the main column, as Synara puts its tabs and toolbar.
    #[default]
    Bar,
    /// Atop the main column, inside the inset.
    Content,
}

/// How the window's panes sit on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Frame {
    /// v4's default: an L of chrome (the icon rail down the left, turning into the top bar across
    /// the window) holding the sidebar and the main column inset, a rounded corner where the L
    /// turns (`parts::l_frame`).
    #[default]
    L,
    /// One flat plane divided by hairlines: the sidebar edge to edge with the window (v3, and
    /// v3.2's default, over its backdrop).
    Flush,
    /// Flat, with the sidebar a step lighter (dark) or darker (light) than the main column.
    Tinted,
    /// The sidebar floats: a rounded, lifted panel inset from the window's edges over the main
    /// column's ground. v3.1's default (docs/DESIGN.md §14).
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
