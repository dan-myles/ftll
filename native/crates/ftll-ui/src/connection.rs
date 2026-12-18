//! Which commander the app is connected to, and how (O2). The sidebar's lamp says it in one line,
//! the strip across the content says when it isn't, and the lamp's card has the facts: the
//! commander's name and build, its key, the route and round trip, and how long it has been up.
//!
//! The phase comes from the link's own reports (`Update::Connected`, `Disconnected` on each failed
//! try, `Link` with the route and round trip) and the wall clock: a link lost under
//! [`OFFLINE_AFTER`] ago is reconnecting, longer is offline, and one that came back says so for
//! [`BACK_FOR`].

mod recovery;
pub(crate) use recovery::banner;

use ftll_design::theme::brand;
use ftll_protocol::machine::Route;
use rune::{El, col, row};

use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Status, Theme, glass, motion, space, text};

/// A link lost this long reads as offline rather than reconnecting.
pub const OFFLINE_AFTER: i64 = 30_000;
/// How long "Back" shows after a link returns.
pub const BACK_FOR: i64 = 2_000;

/// Where the connection is.
#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    /// This Mac's own commander.
    Here,
    /// A commander on another machine.
    Connected,
    /// Connecting for the first time (a launch, or a switch).
    Connecting,
    /// A cancelled first dial retains its saved pairing.
    Paused,
    /// Redialing cannot restore this link until the app updates.
    UpdateRequired { installing: bool },
    /// The link dropped a moment ago and is being tried again.
    Reconnecting { secs: i64, attempt: u32 },
    /// The link has been down for a while.
    Offline,
    /// The link just came back.
    Back,
}

/// The commander's name, as best known.
pub fn commander(s: &State) -> String {
    known_commander(s).unwrap_or_else(|| s.tr("your construct").to_owned())
}

pub(crate) fn known_commander(s: &State) -> Option<String> {
    s.store
        .link
        .as_ref()
        .map(|l| l.name.clone())
        .or_else(|| s.store.fleet.as_ref().map(|f| f.commander.clone()))
        .or_else(|| s.offline.commander.clone())
        .or_else(|| crate::machines::remote_commander(s))
        .filter(|name| !name.is_empty())
}

pub fn phase(s: &State) -> Phase {
    if (s.store.app_upgrade.is_some() || s.store.construct_upgrade.is_some())
        && !matches!(s.store.connection, ftll_client::Connection::Connected { .. })
    {
        return Phase::UpdateRequired {
            installing: s.app_update.installing,
        };
    }
    if s.first_contact == crate::home::FirstContact::Paused {
        return Phase::Paused;
    }
    if s.first_contact == crate::home::FirstContact::Unreachable && s.store.shell.seq.is_none() {
        return Phase::Offline;
    }
    let now = s.sidebar.now();
    let off = &s.offline;
    if let Some(lost) = off.lost_at {
        let secs = (now - lost).max(0) / 1000;
        return if now - lost >= OFFLINE_AFTER {
            Phase::Offline
        } else {
            Phase::Reconnecting {
                secs,
                attempt: off.attempts,
            }
        };
    }
    match &s.store.connection {
        ftll_client::Connection::Connected { .. } => {
            if off.back_at.is_some_and(|back| now - back < BACK_FOR) {
                Phase::Back
            } else if crate::machines::remote_commander(s).is_some() {
                Phase::Connected
            } else {
                Phase::Here
            }
        }
        _ => Phase::Connecting,
    }
}

/// Whether the strip steps with time: a reconnect counts its seconds beside the thinking strip.
/// ("Back" folds away on one wake, not the pacer.)
pub fn live(s: &State) -> bool {
    matches!(phase(s), Phase::Reconnecting { .. }) || (s.offline.details && s.offline.lost_at.is_some())
}

/// How a route is said in the lamp: short. The fleet map's link chip uses the same words.
pub fn route_word(th: &Theme, route: Route) -> String {
    match route {
        Route::Local => localized!(th, "this Mac", "este Mac"),
        Route::Lan => "LAN".into(),
        Route::Direct => localized!(th, "direct", "directo"),
        Route::Relayed | Route::RelayedCommander | Route::RelayedN0 => localized!(th, "relay", "relé"),
        Route::Ssh => "SSH".into(),
    }
}

