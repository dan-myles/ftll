//! The illustrations and controls on Paper's Onboarding page. Only the artwork is
//! raster. Labels, including the name of the commander, stay live Rune text.

use super::{Theme, brand, motion, text};
use rune::{El, Pixels, col, el, row};
use std::sync::OnceLock;

/// Resolve Paper's surface and type colours for the existing setup forms too.
pub fn theme(th: &Theme) -> Theme {
    let p = brand::palette(th);
    Theme {
        base: p.background,
        ink: p.foreground,
        ink2: p.muted_foreground,
        ink3: p.muted_foreground,
        live: p.live,
        well: p.well,
        line: p.border,
        line_strong: p.input,
        action: p.primary,
        on_action: p.primary_foreground,
        hover: p.foreground.alpha(0.05),
        select: p.foreground.alpha(0.08),
        ..*th
    }
}

/// Start the long trip from the centre at rest. A spring's first step at
/// this distance would already carry the wordmark past its last dots.
pub fn title_mark(th: &Theme) -> El {
    brand::wordmark(th, 61.)
        .key("onboarding-mark")
        .matched("launch-to-setup")
        .matched_motion(rune::Curve::tween(
            motion::GLIDE.duration,
            rune::Easing::EASE_IN_OUT,
        ))
        .ml(76.)
}

pub fn heading(th: &Theme, title: impl Into<String>) -> El {
    text::para(th, title, brand::geist(44., 300., 48.).tracking(-1.54)).color(th.ink)
}

pub fn greeting(th: &Theme, title: String) -> El {
    text::para(th, title, brand::geist(56., 300., 60.).tracking(-2.52)).color(th.ink)
}

pub fn lead(th: &Theme, copy: impl Into<String>) -> El {
    text::para(th, copy, brand::BODY).color(th.ink2)
}

pub fn choice(th: &Theme, title: String, detail: String, tag: Option<String>, selected: bool) -> El {
    let radio = el()
        .size(18., 18.)
        .mt(3.)
        .radius(9.)
        .border(1.5, if selected { th.ink } else { th.ink2 })
        .center()
        .child(
            el().size(8., 8.)
                .radius(4.)
                .fill(th.ink)
                .opacity(if selected { 1. } else { 0. })
                .opacity_motion(motion::HAND),
        );
    let label = text::para(th, &title, brand::geist(18., 500., 24.).tracking(-0.18)).color(th.ink);
    let title_line = row()
        .w_full()
        .gap(12.)
        .center_y()
        .child(label.shrink().min_w(0.))
        .children(tag.map(|tag| text::line(th, tag, brand::geist(13., 400., 18.)).color(th.live)));
    let card = row()
        .role("radio")
        .focusable(true)
        .checked(selected)
        .label(format!("{title}. {detail}"))
        .press_fill(th.select)
        .press_motion(motion::HAND, motion::PRESS)
        .w_full()
        .px(22.)
        .py(20.)
        .gap(18.)
        .radius(brand::RADIUS_CARD)
        .border(1., th.ink.alpha(if selected { 0.55 } else { 0.1 }))
        .child(radio)
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .w(0.)
                .gap(6.)
                .child(title_line)
                .child(text::para(th, detail, brand::geist(14., 400., 21.)).color(th.ink2)),
        );
    if selected {
        card.fill(th.hover).motion(motion::HAND)
    } else {
        motion::hover(card.hit(), th.hover)
    }
}

pub fn primary(th: &Theme, label: String, enabled: bool, hint: bool) -> El {
    let button = row()
        .role("button")
        .label(label.clone())
        .focusable(enabled)
        .disabled(!enabled)
        .h(40.)
        .px(18.)
        .gap(10.)
        .center_y()
        .radius(brand::RADIUS_CARD)
        .fill(th.action)
        .child(text::line(th, label, brand::geist(14., 500., 20.)).color(th.on_action))
        .children(hint.then(|| crate::parts::glyph(crate::parts::Glyph::Return, th.on_action.alpha(0.65))));
    if enabled {
        motion::press(motion::brighten(th, button))
    } else {
        button.opacity(0.48)
    }
}

/// One decode per embedded layer, even as the window resizes or an ask updates.
macro_rules! layer {
    ($name:literal) => {{
        static IMAGE: OnceLock<Pixels> = OnceLock::new();
        let pixels = IMAGE.get_or_init(|| {
            let bytes = include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/onboarding/",
                $name,
                ".png"
            ));
            brand::decode(bytes)
        });
        el().role("presentation").pixels(pixels)
    }};
}

