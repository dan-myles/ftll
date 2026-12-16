//! A leased device's screen. The picture is what the host's Simlock captures, decoded by
//! `ftll-video` ([`super::watch`], docs/FLEET.md §5); until one arrives the screen is dark with a
//! word on it. The same drawing serves the thread's Device tab and the Devices tab's cards.
//!
//! The whole screen always shows: the picture is scaled to fit its space, never cropped, and a
//! touch maps back onto the device through the same fit ([`fit`]).

use crate::i18n::Translate;
use ftll_protocol::fleet::{Button, Lease, Platform};
use rune::{El, col, el, row};

use crate::app::State;
use crate::theme::parts::Tone;
use crate::theme::{self, Status, Theme, parts, space, text};

/// What a mirror shows.
#[derive(Debug, Clone)]
pub enum Picture {
    /// Nothing yet: the stream is opening.
    Waiting,
    /// A scene's stand-in frame ([`super::scenes::frame`]).
    StandIn(u8),
    /// The device's screen as it is now, drawn by the decoder ([`super::watch`]); `interrupted`
    /// while a bad picture keeps the next ones from decoding, until a keyframe comes.
    Live {
        surface: rune::NativeSurface,
        interrupted: bool,
    },
    /// The screen can't be shown, and why.
    Failed(String),
}

/// What `lease`'s mirror shows now.
pub fn picture(s: &State, lease: &str) -> Picture {
    if let Some(stand_in) = s.fleet.pictures.get(lease) {
        return stand_in.clone();
    }
    match s.fleet.watches.get(lease) {
        Some(watch) => match (&watch.failed, watch.shown) {
            (Some(why), _) => Picture::Failed(why.clone()),
            (None, true) => Picture::Live {
                surface: watch.surface.clone(),
                interrupted: watch.interrupted,
            },
            (None, false) => Picture::Waiting,
        },
        None => Picture::Waiting,
    }
}

/// A phone's screen: width over height.
pub fn aspect(platform: Platform) -> f32 {
    match platform {
        // iPhone 16 Pro, 1206 × 2622.
        Platform::Ios => 1206.0 / 2622.0,
        // Pixel 9, 1080 × 2424.
        Platform::Android => 1080.0 / 2424.0,
    }
}

/// The rectangle, inside a `width` × `height` box, that a `picture_w` × `picture_h` picture fills
/// when scaled to fit, centred: `(x, y, scale)`, so a point in the box is device pixel
/// `((px - x) / scale, (py - y) / scale)`.
pub fn fit(width: f32, height: f32, picture_w: f32, picture_h: f32) -> (f32, f32, f32) {
    if picture_w <= 0.0 || picture_h <= 0.0 {
        return (0.0, 0.0, 0.0);
    }
    let scale = (width / picture_w).min(height / picture_h);
    (
        (width - picture_w * scale) / 2.0,
        (height - picture_h * scale) / 2.0,
        scale,
    )
}

/// How big a screen draws.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Size {
    /// A row of devices shares a height, even across different aspect ratios.
    Height(f32),
    /// All the room its parent gives it; the picture fits inside.
    Fill,
}

/// The screen: the device's own picture, scaled to fit, in a hairline frame.
pub fn screen(th: &Theme, key: &str, lease: &Lease, picture: Picture, size: Size) -> El {
    let frame = el()
        .key(key.to_owned())
        .role("img")
        .label(format!("{} screen", lease.model))
        .fill(th.well)
        .border(1.0, th.line_strong);
    let frame = match size {
        Size::Height(height) => frame
            .w((height * aspect(lease.platform)).round())
            .h(height)
            .radius(theme::radius::DEVICE),
        Size::Fill => frame.w_full().grow(1.0).h(0.0).min_h(0.0),
    };
    let words = |frame: El, child: El| {
        frame.child(
            col()
                .w_full()
                .h_full()
                .center()
                .padding(space::X4)
                .gap(space::X2)
                .child(child),
        )
    };
    match picture {
        Picture::StandIn(n) => frame.pixels_fit(
            &super::scenes::frame(n, lease.platform, 0.0, 0.0),
            rune::SurfaceFit::Fit,
        ), // design: a device's own screen, not texture
        Picture::Live { surface, interrupted } => {
            let id = lease.id.clone();
            let (typing, scrolling) = (id.clone(), id.clone());
            frame
                .hit()
                // Pressed, it takes the keyboard: what's typed goes to the device.
                .focusable(true)
                .on_drag(move |s: &mut State, drag: &mut rune::Drag, _| s.mirror_touch(&id, drag))
                .on_key(move |s: &mut State, key: &rune::KeyEvent, _| s.mirror_type(&typing, key))
                .on_wheel(move |s: &mut State, wheel: rune::WheelEvent, _| {
                    s.mirror_scroll(&scrolling, &wheel)
                })
                .native_surface(&surface, rune::SurfaceFit::Fit) // design: a device's own screen, not texture
                .children(interrupted.then(|| {
                    row()
                        .key(format!("{key}-interrupted"))
                        .absolute(0.0, 0.0)
                        .w_full()
                        .padding(space::X2)
                        .gap(space::X2)
                        .center_y()
                        .fill(th.well)
                        // Neutral: amber is for what waits on the person.
                        .child(parts::mark(th, Status::Offline))
                        .child(text::caption(th, th.tr("Stream interrupted")).color(th.ink))
                }))
        }
        Picture::Waiting => words(
            frame,
            text::caption(th, th.tr("Opening the screen…")).color(th.ink3),
        ),
        Picture::Failed(why) => words(
            frame,
            col()
                .items_center()
                .gap(space::X2)
                .child(parts::mark(th, Status::Failed))
                .child(text::para(th, why, text::UI).color(th.ink2)),
        ),
    }
}