/// The lamp's line: who and how, in a few words.
pub fn lamp_line(s: &State, th: &Theme) -> (Status, String) {
    let name = commander(s);
    match phase(s) {
        Phase::Here => (
            Status::Online,
            localized!(
                th,
                "This Mac runs your construct",
                "Este Mac ejecuta tu constructo"
            ),
        ),
        Phase::Connected | Phase::Back => {
            let mut parts = vec![name];
            if let Some(link) = &s.store.link {
                if let Some(route) = link.route {
                    parts.push(route_word(th, route));
                }
                if let Some(ms) = link.rtt_ms {
                    parts.push(format!("{ms} ms"));
                }
            }
            (Status::Online, parts.join(" · "))
        }
        Phase::UpdateRequired { installing: true } => (
            Status::Running,
            localized!(th, "Updating this app…", "Actualizando esta aplicación…"),
        ),
        Phase::UpdateRequired { .. } if s.store.construct_upgrade.is_some() => (
            Status::Offline,
            localized!(
                th,
                "Your construct needs an update",
                "Tu constructo necesita una actualización"
            ),
        ),
        Phase::UpdateRequired { installing: false } => (
            Status::Offline,
            localized!(
                th,
                "Your construct needs a newer app",
                "Tu constructo requiere una app más reciente"
            ),
        ),
        Phase::Paused => (
            Status::Offline,
            localized!(th, "Connection paused", "Conexión en pausa"),
        ),
        Phase::Connecting => (
            Status::Running,
            localized!(th, "Connecting to {name}…", "Conectando con {name}…"),
        ),
        Phase::Reconnecting { .. } => (
            Status::Running,
            localized!(th, "Reconnecting to {name}…", "Reconectando con {name}…"),
        ),
        Phase::Offline => (Status::Offline, localized!(th, "Offline", "Sin conexión")),
    }
}

/// A link's route in the connection lamp's words (O2): "LAN · 4 ms", "Relay · 38 ms", "This Mac";
/// the route alone when its round trip isn't known.
pub(crate) fn route_chip(th: &Theme, route: Option<Route>, rtt: Option<u32>) -> String {
    let word = th.tr(match route {
        Some(Route::Local) => "This Mac",
        Some(Route::Lan) => "LAN",
        Some(Route::Direct) => "Direct",
        Some(Route::Relayed | Route::RelayedCommander | Route::RelayedN0) => "Relay",
        Some(Route::Ssh) => "SSH",
        None => "Linked",
    });
    match rtt {
        Some(ms) => format!("{word} · {ms} ms"),
        None => word.to_owned(),
    }
}

fn lamp_description(s: &State, th: &Theme, line: &str) -> String {
    if matches!(phase(s), Phase::Connected | Phase::Back) {
        localized!(
            th,
            "Connected to your construct on {line}",
            "Conectado a tu constructo en {line}"
        )
    } else {
        line.to_owned()
    }
}

