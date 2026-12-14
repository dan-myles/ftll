//! A leased device's screen. The picture is what the host's Simlock captures, decoded into a
//! `rune::NativeSurface` (docs/FLEET.md §5); until one arrives the screen is dark with a word on
//! it. The same drawing serves the thread's Device tab and the Devices tab's cards.

use crate::i18n::Translate;
use ftll_protocol::fleet::{Lease, Platform};
use rune::{El, col, el, row};

use crate::app::State;
use crate::theme::parts::Tone;
use crate::theme::{self, Status, Theme, parts, space, text};

/// What a mirror shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Picture {
    /// Nothing yet: the stream is opening.
    Waiting,
    /// A scene's stand-in frame ([`super::scenes::frame`]).
    StandIn(u8),
}

/// The widest a mirror draws in the thread's side panel.
const MAX_PANEL_SCREEN: f32 = 232.0;

/// A phone's screen: width over height.
pub fn aspect(platform: Platform) -> f32 {
    match platform {
        // iPhone 16 Pro, 1206 × 2622.
        Platform::Ios => 1206.0 / 2622.0,
        // Pixel 9, 1080 × 2424.
        Platform::Android => 1080.0 / 2424.0,
    }
}

/// The screen at `width`: the device's own picture, edge to edge, in a hairline frame.
pub fn screen(th: &Theme, key: &str, lease: &Lease, picture: Picture, width: f32) -> El {
    let height = (width / aspect(lease.platform)).round();
    let frame = el()
        .key(key.to_owned())
        .role("img")
        .label(format!("{} screen", lease.model))
        .w(width)
        .h(height)
        .fill(th.well)
        .border(1.0, th.line_strong);
    match picture {
        Picture::StandIn(n) => frame.pixels_fit(
            &super::scenes::frame(n, lease.platform, width, height),
            rune::SurfaceFit::Fill,
        ), // design: a device's own screen, not texture
        Picture::Waiting => frame.child(
            col()
                .w_full()
                .h_full()
                .center()
                .child(text::caption(th, th.tr("Opening the screen…")).color(th.ink3)),
        ),
    }
}

/// The hardware keys under a mirror.
pub fn keys(th: &Theme, key: &str, platform: Platform) -> El {
    let mut names = vec![th.tr("Home"), th.tr("Lock"), th.tr("Rotate")];
    if platform == Platform::Android {
        names.insert(0, th.tr("Back"));
    }
    row().key(key.to_owned()).gap(space::X2).flex_wrap().children(
        names
            .into_iter()
            .map(|name| theme::button(th, &format!("{key}-{name}"), name, Tone::Secondary)),
    )
}

/// Its system and host: "iOS 18.4 · mac-studio".
pub fn system(lease: &Lease) -> String {
    let os = match lease.platform {
        Platform::Ios => format!("iOS {}", lease.os),
        Platform::Android => format!("Android {}", lease.os),
    };
    format!("{os} · {}", lease.host)
}

/// The one line that names a lease: model, system and host.
pub fn caption(lease: &Lease) -> String {
    format!("{} · {}", lease.model, system(lease))
}

/// The thread's Device tab: its mirror, the keys, and the lease.
pub fn tab(s: &State, th: &Theme, width: f32) -> El {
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
    let picture = s
        .fleet
        .pictures
        .get(&lease.id)
        .copied()
        .unwrap_or(Picture::Waiting);
    let room = (width - 2.0 * space::X5).max(160.0);
    // A phone is tall: past this width it no longer fits under the panel's head in a 760 pt window.
    let screen_w = room.min(MAX_PANEL_SCREEN);
    let now = s.sidebar.now();
    let held = crate::machines::ago(th.language, now, lease.since);
    let body = col()
        .key("device-tab")
        .w_full()
        .grow(1.0)
        .h(0.0)
        .scroll(rune::ScrollSpec { stick_bottom: false })
        .padding(space::X5)
        .gap(space::X4)
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, Status::Online))
                .child(
                    text::clipped(th, caption(lease), text::UI_STRONG)
                        .key("device-caption")
                        .color(th.ink)
                        .shrink(),
                ),
        )
        .child(keys(th, "device-keys", lease.platform))
        .child(
            col()
                .w_full()
                .items_center()
                .child(screen(th, "device-screen", lease, picture, screen_w)),
        );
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
                    "Leased to this thread for {held}. Released when the thread settles.",
                    "Asignado a este hilo desde hace {held}. Se libera cuando el hilo termina."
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
