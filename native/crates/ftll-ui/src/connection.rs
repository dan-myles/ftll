//! Which commander the app is connected to, and how (O2). The sidebar's lamp says it in one line,
//! the strip across the content says when it isn't, and the lamp's card has the facts: the
//! commander's name and build, its key, the route and round trip, and how long it has been up.
//!
//! The phase comes from the link's own reports (`Update::Connected`, `Disconnected` on each failed
//! try, `Link` with the route and round trip) and the wall clock: a link lost under
//! [`OFFLINE_AFTER`] ago is reconnecting, longer is offline, and one that came back says so for
//! [`BACK_FOR`].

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
    s.store
        .link
        .as_ref()
        .map(|l| l.name.clone())
        .or_else(|| s.store.fleet.as_ref().map(|f| f.commander.clone()))
        .or_else(|| s.offline.commander.clone())
        .or_else(|| crate::machines::remote_commander(s))
        .unwrap_or_else(|| s.tr("your construct").to_owned())
}

pub fn phase(s: &State) -> Phase {
    if s.store.app_upgrade.is_some() {
        return Phase::UpdateRequired {
            installing: s.app_update.installing,
        };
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
    matches!(phase(s), Phase::Reconnecting { .. })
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
        Phase::UpdateRequired { installing: false } => (
            Status::Offline,
            localized!(
                th,
                "Your construct needs a newer app",
                "Tu constructo requiere una app más reciente"
            ),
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

/// The lamp in the sidebar's header: the mark and the line, pressed for the card.
pub fn lamp(s: &State, th: &Theme) -> El {
    let (status, line) = lamp_line(s, th);
    let description = if matches!(phase(s), Phase::Connected | Phase::Back) {
        localized!(
            th,
            "Connected to your construct on {line}",
            "Conectado a tu constructo en {line}"
        )
    } else {
        line.clone()
    };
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
    .on_press(|s: &mut State| s.offline.card = !s.offline.card)
}

/// The app's version, and the commander's when it says one: `ftll 0.1.1 (build …)`.
pub fn versions(s: &State) -> (String, Option<String>) {
    let app = env!("CARGO_PKG_VERSION").to_owned();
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

/// The card the lamp opens.
pub fn card(s: &State, th: &Theme) -> Option<El> {
    if !s.offline.card {
        return None;
    }
    let client = crate::machines::remote_commander(s).is_some();
    let rows = facts(s, th).into_iter().map(|(name, value)| {
        row()
            .w_full()
            .gap(space::X3)
            .child(text::caption(th, name).color(th.ink3).w(96.0))
            .child(
                text::para(th, value, text::CODE)
                    .color(th.ink)
                    .grow(1.0)
                    .shrink()
                    .wrap_anywhere(),
            )
    });
    Some(
        motion::unfold_late(col())
            .key("connection-card")
            .w_full()
            .px(space::X4)
            .py(space::X3)
            .gap(space::X2)
            .border_sides(glass::BOTTOM, th.line)
            .children(rows)
            .children(version_line(s, th).map(|line| {
                row()
                    .key("connection-version")
                    .w_full()
                    .gap(space::X2)
                    .center_y()
                    .child(text::para(th, line, text::UI).color(th.ink).grow(1.0).shrink())
                    .child(
                        theme::button(
                            th,
                            "connection-update",
                            &localized!(th, "Updates", "Actualizaciones"),
                            Tone::Secondary,
                        )
                        .on_press(|s: &mut State| {
                            s.open_settings_page(ftll_protocol::settings::Page::Updates)
                        }),
                    )
            }))
            .child(
                row()
                    .gap(space::X2)
                    .pt(space::X1)
                    .flex_wrap()
                    .children((!s.machines.fixed_commander).then(|| {
                        theme::button(
                            th,
                            "connection-change",
                            &localized!(th, "Change construct…", "Cambiar de constructo…"),
                            Tone::Secondary,
                        )
                        .on_press(|s: &mut State| {
                            s.offline.card = false;
                            s.open_connect();
                        })
                    }))
                    .children(client.then(|| {
                        theme::button(
                            th,
                            "connection-disconnect",
                            &localized!(th, "Disconnect", "Desconectar"),
                            Tone::Quiet,
                        )
                        .on_press(|s: &mut State| s.disconnect_commander())
                    })),
            ),
    )
}

/// The strip across the content while the link is down, and briefly when it is back: what is
/// happening, and what still works.
pub fn strip_words(s: &State, th: &Theme) -> Option<(Status, String)> {
    let name = commander(s);
    match phase(s) {
        Phase::Reconnecting { secs, attempt } => Some((
            Status::Running,
            localized!(
                th,
                "Reconnecting to {name}… (since {secs} s, attempt {attempt})",
                "Reconectando con {name}… (hace {secs} s, intento {attempt})"
            ),
        )),
        Phase::Offline => Some((
            Status::Offline,
            localized!(
                th,
                "Offline: {name} can't be reached. Threads you've opened stay readable; sending waits until it's back, and approvals can't be answered.",
                "Sin conexión: no se puede llegar a {name}. Los hilos que abriste siguen legibles; los envíos esperan a que vuelva y las aprobaciones no se pueden responder."
            ),
        )),
        Phase::Back => Some((
            Status::Online,
            localized!(th, "Back: connected to {name}.", "De vuelta: conectado a {name}."),
        )),
        _ => None,
    }
}

impl State {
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
    let name = remote.unwrap_or("this-mac");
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
    scene_base(s, Some("stapler"));
    for _ in 0..tries {
        s.apply(ftll_client::Update::Disconnected {
            reason: "connection refused".into(),
        });
    }
    s.sidebar.clock = Some(1_000_000 + after_ms);
}

pub fn scene_client(s: &mut State) {
    scene_base(s, Some("stapler"));
}

pub fn scene_card(s: &mut State) {
    scene_base(s, Some("stapler"));
    // The commander on a newer build than this app.
    s.store.link.as_mut().expect("linked").software = Some("ftll 0.2.0 (build 9c3e1a7b2d04)".into());
    s.sidebar.clock = Some(1_000_000 + 47 * 60_000);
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
        machine: ftll_protocol::MachineId("stapler".into()),
        log,
    });
}

/// Inspect the link, lose it long enough to go offline, and reconnect to the same commander.
pub fn scene_motion(s: &mut State) {
    use crate::motion::{Feed, Step};
    use ftll_client::Update;
    scene_client(s);
    let connected = Update::Connected {
        machine: "stapler".into(),
        log: s.store.log.clone().unwrap(),
    };
    s.motion.play(Feed::new(vec![
        (0.35, Step::Act(|s| s.offline.card = true)),
        // Read the card at rest before closing it. The test below also closes it mid-flight.
        (1.45, Step::Act(|s| s.offline.card = false)),
        (
            2.25,
            Step::update(Update::Disconnected {
                reason: "connection refused".into(),
            }),
        ),
        (
            2.9,
            Step::Act(|s| s.sidebar.clock = Some(1_000_000 + OFFLINE_AFTER)),
        ),
        (3.6, Step::update(connected)),
        (
            5.65,
            Step::Act(|s| s.sidebar.clock = Some(1_000_000 + OFFLINE_AFTER + BACK_FOR)),
        ),
    ]));
}

pub fn scene_here(s: &mut State) {
    scene_base(s, None);
}

#[cfg(test)]
mod tests {
    use ftll_client::{LinkInfo, Update};
    use ftll_protocol::MachineId;
    use rune::{Env, Runtime};

    use super::*;

    fn runtime(remote: Option<&str>) -> Runtime<State> {
        let mut state = State::default();
        // A thread open: the strip sits over the page in use.
        crate::scenes::streaming(&mut state);
        // A launch: nothing has answered yet.
        state.store.connection = ftll_client::Connection::Connecting;
        state.offline = Default::default();
        // The shell has loaded, so the strip has a page to sit over.
        state.store.shell.seq = Some(ftll_protocol::Seq(1));
        state.sidebar.clock = Some(1_000_000);
        if let Some(name) = remote {
            state.machines.connector = Some(std::sync::Arc::new(crate::machines::scenes::ClientOf(
                name.into(),
            )));
        }
        let mut rt = Runtime::new(
            state,
            crate::view,
            (1180.0, 760.0),
            Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.frame(0.0);
        rt
    }

    fn apply(rt: &mut Runtime<State>, update: Update) {
        rt.update(move |s: &mut State, _| s.apply(update));
        rt.frame(1.0 / 60.0);
    }

    fn at(rt: &mut Runtime<State>, ms: i64) {
        rt.update(move |s: &mut State, _| s.sidebar.clock = Some(ms));
        rt.frame(1.0 / 60.0);
    }

    fn says(rt: &Runtime<State>, key: &str) -> Option<String> {
        rt.elements()
            .into_iter()
            .filter(|e| !e.exiting)
            .find(|e| e.key.as_deref() == Some(key) || e.path.ends_with(&format!("/{key}")))
            .and_then(|e| e.text.or(e.label))
    }

    fn connected(rt: &mut Runtime<State>, name: &str) {
        // The same commander comes back on its own log; another commander has another.
        let log = match &rt.state.store.log {
            Some(log) if name == "stapler" => log.clone(),
            _ => ftll_protocol::LogId(format!("log-{name}")),
        };
        apply(
            rt,
            Update::Connected {
                machine: MachineId(name.into()),
                log,
            },
        );
        apply(
            rt,
            Update::Link(LinkInfo {
                name: name.into(),
                software: Some("ftll 9.9.9 (build 0)".into()),
                route: Some(Route::Lan),
                rtt_ms: Some(4),
            }),
        );
    }

    /// O2: every state the connection goes through says so, plainly: connected, reconnecting with
    /// its count, offline with what still works, back for a moment, and a switch to another
    /// commander that is a new connection, not a return.
    #[test]
    fn the_lamp_and_strip_follow_the_link_through_every_state() {
        let mut rt = runtime(Some("stapler"));
        assert_eq!(phase(&rt.state), Phase::Connecting);
        connected(&mut rt, "stapler");
        assert_eq!(
            says(&rt, "connection-lamp").as_deref(),
            Some("Connected to your construct on stapler · LAN · 4 ms")
        );
        assert_eq!(
            says(&rt, "lamp-line.Online").as_deref(),
            Some("stapler · LAN · 4 ms")
        );
        assert!(says(&rt, "connection-strip").is_none());

        // The link drops; three tries over 12 s.
        for (ms, reason) in [
            (1_000_000, "reset"),
            (1_006_000, "refused"),
            (1_012_000, "refused"),
        ] {
            at(&mut rt, ms);
            apply(
                &mut rt,
                Update::Disconnected {
                    reason: reason.into(),
                },
            );
        }
        assert_eq!(
            says(&rt, "connection-strip").as_deref(),
            Some("Reconnecting to stapler… (since 12 s, attempt 3)")
        );
        assert!(live(&rt.state), "the seconds count");

        at(&mut rt, 1_031_000);
        assert!(
            says(&rt, "connection-strip").is_some_and(|s| s.starts_with("Offline: stapler can't be reached")),
            "{:?}",
            says(&rt, "connection-strip")
        );

        connected(&mut rt, "stapler");
        assert_eq!(
            says(&rt, "connection-back").as_deref(),
            Some("Back: connected to stapler.")
        );
        at(&mut rt, 1_034_000);
        assert!(says(&rt, "connection-back").is_none(), "Back folds away");
        assert!(!live(&rt.state), "nothing ticks at rest");

        // The card: the facts, and the versions when they differ.
        rt.click("connection-lamp");
        rt.frame(1.0 / 60.0);
        assert!(rt.find("connection-card").is_some());
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some("8f3c2a91d4")),
            "the card shows the construct's short key, not its name"
        );
        let line = format!(
            "This app is {}; your construct runs 9.9.9.",
            env!("CARGO_PKG_VERSION")
        );
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some(line.as_str())),
            "{line}"
        );

        // Click again before the card finishes opening. Runtime::click would settle it first.
        let (x, y) = rt.find("connection-lamp").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.offline.card);
        for _ in 0..45 {
            rt.frame(1.0 / 60.0);
            assert_eq!(
                rt.elements()
                    .iter()
                    .filter(|e| e.key.as_deref() == Some("sidebar-sheet"))
                    .count(),
                1,
                "the list stays mounted through a quick second press"
            );
        }
        assert!(rt.find("connection-card").is_none());

        // A switch: another commander is a new connection, never "Back".
        apply(
            &mut rt,
            Update::Disconnected {
                reason: "switched".into(),
            },
        );
        connected(&mut rt, "forge");
        assert!(says(&rt, "connection-back").is_none());
        assert_eq!(phase(&rt.state), Phase::Connected);
    }

    #[test]
    fn on_the_commander_itself_the_lamp_says_so() {
        let mut rt = runtime(None);
        connected(&mut rt, "this-mac");
        assert_eq!(
            says(&rt, "connection-lamp").as_deref(),
            Some("This Mac runs your construct")
        );
    }
}