/// Keep the full description on the button even when the commander's name
/// truncates. The optional round trip always comes from the current link.
pub fn header(s: &State, th: &Theme) -> El {
    use ftll_design::theme::connection;
    use parts::Lamp;

    let p = brand::palette(th);
    let name = known_commander(s);
    let phase = phase(s);
    let link = s.store.link.as_ref();
    let (light, route) = match phase {
        Phase::Here | Phase::Back if crate::machines::remote_commander(s).is_none() => (
            Lamp::Live,
            route_chip(th, Some(Route::Local), link.and_then(|l| l.rtt_ms)),
        ),
        Phase::Here | Phase::Connected | Phase::Back => {
            let word = match link {
                Some(link) => route_chip(th, link.route, link.rtt_ms),
                None => localized!(th, "Connected", "Conectado"),
            };
            (Lamp::Live, word)
        }
        Phase::Paused => (Lamp::Off, localized!(th, "Paused", "En pausa")),
        Phase::UpdateRequired { installing: true } => {
            (Lamp::Signal, localized!(th, "Updating", "Actualizando"))
        }
        Phase::UpdateRequired { installing: false } => {
            (Lamp::Signal, localized!(th, "Update needed", "Actualiza la app"))
        }
        Phase::Connecting => (Lamp::Off, localized!(th, "Connecting", "Conectando")),
        Phase::Reconnecting { .. } => (Lamp::Offline, localized!(th, "Reconnecting", "Reconectando")),
        Phase::Offline => (Lamp::Offline, localized!(th, "Offline", "Sin conexión")),
    };
    let up = light == Lamp::Live;
    let path = link.filter(|_| up).and_then(|l| l.route);
    let (status, line) = lamp_line(s, th);
    let description = lamp_description(s, th, &line);
    let help = if matches!(phase, Phase::Here | Phase::Offline)
        && let Some(name) = &name
    {
        format!("{name} · {line}")
    } else {
        description.clone()
    };
    let control = row()
        .key("connection-lamp")
        .role("button")
        .label(description)
        .help(help)
        .focusable(true)
        .hit()
        .shrink()
        .min_w(0.)
        .center_y()
        .gap(6.)
        .px(7.)
        .py(6.)
        .radius(brand::RADIUS_CARD)
        .border(1., p.border)
        .fill(p.background.alpha(connection::CHIP_ALPHA))
        .child(motion::swap(
            "connection-light",
            format_args!("{light:?}"),
            parts::lamp(th, light, 7.),
        ))
        .children(name.map(|name| {
            text::clipped(th, name, brand::mono(12., 500., 17.))
                .key("connection-name")
                .color(if up { p.foreground } else { p.muted_foreground })
                .shrink()
                .min_w(0.)
        }))
        .child(motion::words(
            th,
            row().key(format!("lamp-line.{status:?}.{path:?}")).child(
                text::line(th, route, brand::mono(11., 400., 17.))
                    .key("connection-route")
                    .color(p.muted_foreground),
            ),
        ));
    row()
        .key("sidebar-brand")
        .w_full()
        .min_h(crate::sidebar::BRAND_ROW)
        .center_y()
        .px(14.)
        .pt(19.)
        .pb(17.)
        .children(
            (!s.keys.remembered.hide_connection_activity)
                .then(|| {
                    connection::field(
                        th,
                        up.then_some(&s.motion.routes.header),
                        s.motion.header_until.is_some(),
                        s.motion.waker.as_ref(),
                    )
                })
                .flatten(),
        )
        .child(
            row()
                .window_drag()
                .center_y()
                .grow(1.)
                .min_w(61.)
                .h(31.)
                .child(parts::connected_brand(th, s.motion.horizon)),
        )
        .child(motion::press(motion::hover(control, p.accent)).on_press(State::toggle_connection_card))
}

/// The lamp in the sidebar's header: the mark and the line, pressed for the card.
pub fn lamp(s: &State, th: &Theme) -> El {
    let (status, line) = lamp_line(s, th);
    let description = lamp_description(s, th, &line);
    theme::motion::hover(
        row()
            .key("connection-lamp")
            .role("button")
            .label(description.clone())
            .help(description)
            .hit()
            .w_full()
            .min_h(32.0)
            .gap(space::X2)
            .center_y()
            .px(space::X4)
            .border_sides(glass::BOTTOM, th.line)
            .child(parts::mark(th, status))
            // Round-trip samples change in place. Only a new state moves the line.
            .child(motion::words(
                th,
                text::caption(th, line)
                    .key(format!("lamp-line.{status:?}"))
                    .color(th.ink2)
                    .shrink(),
            )),
        th.hover,
    )
    .on_press(State::toggle_connection_card)
}

/// The app's version, and the commander's when it says one: `ftll 0.1.1 (build …)`.
pub fn versions(s: &State) -> (String, Option<String>) {
    let app = ftll_client::app_update::version().to_owned();
    let theirs = s
        .store
        .link
        .as_ref()
        .and_then(|l| l.software.as_deref())
        .and_then(|software| software.split_whitespace().nth(1))
        .map(str::to_owned);
    (app, theirs)
}

/// "This app is 0.1.0; your commander runs 0.1.1", when they differ.
pub fn version_line(s: &State, th: &Theme) -> Option<String> {
    let (app, theirs) = versions(s);
    let theirs = theirs.filter(|theirs| *theirs != app)?;
    Some(localized!(
        th,
        "This app is {app}; your construct runs {theirs}.",
        "Esta app es la {app}; tu constructo ejecuta la {theirs}."
    ))
}