/// The hardware keys under a mirror.
pub fn keys(th: &Theme, key: &str, lease: &Lease) -> El {
    let mut keys = vec![
        ("home", th.tr("Home"), Key::Button(Button::Home)),
        ("lock", th.tr("Lock"), Key::Button(Button::Lock)),
        ("rotate", th.tr("Rotate"), Key::Rotate),
    ];
    if lease.platform == Platform::Android {
        keys.insert(0, ("back", th.tr("Back"), Key::Button(Button::Back)));
    }
    row()
        .key(key.to_owned())
        .gap(space::X2)
        .flex_wrap()
        .children(keys.into_iter().map(|(name, label, what)| {
            let id = lease.id.clone();
            theme::button(th, &format!("{key}-{name}"), label, Tone::Secondary)
                .on_press(move |s: &mut State| s.mirror_key(&id, what))
        }))
}

/// A hardware key under a mirror.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Button(Button),
    Rotate,
}

/// Its system and host: "iOS 18.4 · mac-studio".
pub fn system(s: &State, lease: &Lease) -> String {
    let os = match lease.platform {
        Platform::Ios => format!("iOS {}", lease.os),
        Platform::Android => format!("Android {}", lease.os),
    };
    format!("{os} · {}", crate::machines::name_of(s, &lease.host))
}

/// The one line that names a lease: model, system and host.
pub fn caption(s: &State, lease: &Lease) -> String {
    format!("{} · {}", lease.model, system(s, lease))
}

/// The thread's Device tab: its mirror, the keys, and the lease.
pub fn tab(s: &State, th: &Theme) -> El {
    let Some(lease) = s.thread_lease() else {
        return col()
            .key("device-empty")
            .w_full()
            .padding(space::X5)
            .gap(space::X2)
            .child(text::line(th, th.tr("No device"), text::UI_STRONG).color(th.ink))
            .child(
                text::para(
                    th,
                    th.tr("The agent leases a simulator or emulator with ftll_device when it needs one."),
                    text::UI,
                )
                .color(th.ink2),
            );
    };
    let picture = picture(s, &lease.id);
    let now = s.sidebar.now();
    let held = crate::machines::ago(th.language, now, lease.since);
    // Fleet roles (F1): which machine the device is on, and why.
    let on = super::ran_on(s, &lease.thread, &lease.host, ftll_protocol::fleet::Work::Device);
    let body = col()
        .key("device-tab")
        .w_full()
        .grow(1.0)
        .h(0.0)
        .padding(space::X5)
        .gap(space::X4)
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, Status::Online))
                .child(
                    text::clipped(th, caption(s, lease), text::UI_STRONG)
                        .key("device-caption")
                        .color(th.ink)
                        .shrink(),
                ),
        )
        .child(keys(th, "device-keys", lease))
        // Whatever room is left between the keys and the lease: the whole screen, fitted.
        .child(screen(th, "device-screen", lease, picture, Size::Fill));
    // The lease in its own row under a rule, always in view.
    let foot = row()
        .key("device-foot")
        .w_full()
        .px(space::X5)
        .py(space::X3)
        .gap(space::X3)
        .center_y()
        .border_sides(theme::glass::TOP, th.line)
        .child(
            text::para(
                th,
                localized!(
                    th,
                    "On {on}. Leased to this thread for {held}. Released when the thread settles.",
                    "En {on}. Asignado a este hilo desde hace {held}. Se libera cuando el hilo termina."
                ),
                text::UI,
            )
            .color(th.ink2)
            .grow(1.0)
            .shrink(),
        )
        .child(theme::button(
            th,
            "device-release",
            th.tr("Release"),
            Tone::Secondary,
        ));
    col().w_full().grow(1.0).h(0.0).child(body).child(foot)
}
