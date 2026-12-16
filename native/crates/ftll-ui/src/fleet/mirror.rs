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
use crate::theme::parts::{Lamp, Tone};
use crate::theme::{self, Status, Theme, parts, space, text};
use ftll_design::theme::brand;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interruption {
    Frame,
    Connection,
}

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
        interrupted: Option<Interruption>,
        fps: Option<f64>,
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
                fps: watch.fps,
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
        Picture::Live {
            surface, interrupted, ..
        } => {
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
                .children(interrupted.filter(|_| size != Size::Fill).map(|_| {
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

/// Only a visible conversation with a lease needs a second hand.
pub fn poll_clock(s: &mut State, now: f64, tx: &mut rune::Tx) -> bool {
    const TICK: rune::WakeKey = rune::WakeKey::new(u64::from_be_bytes(*b"leaseAge"));
    let visible = s.outbox.is_some()
        && s.sidebar.clock.is_none()
        && tx.window_visible()
        && s.thread_lease().is_some()
        && crate::home::conversation_visible(s)
        && s.git.overview.is_none();
    if !visible {
        if s.fleet.lease_tick.take().is_some() {
            tx.cancel_wake(TICK);
        }
        return false;
    }
    let due = s.fleet.lease_tick.get_or_insert(now + 1.);
    let tick = now >= *due;
    if tick {
        *due = now + 1.;
    }
    tx.wake_at_key(TICK, *due);
    tick
}

pub fn lease_row(s: &State, th: &Theme, lease: &Lease) -> El {
    let p = brand::palette(th);
    let host = crate::machines::name_of(s, &lease.host);
    let os = match lease.platform {
        Platform::Ios => "iOS",
        Platform::Android => "Android",
    };
    let secs = s.sidebar.now().saturating_sub(lease.since).max(0) / 1000;
    let on = super::ran_on(s, &lease.thread, &lease.host, ftll_protocol::fleet::Work::Device);
    theme::motion::press(theme::motion::hover(
        row()
            .key("thread-device")
            .w_full()
            .max_w(theme::size::MEASURE)
            .h(70.)
            .gap(13.)
            .center_y()
            .border_sides(theme::glass::TOP, p.border)
            .role("button")
            .label(caption(s, lease))
            .help(localized!(
                th,
                "On {on}. Released when the thread settles.",
                "En {on}. Se libera cuando el hilo termina."
            ))
            .hit()
            .focusable(true)
            .child(parts::lamp(th, Lamp::Live, 7.))
            .child(
                col()
                    .w(0.)
                    .grow(1.)
                    .gap(3.)
                    .child(text::clipped(th, &lease.model, brand::geist(15., 500., 23.)).color(p.foreground))
                    .child(
                        text::clipped(
                            th,
                            localized!(th, "{os} · Leased on {host}", "{os} · Asignado en {host}"),
                            brand::geist(13., 400., 20.),
                        )
                        .color(p.muted_foreground),
                    ),
            )
            .child(
                text::line(
                    th,
                    format!("{:02}:{:02}", secs / 60, secs % 60),
                    brand::mono(12., 400., 18.),
                )
                .color(p.muted_foreground),
            ),
        th.hover,
    ))
    .on_press(|s: &mut State| s.toggle_panel(crate::git::Tab::Device))
}

fn stream_status(th: &Theme, picture: &Picture, host: &str, lease: &Lease) -> (Lamp, String, Option<El>) {
    let p = brand::palette(th);
    match picture {
        Picture::Waiting => {
            let message = match (lease.physical, lease.platform) {
                (true, _) => localized!(
                    th,
                    "Connecting to the device on {host}.",
                    "Conectando con el dispositivo en {host}."
                ),
                (_, Platform::Ios) => localized!(
                    th,
                    "The simulator is starting on {host}.",
                    "El simulador se está iniciando en {host}."
                ),
                (_, Platform::Android) => localized!(
                    th,
                    "The emulator is starting on {host}.",
                    "El emulador se está iniciando en {host}."
                ),
            };
            (
                Lamp::Signal,
                localized!(th, "Waiting for the first frame", "Esperando el primer fotograma"),
                Some(text::para(th, message, brand::geist(14., 400., 21.)).color(p.muted_foreground)),
            )
        }
        Picture::Live {
            interrupted: Some(reason),
            ..
        } => {
            let (key, title) = match reason {
                Interruption::Connection => (
                    "device-reconnecting",
                    localized!(th, "Reconnecting to {host}", "Reconectando con {host}"),
                ),
                Interruption::Frame => (
                    "device-wait-keyframe",
                    localized!(th, "Waiting for a keyframe", "Esperando un fotograma clave"),
                ),
            };
            let note = row()
                .key("device-screen-interrupted")
                .w_full()
                .gap(14.)
                .py(18.)
                .center_y()
                .border_sides([1., 0., 1., 0.], p.border)
                .child(parts::lamp(th, Lamp::Signal, 7.))
                .child(
                    col()
                        .grow(1.)
                        .w(0.)
                        .gap(3.)
                        .child(
                            text::para(th, title, brand::geist(15., 510., 23.))
                                .key(key)
                                .color(p.foreground),
                        )
                        .child(
                            text::para(
                                th,
                                localized!(
                                    th,
                                    "The preview will resume when a fresh frame arrives.",
                                    "La vista previa se reanudará cuando llegue otro fotograma."
                                ),
                                brand::geist(14., 400., 21.),
                            )
                            .color(p.muted_foreground),
                        ),
                );
            (
                Lamp::Signal,
                localized!(
                    th,
                    "Interrupted · Last good frame",
                    "Interrumpido · Último fotograma válido"
                ),
                Some(note),
            )
        }
        Picture::Failed(_) => (Lamp::Fault, th.tr("Failed").to_owned(), None),
        Picture::Live { fps: Some(fps), .. } => (Lamp::Live, format!("{} · {fps} fps", th.tr("Live")), None),
        Picture::Live { .. } | Picture::StandIn(_) => (Lamp::Live, th.tr("Live").to_owned(), None),
    }
}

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
    let p = brand::palette(th);
    let host = crate::machines::name_of(s, &lease.host);
    let caption = format!("{} · {host}", lease.model);
    let picture = picture(s, &lease.id);
    let (lamp, status, note) = stream_status(th, &picture, &host, lease);
    let id = lease.id.clone();
    let head = row()
        .w_full()
        .gap(10.)
        .center_y()
        .child(parts::lamp(th, lamp, 7.))
        .child(theme::motion::words(
            th,
            text::para(th, status.clone(), brand::geist(13., 400., 20.))
                .key(format!("device-stream.{status}"))
                .color(p.muted_foreground)
                .grow(1.)
                .shrink(),
        ))
        .child(super::view::release(th, "device-release", lease, Tone::Secondary))
        .child(
            parts::icon_button(
                th,
                &theme::icon::MAXIMIZE_2,
                &localized!(th, "Open in Devices", "Abrir en Dispositivos"),
            )
            .key("device-expand")
            .on_press(move |s: &mut State| {
                s.git.open = false;
                s.open_machines();
                s.fleet_tab(super::Tab::Devices);
                s.focus_device(Some(id.clone()));
            }),
        );
    let foot = row()
        .key("device-foot")
        .w_full()
        .center_y()
        .gap(10.)
        .child(
            text::clipped(th, caption.clone(), brand::mono(12., 400., 18.))
                .key("device-caption")
                .help(caption.clone())
                .grow(1.)
                .shrink()
                .color(p.muted_foreground),
        )
        .child(
            parts::icon_button(th, &theme::icon::COPY, th.tr("Copy"))
                .key("device-copy")
                .on_press_tx(move |_: &mut State, tx: &mut rune::Tx| tx.copy(caption.clone())),
        )
        .child(
            parts::icon_button(th, &theme::icon::PANEL_RIGHT, th.tr("Close"))
                .key("device-collapse")
                .on_press(|s: &mut State| s.git.open = false),
        );
    let ratio = s
        .fleet
        .watches
        .get(&lease.id)
        .filter(|w| w.shown)
        .map_or_else(|| aspect(lease.platform), |w| w.size.0 as f32 / w.size.1 as f32);
    let preview = screen(th, "device-screen", lease, picture, Size::Fill)
        .aspect_fit(ratio)
        .max_h(540.)
        .radius(theme::radius::DEVICE);
    col()
        .key("device-tab")
        .w_full()
        .grow(1.)
        .h(0.)
        .padding(24.)
        .gap(18.)
        .items_center()
        .child(head)
        .child(keys(th, "device-keys", lease))
        .child(preview)
        .children(note)
        .child(foot)
}