/// The facts, as name and value pairs, for the card and Settings › This Mac.
pub fn facts(s: &State, th: &Theme) -> Vec<(String, String)> {
    let mut out = vec![(localized!(th, "Construct", "Constructo"), commander(s))];
    if let Some(link) = &s.store.link
        && let Some(software) = &link.software
    {
        out.push((localized!(th, "Its build", "Su versión"), software.clone()));
    }
    if let Some(key) = s.machines.connector.as_ref().and_then(|c| c.remote_key()) {
        out.push((localized!(th, "Its key", "Su clave"), key));
    }
    let phase = phase(s);
    if matches!(phase, Phase::Connected | Phase::Back | Phase::Here) {
        let route = match (&phase, s.store.link.as_ref().and_then(|l| l.route)) {
            (Phase::Here, _) => localized!(th, "On this Mac", "En este Mac"),
            (_, Some(route)) => route_word(th, route),
            _ => localized!(th, "Pinned TLS", "TLS fijado"),
        };
        out.push((localized!(th, "Route", "Ruta"), route));
        if let Some(ms) = s.store.link.as_ref().and_then(|l| l.rtt_ms) {
            out.push((localized!(th, "Round trip", "Ida y vuelta"), format!("{ms} ms")));
        }
        if let Some(at) = s.offline.connected_at {
            let mins = (s.sidebar.now() - at).max(0) / 60_000;
            let up = match mins {
                0 => localized!(th, "under a minute", "menos de un minuto"),
                m if m < 60 => localized!(th, "{m} min", "{m} min"),
                m => localized!(th, "{} h {} min", "{} h {} min", m / 60, m % 60),
            };
            out.push((localized!(th, "Connected for", "Conectado desde hace"), up));
        }
    }
    out
}