pub fn world(th: &Theme) -> El {
    layer!("faint-lorenz")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .opacity(if th.dark { 1. } else { 0.18 })
}

mod examples;

/// The illustrated host in Welcome and the tour. Pairing uses the actual machine name.
pub const EXAMPLE_CONSTRUCT: &str = "Iris";

pub fn tour_title(th: &Theme, title: String) -> El {
    text::para(th, title, brand::geist(40., 300., 44.).tracking(-1.2)).color(th.ink)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tour {
    Commander,
    Setup,
    Direct,
    Swarm,
    Chief,
    Routing,
    Builds,
    Issues,
    Devices,
    Scenes,
    Review,
    Autopilot,
    Dreams,
    Sharing,
    Brief,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Diagram {
    Welcome,
    Local,
    Pair,
    Connecting,
    Joined,
    Fleet,
    Example(Tour),
}

use super::connection::Link;

impl Diagram {
    pub fn links(self) -> &'static [Link] {
        use Diagram::*;
        match self {
            Welcome => &[Link::Welcome],
            Pair | Connecting | Joined | Example(Tour::Commander) => &[Link::Fleet],
            Fleet => &[Link::Radial],
            Example(Tour::Setup) => &[Link::Shared],
            Example(Tour::Direct) => &[Link::Direct],
            Example(Tour::Swarm) => &[Link::Swarms],
            Example(Tour::Chief) => &[Link::Chief],
            Example(Tour::Routing) => &[Link::Routing],
            Example(Tour::Sharing) => &[Link::Maya],
            Example(Tour::Brief) => &[Link::Local, Link::Sync],
            Local | Example(_) => &[],
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Device {
    Server,
    Studio,
    Terminal,
    Mac,
    Vm,
}

impl Device {
    pub(crate) fn icon(self, size: f32) -> El {
        match self {
            Self::Mac => layer!("particle-mac"),
            Self::Server => layer!("particle-server"),
            Self::Studio => layer!("particle-studio"),
            Self::Terminal => layer!("particle-terminal"),
            Self::Vm => layer!("particle-vm"),
        }
        .size(size, size)
    }

    fn at(self, x: f32, y: f32, size: f32) -> El {
        self.icon(size).absolute(x - size / 2., y - size / 2.)
    }
}

fn mark(th: &Theme, x: f32, y: f32, size: f32) -> El {
    brand::construct(th, size).absolute(x - size * 0.48, y - size * 0.555)
}

fn caption(th: &Theme, x: f32, y: f32, name: &str, role: &str) -> El {
    col()
        .absolute(x - 88., y)
        .w(176.)
        .items_center()
        .gap(3.)
        .child(
            text::clipped(th, name, brand::geist(15., 450., 20.))
                .color(th.ink)
                .max_w(176.),
        )
        .children((!role.is_empty()).then(|| {
            text::line(th, role, brand::mono(12., 400., 17.)).color(if role == th.word("Construct") {
                th.live
            } else {
                th.ink2
            })
        }))
}

fn trail(layer: El, opacity: f32) -> El {
    layer.absolute(0., 0.).size(910., 900.).opacity(opacity)
}

/// The signal keeps its place while the route brightens from offered to joined.
fn cascade(th: &Theme, diagram: Diagram, mac: &str, name: &str) -> El {
    use Device::*;
    let (key, dot) = match diagram {
        Diagram::Pair => ("topology-Pair", 656.),
        Diagram::Connecting => ("topology-Connecting", 592.),
        _ => ("topology-Joined", 530.),
    };
    let mut picture = el()
        .child(
            el().key("pairing-signal")
                .absolute(dot, 291.5)
                .size(11., 3.)
                .radius(1.5)
                .fill(th.live)
                .motion(motion::GLIDE),
        )
        .child(anchor(mark(th, 362., 293., 254.)).key(key))
        .child(Mac.at(752., 293., 64.))
        .child(caption(th, 752., 333., mac, th.word("Viewer")))
        .child(motion::words(
            th,
            caption(
                th,
                362.,
                406.,
                name,
                if name == th.word("Construct") {
                    ""
                } else {
                    th.word("Construct")
                },
            )
            .key(format!("pairing-caption-{name}")),
        ));
    // Before pairing we only know the kinds of devices in the illustration.
    // The tour uses the same example names throughout.
    let example = matches!(diagram, Diagram::Example(_));
    for (x, device, label, example_name) in [
        (116., Server, "Build host", "forge"),
        (280., Studio, "Mac Studio", "studio"),
        (444., Vm, "VM", "boat-1"),
        (608., Terminal, "Satellite", "atlas"),
    ] {
        picture = picture.child(device.at(x, 650., 46.)).child(caption(
            th,
            x,
            686.,
            if example { example_name } else { th.word(label) },
            "",
        ));
    }
    picture
}

fn radial(th: &Theme, name: &str) -> El {
    use Device::*;
    let nodes: &[(Device, f32, f32, &str)] = &[
        (Server, 180., 197., "forge"),
        (Studio, 707., 195., "studio"),
        (Terminal, 798., 468., "atlas"),
        (Vm, 678., 720., "boat-1"),
        (Studio, 188., 680., "cedar"),
        (Server, 101., 413., "swift"),
    ];
    let mut picture = el();
    for &(device, x, y, label) in nodes {
        picture = picture
            .child(device.at(x, y, 54.))
            .child(caption(th, x, y + 36., label, ""));
    }
    picture.child(anchor(mark(th, 455., 450., 215.))).child(caption(
        th,
        455.,
        578.,
        name,
        th.word("Construct"),
    ))
}

// The same machine changes position when the user picks where to run.
// Match only the main figure, never the small marks inside a tour example.
fn anchor(mark: El) -> El {
    mark.matched("setup-construct").matched_motion(motion::GLIDE)
}

/// The 910 × 900 artboard scales as a single illustration, preserving the
/// alignment of the native paths, type, and embedded artwork at every size.
pub fn topology(
    th: &Theme,
    diagram: Diagram,
    (w, h): (f32, f32),
    mac: &str,
    commander: &str,
    strand: impl Fn(Link) -> El,
) -> El {
    use Diagram::*;
    let th = &Theme {
        text_scale: 1.,
        ..*th
    };
    let scale = (w / 910.).min(h / 900.);
    let picture = match diagram {
        Welcome => el()
            .child(trail(layer!("stream-idle"), 0.105))
            .child(
                strand(Link::Welcome)
                    .absolute(503., 429.)
                    .size(210., 42.)
                    .opacity(0.98),
            )
            .child(anchor(mark(th, 396., 450., 340.).opacity(0.86)))
            .child(
                col()
                    .absolute(276., 592.)
                    .w(240.)
                    .items_center()
                    .gap(4.)
                    .child(text::line(th, EXAMPLE_CONSTRUCT, brand::geist(16., 510., 24.)).color(th.ink))
                    .child(
                        text::line(th, th.word("Construct · Another machine"), brand::CODE).color(th.ink2),
                    ),
            )
            .child(Device::Mac.at(750., 447., 84.))
            .child(
                row()
                    .absolute(685., 484.)
                    .w(130.)
                    .justify_center()
                    .child(text::line(th, mac, brand::geist(15., 400., 18.)).color(th.ink)),
            ),
        Local => el().child(anchor(mark(th, 466., 450., 340.))).child(caption(
            th,
            466.,
            598.,
            mac,
            th.word("Construct"),
        )),
        Pair | Connecting | Joined => cascade(th, diagram, mac, commander),
        Fleet => radial(th, mac),
        Example(tour) => examples::picture(th, tour, mac, scale, &strand),
    };
    let picture = match diagram.links() {
        [link] if diagram != Welcome => {
            let strength = match diagram {
                Pair => 0.81,
                Connecting => 0.93,
                _ => 1.,
            };
            let flow = trail(strand(*link), strength);
            // Swarms and Chief share their nodes. Switch just the texture at
            // full contrast so loading the return path never dims the tree.
            let flow = if *link == Link::Fleet {
                flow.opacity_motion(motion::GLIDE)
            } else {
                motion::replace(flow)
            };
            el().child(flow).child(picture.absolute(0., 0.).size(910., 900.))
        }
        _ => picture,
    };
    // Consecutive pages sharing the same diagram change the annotations
    // without fading the machines and their paths through the background.
    let key = match diagram {
        Pair | Connecting | Joined | Example(Tour::Commander) => "topology-link".to_owned(),
        Example(Tour::Swarm | Tour::Chief) => "topology-orchestration".to_owned(),
        _ => format!("topology-{diagram:?}"),
    };
    motion::screen(
        picture
            .key(key)
            .role("presentation")
            .absolute((w - 910.) / 2., (h - 900.) / 2.)
            .size(910., 900.)
            .scale(scale),
    )
}