/// Paper's detail sheet stays anchored to the lamp, leaving the sidebar list in place.
pub fn card(s: &State, th: &Theme, (w, h): (f32, f32)) -> Option<El> {
    if !s.offline.card || s.sidebar.closed {
        return None;
    }
    let name = commander(s);
    let client = crate::machines::remote_commander(s).is_some();
    let phase = phase(s);
    let up = matches!(phase, Phase::Connected | Phase::Back | Phase::Here);
    let link = s.store.link.as_ref().filter(|_| up);
    let title = match phase {
        Phase::Here | Phase::Back if !client => localized!(
            th,
            "This Mac runs your construct",
            "Este Mac ejecuta tu constructo"
        ),
        Phase::Connected | Phase::Back => localized!(
            th,
            "Connected to your construct on {name}",
            "Conectado a tu constructo en {name}"
        ),
        _ => lamp_line(s, th).1,
    };
    let detail = if !up {
        s.offline.reason.clone()
    } else if !client {
        Some(localized!(
            th,
            "Keep this Mac awake so your other devices can reach it.",
            "Mantén este Mac activo para que los demás dispositivos puedan conectarse."
        ))
    } else if matches!(
        link.and_then(|l| l.route),
        Some(Route::Relayed | Route::RelayedCommander | Route::RelayedN0)
    ) {
        Some(localized!(
            th,
            "This Mac reaches {name} through a relay. FTLL switches to a direct connection when it can.",
            "Este Mac se conecta a {name} mediante un relé. FTLL usará una conexión directa cuando sea posible."
        ))
    } else {
        None
    };
    let mut rows = Vec::new();
    if up {
        let route = if client {
            route_chip(th, link.and_then(|l| l.route), None)
        } else {
            th.tr("Local").to_owned()
        };
        rows.push((localized!(th, "Route", "Ruta"), route));
        if let Some(ms) = link.and_then(|l| l.rtt_ms) {
            rows.push((localized!(th, "Round trip", "Ida y vuelta"), format!("{ms} ms")));
        }
        if let Some(at) = s.offline.connected_at {
            rows.push((
                localized!(th, "Connected since", "Conectado desde"),
                crate::sidebar::threads::clock(at),
            ));
        }
    }
    let fingerprint = if client {
        s.machines.connector.as_ref().and_then(|c| c.remote_key())
    } else if up {
        s.machines
            .reach
            .network
            .as_ref()
            .and_then(|n| n.endpoint.as_ref())
            .filter(|key| !key.is_empty())
            .map(|key| key.chars().take(10).collect())
    } else {
        None
    };
    if let Some(key) = fingerprint {
        rows.push((localized!(th, "Fingerprint", "Huella digital"), key));
    }
    let p = brand::palette(th);
    let label = brand::geist(13., 400., 20.);
    let items = rows.into_iter().map(|(name, value)| {
        motion::unfold_late(
            row()
                .key(format!("connection-fact-{name}"))
                .w_full()
                .gap(10.)
                .child(
                    text::para(th, name, label)
                        .color(p.muted_foreground)
                        .grow(1.)
                        .min_w(0.),
                )
                .child(
                    text::para(th, value, brand::CODE)
                        .color(p.foreground)
                        .shrink()
                        .min_w(0.)
                        .wrap_anywhere(),
                ),
        )
    });
    let open = theme::button(
        th,
        "connection-machines",
        &localized!(th, "Open Machines", "Abrir Equipos"),
        Tone::Primary,
    )
    .on_press(|s: &mut State| {
        s.offline.card = false;
        s.open_machines();
    });
    let actions = row().key("connection-card-actions").w_full().gap(8.).flex_wrap();
    let actions = if client {
        actions.child(open).child(
            theme::button(
                th,
                "connection-disconnect",
                &localized!(th, "Disconnect", "Desconectar"),
                Tone::Quiet,
            )
            .on_press(State::disconnect_commander),
        )
    } else {
        actions
            .children(up.then(|| {
                theme::button(
                    th,
                    "connection-pair",
                    &localized!(th, "Pair a device", "Emparejar un dispositivo"),
                    Tone::Primary,
                )
                .on_press(|s: &mut State| {
                    s.offline.card = false;
                    s.open_machines();
                    s.pair(ftll_protocol::link::Role::Client);
                })
            }))
            .child(
                theme::button(th, "connection-settings", th.tr("Settings"), Tone::Quiet).on_press(
                    |s: &mut State| {
                        s.offline.card = false;
                        s.open_settings_page(ftll_protocol::settings::Page::ThisMac);
                    },
                ),
            )
    };
    let width = 354_f32.min((w - 24.).max(1.));
    let top = (theme::size::BAR + crate::sidebar::BRAND_ROW - 9.).min(h * 0.4);
    let left = (theme::size::RAIL + 71.).min((w - width - 12.).max(0.));
    let content = col()
        .w_full()
        .gap(18.)
        .px(20.)
        .py(20.)
        .child(
            row()
                .w_full()
                .gap(10.)
                .center_y()
                .child(parts::lamp(
                    th,
                    if up {
                        parts::Lamp::Live
                    } else {
                        parts::Lamp::Offline
                    },
                    7.,
                ))
                .child(
                    text::para(th, title, ftll_design::theme::connection::CARD_TITLE)
                        .color(p.foreground)
                        .grow(1.)
                        .min_w(0.)
                        .wrap_anywhere(),
                ),
        )
        .children(detail.map(|v| {
            motion::above_controls(
                th,
                text::para(th, v, brand::geist(14., 400., 21.))
                    .key("connection-explanation")
                    .color(p.muted_foreground)
                    .wrap_anywhere(),
            )
        }))
        .children(items)
        .children(version_line(s, th).map(|line| {
            row()
                .key("connection-version")
                .w_full()
                .gap(8.)
                .center_y()
                .child(text::para(th, line, label).color(p.foreground).grow(1.).min_w(0.))
                .child(
                    theme::button(
                        th,
                        "connection-update",
                        &localized!(th, "Updates", "Actualizaciones"),
                        Tone::Secondary,
                    )
                    .on_press(|s: &mut State| {
                        s.offline.card = false;
                        s.open_settings_page(ftll_protocol::settings::Page::Updates);
                    }),
                )
        }))
        .child(actions)
        .children((!s.machines.fixed_commander).then(|| {
            row().key("connection-card-switch").child(
                theme::button(
                    th,
                    "connection-change",
                    &localized!(th, "Change construct…", "Cambiar de constructo…"),
                    Tone::Quiet,
                )
                .on_press(|s: &mut State| {
                    s.offline.card = false;
                    s.open_connect();
                }),
            )
        }));
    // Rise over the transcript at full contrast. Rune traps focus and
    // handles Escape and outside clicks on the sheet itself.
    Some(glass::sheet(
        &th.solid(true),
        motion::page(th, col())
            .key("connection-card")
            .role("dialog")
            .modal(true, |s: &mut State| s.offline.card = false)
            .label(th.tr("Connection"))
            .absolute(left, top)
            .w(width)
            .max_h((h - top - 12.).max(1.))
            .hit()
            .child(
                col()
                    .w_full()
                    .min_h(0.)
                    .shrink()
                    .scroll(rune::ScrollSpec { stick_bottom: false })
                    .child(content),
            ),
    ))
}

/// A brief confirmation when the same construct comes back.
pub(crate) fn back_message(s: &State, th: &Theme) -> String {
    let name = commander(s);
    localized!(th, "Back: connected to {name}.", "De vuelta: conectado a {name}.")
}

impl State {
    fn toggle_connection_card(&mut self) {
        self.offline.card = !self.offline.card;
        if self.offline.card
            && crate::machines::remote_commander(self).is_none()
            && matches!(phase(self), Phase::Here | Phase::Back)
        {
            self.read_reach();
        }
    }

    /// Disconnect (a client): forgets this commander and opens setup's Connect step to pick one.
    pub fn disconnect_commander(&mut self) {
        self.offline.card = false;
        if let Some(connector) = self.machines.connector.clone() {
            connector.disconnect();
            self.onboard_as_client();
        }
    }
}

/// A row for Settings › This Mac and elsewhere: the facts with the version line.
pub fn facts_rows(s: &State, th: &Theme) -> Vec<El> {
    let mut rows: Vec<El> = facts(s, th)
        .into_iter()
        .map(|(name, value)| {
            row()
                .w_full()
                .px(space::X5)
                .py(space::X3)
                .gap(space::X4)
                .center_y()
                .border_sides(glass::BOTTOM, th.line)
                .child(text::line(th, name, text::UI).color(th.ink3).w(168.0))
                .child(
                    text::para(th, value, text::CODE)
                        .color(th.ink)
                        .grow(1.0)
                        .shrink()
                        .wrap_anywhere(),
                )
        })
        .collect();
    if let Some(line) = version_line(s, th) {
        rows.push(
            row()
                .key("this-mac-version")
                .w_full()
                .px(space::X5)
                .py(space::X3)
                .child(text::para(th, line, text::UI).color(th.ink).grow(1.0).shrink()),
        );
    }
    rows
}

// Scenes (O2): the connection in each state, on an open thread.
fn scene_base(s: &mut State, remote: Option<&str>) {
    crate::scenes::streaming(s);
    s.sidebar.clock = Some(1_000_000);
    s.offline = Default::default();
    if let Some(name) = remote {
        s.machines.connector = Some(std::sync::Arc::new(crate::machines::scenes::ClientOf(
            name.into(),
        )));
    }
    let name = remote.unwrap_or(crate::scenes::EXAMPLE_HOST);
    let log = s
        .store
        .log
        .clone()
        .unwrap_or_else(|| ftll_protocol::LogId(format!("log-{name}")));
    s.apply(ftll_client::Update::Connected {
        machine: ftll_protocol::MachineId(name.into()),
        log,
    });
    s.apply(ftll_client::Update::Link(ftll_client::LinkInfo {
        name: name.into(),
        software: Some(format!("ftll {} (build 4f2a9c1e7b03)", env!("CARGO_PKG_VERSION"))),
        route: remote.map(|_| Route::Lan),
        rtt_ms: remote.map(|_| 4),
    }));
}

fn scene_dropped(s: &mut State, after_ms: i64, tries: u32) {
    scene_base(s, Some(crate::scenes::EXAMPLE_HOST));
    for _ in 0..tries {
        s.apply(ftll_client::Update::Disconnected {
            reason: "connection refused".into(),
        });
    }
    s.sidebar.clock = Some(1_000_000 + after_ms);
}

pub fn scene_client(s: &mut State) {
    scene_base(s, Some(crate::scenes::EXAMPLE_HOST));
}

pub fn scene_relay(s: &mut State) {
    scene_client(s);
    let link = s.store.link.as_mut().expect("linked");
    link.route = Some(Route::RelayedCommander);
    link.rtt_ms = Some(38);
}

pub fn scene_connecting(s: &mut State) {
    // Scenes read the time from this clock, never the wall clock (tests/it/design.rs checks).
    s.sidebar.clock = Some(crate::scenes::SCENE_EPOCH);
    s.machines.connector = Some(std::sync::Arc::new(crate::machines::scenes::ClientOf(
        crate::scenes::EXAMPLE_HOST.into(),
    )));
    s.store.connection = ftll_client::Connection::Connecting;
    s.store.link = None;
    s.offline.connected_at = None;
    s.machines.commander_route = Some("TLS · iris.local:7420".into());
}

pub fn scene_card(s: &mut State) {
    scene_base(s, Some(crate::scenes::EXAMPLE_HOST));
    // The commander on a newer build than this app.
    s.store.link.as_mut().expect("linked").software = Some("ftll 0.2.1 (build 9c3e1a7b2d04)".into());
    s.sidebar.clock = Some(1_000_000 + 47 * 60_000);
    s.offline.card = true;
}

pub fn scene_relay_card(s: &mut State) {
    scene_relay(s);
    s.offline.card = true;
}

pub fn scene_here_card(s: &mut State) {
    scene_here(s);
    s.machines.reach.network = Some(ftll_protocol::machine::Network {
        endpoint: Some("68af42c108a9".into()),
        ..Default::default()
    });
    s.store.link.as_mut().expect("linked").rtt_ms = Some(1);
    s.offline.card = true;
}

pub fn scene_reconnecting(s: &mut State) {
    scene_dropped(s, 12_000, 3);
}

pub fn scene_offline(s: &mut State) {
    scene_dropped(s, 95_000, 9);
}

pub fn scene_back(s: &mut State) {
    scene_dropped(s, 20_000, 4);
    let log = s.store.log.clone().expect("a log");
    s.apply(ftll_client::Update::Connected {
        machine: ftll_protocol::MachineId(crate::scenes::EXAMPLE_HOST.into()),
        log,
    });
}

/// Inspect the link, lose it long enough to go offline, and reconnect to the same commander.
pub fn scene_motion(s: &mut State) {
    use crate::motion::{Feed, Step};
    use ftll_client::Update;
    scene_client(s);
    let info = s.store.link.clone().unwrap();
    let link = |route, ms| {
        Step::update(Update::Link(ftll_client::LinkInfo {
            route: Some(route),
            rtt_ms: Some(ms),
            ..info.clone()
        }))
    };
    let connected = Update::Connected {
        machine: crate::scenes::EXAMPLE_HOST.into(),
        log: s.store.log.clone().unwrap(),
    };
    s.motion.play(Feed::new(vec![
        (0.35, Step::Act(|s| s.offline.card = true)),
        (1.1, link(Route::RelayedCommander, 38)),
        (1.8, link(Route::Direct, 9)),
        (2.5, Step::Act(|s| s.offline.card = false)),
        (3.2, Step::Act(|s| s.composer.set_draft("Keep the draft here."))),
        (
            3.9,
            Step::update(Update::Disconnected {
                reason: "connection refused".into(),
            }),
        ),
        (4.6, Step::Act(|s| s.offline.details = true)),
        (
            5.3,
            Step::Act(|s| s.sidebar.clock = Some(1_000_000 + OFFLINE_AFTER)),
        ),
        (6.0, Step::Act(|s| s.offline.details = false)),
        (6.7, Step::update(connected)),
        (6.8, link(Route::Lan, 4)),
        (
            8.75,
            Step::Act(|s| s.sidebar.clock = Some(1_000_000 + OFFLINE_AFTER + BACK_FOR)),
        ),
    ]));
}

pub fn scene_here(s: &mut State) {
    scene_base(s, None);
}
