//! The Machines screen. Each machine shows its roles and current load.
//! Failures stay visible. Details holds load history and healthy services.

use crate::i18n::Translate;
use crate::theme::font;
use ftll_design::theme::brand::{self, MachineIcon};
use ftll_protocol::link::Role;
use ftll_protocol::machine::{Device, DeviceStatus, FleetMachine, MachineStatus, Route};
use rune::{El, ScrollSpec, col, el, row};

use super::overview;
use super::{ago, fleet};
use crate::app::State;
use crate::theme::parts::{Look, Tone};
use crate::theme::{self, Status, Theme, dither, glass, parts, size, space, text};

/// Two columns on a wide screen, one in a narrow window.
const GUTTER: f32 = 28.;
const INSET: f32 = 42.;
const TILE: f32 = size::MACHINE;
/// How many runs fill a meter's column: a busy machine reads full without one spike flattening
/// the rest.
const FULL_LOAD: u32 = 4;
/// The most machines that draw a meter: the dither ids [`dither::id::METER`] reserves.
const METERS: usize = 64;

/// Pair stays available even when the map is open.
pub(super) fn pair(s: &State, th: &Theme) -> Option<El> {
    let fleet = fleet(s).filter(|f| f.admin)?;
    let pending = fleet.devices.iter().any(|d| d.status == DeviceStatus::Pending);
    Some(
        theme::button(
            th,
            "pair-machine",
            th.tr("Pair a machine"),
            if pending { Tone::Secondary } else { Tone::Primary },
        )
        .on_press(State::pair_machine),
    )
}

pub fn bar_title(s: &State, th: &Theme) -> El {
    row()
        .key("machines-title")
        .h_full()
        .px(space::X5)
        .gap(space::X3)
        .center_y()
        .child(text::line(th, th.tr("Machines"), brand::geist(14., 540., 21.)).color(th.ink))
        .child(el().grow(1.))
        .children(
            (!first_worker(s) && !overview::shown(s))
                .then(|| pair(s, th))
                .flatten(),
        )
}

/// Keep approvals, paired apps, rental and recovery controls reachable even without a worker.
pub(crate) fn first_worker(s: &State) -> bool {
    s.machines.error.is_none()
        && fleet(s).is_none_or(|f| {
            f.machines.is_empty()
                && f.devices.is_empty()
                && f.ssh.is_empty()
                && f.rent
                    .as_ref()
                    .is_none_or(|r| r.machines.is_empty() && !r.provider.connected)
        })
}

fn arrival(s: &State, th: &Theme) -> El {
    let host = crate::connection::commander(s);
    let (art, title, detail) = match fleet(s) {
        None => (
            brand::construct(th, 84.),
            th.tr("Loading machines"),
            localized!(
                th,
                "Waiting for {host} to report its fleet.",
                "Esperando la lista de equipos de {host}."
            ),
        ),
        Some(f) => (
            el().size(175., 175.)
                .center()
                .child(MachineIcon::Mac.node(175.).key("machines-first-mac")),
            if f.admin {
                th.tr("Add your first machine")
            } else {
                th.tr("No machines yet")
            },
            if f.admin {
                localized!(
                    th,
                    "Pair a computer or rent a Boat VM to run work outside {host}.",
                    "Enlaza un equipo o alquila una máquina de Boat para trabajar fuera de {host}."
                )
            } else {
                localized!(
                    th,
                    "Ask an administrator to pair a machine with {host} to run threads.",
                    "Pide a un administrador que enlace un equipo con {host} para ejecutar hilos."
                )
            },
        ),
    };
    col()
        .key("machines")
        .role("main")
        .label(th.tr("Machines"))
        .grow(1.)
        .shrink()
        .w_full()
        .h(0.)
        .center()
        .pb(space::X10)
        .px(space::X6)
        .gap(space::X4)
        .child(art)
        .child(
            text::para(th, title, text::EMPTY_HEAD)
                .key("machines-fact")
                .align(rune::Align::Center)
                .color(th.ink),
        )
        .child(
            text::para(th, detail, brand::BODY.lh(23.))
                .key("machines-line")
                .max_w(size::EMPTY_COPY)
                .align(rune::Align::Center)
                .color(th.ink3),
        )
        .children(fleet(s).map(|f| {
            row()
                .key("machines-actions")
                .center()
                .flex_wrap()
                .mt(10.)
                .gap(12.)
                .children(pair(s, th))
                .children(f.admin.then(|| {
                    theme::button(th, "add-ssh", th.tr("Add over SSH"), Tone::Secondary)
                        .on_press(State::open_ssh)
                }))
                .children((!s.machines.fixed_commander).then(|| change_construct(s, th, !f.admin)))
        }))
}

pub(super) fn change_construct(s: &State, th: &Theme, primary: bool) -> El {
    let label = if let Some(ask) = s
        .machines
        .connect
        .as_ref()
        .filter(|c| c.hidden)
        .and_then(|c| c.asking.as_ref())
    {
        let name = ask.nearby.name.chars().take(24).collect::<String>();
        if ask.failed.is_some() {
            localized!(th, "Review request to {name}…", "Revisar solicitud a {name}…")
        } else {
            localized!(th, "Waiting for {name}…", "Esperando a {name}…")
        }
    } else {
        localized!(th, "Change construct…", "Cambiar de constructo…")
    };
    theme::button(
        th,
        "connect-commander",
        &label,
        if primary { Tone::Primary } else { Tone::Quiet },
    )
    .on_press(State::open_connect)
}

/// The screen, filling the main column.
pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> El {
    if first_worker(s) {
        return arrival(s, th);
    }
    let overview = overview::shown(s);
    let updates = fleet(s).filter(|f| {
        s.fleet.tab == crate::fleet::Tab::Machines
            && s.machines.page == overview::Page::Updates
            && f.admin
            && !f.machines.is_empty()
    });
    let fleet_tab = crate::fleet::view::shown_tab(s);
    let devices = fleet_tab == crate::fleet::Tab::Devices;
    let available = window.0 - s.side_width() - s.git_panel_width(window) - 2. * INSET;
    let subpage = match &s.machines.page {
        overview::Page::Tools(id) if fleet_tab == crate::fleet::Tab::Machines => {
            super::machine(s, id).and_then(|m| m.host.as_ref().map(|h| super::tools::page(s, th, m, h)))
        }
        overview::Page::Satellite(id) if fleet_tab == crate::fleet::Tab::Machines => {
            super::machine(s, id).map(|m| super::satellite::page(s, th, m))
        }
        overview::Page::Boat if fleet_tab == crate::fleet::Tab::Machines => {
            crate::boat::rent(s).map(|rent| crate::boat::list::page(s, th, rent, available))
        }
        _ => None,
    };
    let detail = updates.is_some() || subpage.is_some();
    let builds = fleet_tab == crate::fleet::Tab::Builds;
    let compact = overview || detail || devices || builds;
    let max_width = if compact { 940. } else { 1100. };
    let width = available.clamp(0.0, max_width);
    // A standalone commander need not have its own registered machine.
    let home = fleet(s)
        .filter(|_| !compact)
        .and_then(|f| match f.machines.as_slice() {
            [one] if f.home.as_ref() == Some(&one.machine.id) => Some(one),
            _ => None,
        });
    // Build hosts and device mirrors (F1): which tab shows, Machines while no machine has a role.
    let map = fleet_tab == crate::fleet::Tab::Map;
    let tabs = row()
        .w_full()
        .center_y()
        .children(crate::fleet::view::switch(s, th).map(|strip| strip.grow(1.).shrink().w(0.)))
        .children(
            (fleet_tab == crate::fleet::Tab::Machines
                && fleet(s).is_some_and(|f| !f.machines.is_empty() || detail))
            .then(|| {
                if overview {
                    theme::button(
                        th,
                        "fleet-controls",
                        &localized!(th, "Controls", "Controles"),
                        Tone::Quiet,
                    )
                    .on_press(State::show_fleet_controls)
                } else {
                    theme::button(
                        th,
                        "fleet-overview",
                        &localized!(th, "Overview", "Resumen"),
                        Tone::Quiet,
                    )
                    .on_press(State::show_fleet_overview)
                }
                .mr(space::X3)
            }),
        )
        .children(
            (s.sidebar.show_tabs() && !overview)
                .then(|| pair(s, th))
                .flatten()
                .map(|button| button.mr(space::X4)),
        );
    let body = col()
        .key("machines-body")
        .w_full()
        .max_w(max_width)
        .gap(if overview {
            21.
        } else if !compact && !map {
            26.
        } else {
            space::X6
        })
        // The page's fact leads, as on every screen; this Mac's tile follows it.
        .children(if let Some(f) = updates {
            Some(super::update::page(s, th, f))
        } else if devices || builds || subpage.is_some() {
            subpage
        } else {
            (!map || fleet(s).is_none_or(|f| f.machines.is_empty())).then(|| head(s, th, home.is_some()))
        })
        .children((!detail).then(|| no_runner(s, th)).flatten())
        // The fleet map (V2) shows this Mac itself.
        .children(home.filter(|_| fleet_tab != crate::fleet::Tab::Map).map(|one| {
            let width = width.min(TILE + size::BAND);
            tile(s, th, 0, one, width).w(width)
        }))
        .children(s.machines.error.as_ref().map(|error| {
            row()
                .key("machines-error")
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, Status::Failed))
                .child(
                    text::para(th, error.clone(), text::UI)
                        .color(th.ink)
                        .grow(1.0)
                        .shrink(),
                )
        }))
        .children(
            (fleet_tab == crate::fleet::Tab::Machines && !detail)
                .then_some(())
                .into_iter()
                .flat_map(|()| {
                    [
                        waiting(s, th).map(|body| ("machines-waiting", th.tr("Waiting for you"), body)),
                        home.is_none()
                            .then(|| {
                                if overview {
                                    fleet(s).map(|f| overview::list(s, th, f))
                                } else {
                                    machines(s, th, width)
                                }
                            })
                            .flatten()
                            .map(|body| ("machines-list", th.tr("Machines"), body)),
                        // Boat machines (V1): rented Linux machines, after the fleet's own.
                        crate::boat::view::section(s, th, width).map(|body| ("machines-boat", "Boat", body)),
                        apps(s, th).map(|body| ("machines-apps", th.tr("Apps"), body)),
                    ]
                })
                .flatten()
                .enumerate()
                .map(|(i, (key, name, body))| {
                    // Motion (A1): a section that comes and goes (a join request) unfolds into
                    // its room and folds out of it, and the numbers after it change as words.
                    if key == "machines-list" && i == 0 {
                        return col().key(key).w_full().child(body);
                    }
                    let section = col()
                        .key(key)
                        .w_full()
                        .child(theme::instrument::heading_numbered(
                            th,
                            &format!("{key}-index"),
                            i + 1,
                            name,
                            key == "machines-waiting",
                        ))
                        .child(body);
                    if key == "machines-waiting" {
                        theme::motion::unfold(section)
                    } else {
                        section
                    }
                }),
        );
    // Build hosts and device mirrors (F1): the Builds and Devices tabs take the place of the list.
    let body = match fleet_tab {
        crate::fleet::Tab::Builds => body.child(crate::fleet::inspector::view(s, th, false)),
        crate::fleet::Tab::Devices => body.child(crate::fleet::view::devices(s, th, width, window.1)),
        crate::fleet::Tab::Machines => body,
        // The fleet map (V2): full bleed below the header, in place of the scrolling page.
        crate::fleet::Tab::Map => {
            return col()
                .key("machines")
                .role("main")
                .label(th.tr("Machines"))
                .grow(1.0)
                .shrink()
                .w_full()
                .h(0.0)
                .child(tabs)
                .child(body.px(space::X8))
                .child(crate::fleet::map::view::view(s, th));
        }
    };
    col()
        .key("machines")
        .role("main")
        .label(th.tr("Machines"))
        .grow(1.0)
        .shrink()
        .w_full()
        .h(0.0)
        .child(tabs)
        .child(
            col()
                .w_full()
                .grow(1.)
                .shrink()
                .h(0.)
                .scroll(ScrollSpec { stick_bottom: false })
                .key(if devices {
                    if s.fleet.focus.is_some() {
                        "device-focus-scroll"
                    } else {
                        "devices-scroll"
                    }
                } else if overview {
                    "overview-scroll"
                } else if updates.is_some() {
                    "updates-scroll"
                } else if detail && s.machines.page == overview::Page::Boat {
                    "boat-scroll"
                } else if detail && matches!(s.machines.page, overview::Page::Satellite(_)) {
                    "satellite-scroll"
                } else if detail {
                    "worker-tools-scroll"
                } else {
                    "machines-scroll"
                })
                .child(
                    col()
                        .w_full()
                        .px(INSET)
                        .pt(if compact { 32. } else { 36. })
                        .pb(space::X12)
                        .items_center()
                        .child(body),
                ),
        )
}

fn head(s: &State, th: &Theme, home_only: bool) -> El {
    // O2: the page leads with the connection, not a count. On a client the commander's own
    // machine is one more machine that runs threads, never "no other machines": this app is on
    // another Mac. A fleet of one reads as complete.
    let client = super::remote_commander(s).is_some();
    let home_only = home_only && !client;
    let (fact, line, count) = match fleet(s) {
        None => (th.tr("Loading machines").to_owned(), String::new(), String::new()),
        Some(f) => {
            let name = &f.commander;
            let fact = if client {
                localized!(
                    th,
                    "Connected to your construct on {name}",
                    "Conectado a tu constructo en {name}"
                )
            } else {
                localized!(
                    th,
                    "This Mac runs your construct",
                    "Este Mac ejecuta tu constructo"
                )
            };
            let runs =
                |m: &&ftll_protocol::machine::FleetMachine| m.host.as_ref().is_none_or(|h| h.roles.threads);
            let home = f
                .home
                .as_ref()
                .and_then(|id| f.machines.iter().find(|m| &m.machine.id == id));
            let itself = match home {
                Some(m) if runs(&m) => localized!(th, "It also runs threads.", "También ejecuta hilos."),
                Some(_) => localized!(th, "It doesn't run threads now.", "Ahora no ejecuta hilos."),
                None => localized!(th, "It runs no threads itself.", "No ejecuta hilos por sí mismo."),
            };
            let who = if client {
                localized!(
                    th,
                    "{name} stores your projects and threads. {itself}",
                    "{name} guarda tus proyectos e hilos. {itself}"
                )
            } else {
                localized!(
                    th,
                    "It keeps your projects and threads. {itself}",
                    "Guarda tus proyectos e hilos. {itself}"
                )
            };
            if overview::shown(s) {
                let line = if home.is_some_and(|m| runs(&m)) {
                    localized!(th, "Your construct runs threads.", "Tu constructo ejecuta hilos.")
                } else {
                    who
                };
                return overview::header(s, th, f, fact, line);
            }
            let n = f.machines.len();
            let online = f
                .machines
                .iter()
                .filter(|m| m.machine.status == MachineStatus::Online)
                .count();
            let runners: Vec<&ftll_protocol::machine::FleetMachine> = f
                .machines
                .iter()
                .filter(|m| m.machine.status == MachineStatus::Online)
                .filter(runs)
                .collect();
            let machines = match n {
                1 => localized!(th, "1 machine", "1 equipo"),
                n => localized!(th, "{n} machines", "{n} equipos"),
            };
            let running = match runners.as_slice() {
                [] => localized!(th, "nothing can run threads yet", "nada puede ejecutar hilos aún"),
                [one] => localized!(
                    th,
                    "{} runs your threads",
                    "{} ejecuta tus hilos",
                    one.machine.display_name()
                ),
                more => localized!(th, "{} run threads", "{} ejecutan hilos", more.len()),
            };
            let count = if n == 0 {
                running
            } else if n > 1 && runners.len() == n {
                // The tab strip already shows the fleet size and the live thread count.
                String::new()
            } else if online == n {
                format!("{machines} · {running}")
            } else {
                localized!(
                    th,
                    "{machines}, {online} online · {running}",
                    "{machines}, {online} conectados · {running}"
                )
            };
            let line = if n > 1 && home.is_some_and(|m| runs(&m)) {
                localized!(
                    th,
                    "Your construct runs threads here.",
                    "Tu constructo ejecuta hilos aquí."
                )
            } else {
                who
            };
            (fact, line, count)
        }
    };
    let admin = fleet(s).is_some_and(|f| f.admin);
    let empty = fleet(s).is_some_and(|f| f.machines.is_empty());
    let connect = || change_construct(s, th, empty && !admin);
    let ssh =
        || theme::button(th, "add-ssh", th.tr("Add over SSH"), Tone::Secondary).on_press(State::open_ssh);
    let actions = row()
        .key("machines-actions")
        .gap(space::X2)
        .center_y()
        .flex_wrap();
    // Motion (A1): the page's fact and line change as words (a machine coming online, a join
    // request arriving): the old clear, the new land readable.
    let title = col().key("machines-fact").child(theme::motion::words(
        th,
        text::para(th, fact.clone(), brand::FLEET_TITLE)
            .key(format!("machines-fact.{fact}"))
            .color(th.ink),
    ));
    let detail = (!line.is_empty()).then(|| {
        col()
            .key("machines-line")
            .w_full()
            .gap(space::X2)
            .child(theme::motion::words(
                th,
                text::para(th, line.clone(), brand::geist(16., 400., 24.))
                    .key(format!("machines-line.{line}"))
                    .color(th.ink2),
            ))
            // O2: what runs threads, as an instrument reads it.
            .children((!count.is_empty()).then(|| {
                theme::motion::words(
                    th,
                    text::caption(th, count.clone())
                        .key(format!("machines-count.{count}"))
                        .color(th.ink3),
                )
            }))
    });
    if empty || home_only {
        return col()
            .key("machines-head")
            .w_full()
            .max_w(size::MEASURE)
            .gap(space::X3)
            .child(title)
            .children(detail)
            .child(
                actions
                    .children(admin.then(ssh))
                    .children((!s.machines.fixed_commander).then(connect)),
            );
    }
    let mut actions = actions.children((!s.machines.fixed_commander).then(connect));
    if admin {
        actions = actions.children(super::update::all(s, th)).child(ssh());
    }
    row()
        .key("machines-head")
        .w_full()
        .gap(21.)
        .flex_wrap()
        .center_y()
        .child(brand::construct(th, 94.))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(TILE)
                .gap(5.)
                .child(title)
                .children(detail),
        )
        .children(s.store.link.as_ref().filter(|_| client).and_then(|link| {
            let route = link.route?;
            let words = crate::connection::route_chip(th, Some(route), link.rtt_ms);
            Some(
                text::line(th, words, brand::CODE)
                    .key("machine-connection")
                    .color(th.live),
            )
        }))
        .child(actions)
}

/// O2: when no machine can run threads and the commander's own machine is one with threads
/// turned off, say why nothing can run, and offer to turn them on (admins only).
fn no_runner(s: &State, th: &Theme) -> Option<El> {
    let f = fleet(s)?;
    if !f.admin {
        return None;
    }
    let runs = |m: &ftll_protocol::machine::FleetMachine| m.host.as_ref().is_none_or(|h| h.roles.threads);
    if f.machines.iter().any(runs) {
        return None;
    }
    let home = f.home.clone()?;
    let name = super::name_of(s, &home);
    Some(
        row()
            .key("machines-no-runner")
            .w_full()
            .max_w(size::MEASURE)
            .gap(space::X4)
            .center_y()
            .child(
                text::para(
                    th,
                    localized!(
                        th,
                        "Nothing can run a thread until a machine runs threads. {name} has threads turned off.",
                        "Nada puede ejecutar un hilo hasta que un equipo ejecute hilos. {name} tiene los hilos desactivados."
                    ),
                    text::UI,
                )
                .color(th.ink)
                .grow(1.0)
                .shrink(),
            )
            .child(
                theme::button(th, "turn-on-threads", localized!(th, "Turn on threads", "Activar hilos").as_str(), Tone::Primary)
                    .on_press(move |s: &mut State| s.set_role(home.clone(), ftll_protocol::fleet::THREADS, true)),
            ),
    )
}

/// Devices that asked to join without a code, each with the phrase to compare.
fn waiting(s: &State, th: &Theme) -> Option<El> {
    let pending: Vec<&Device> = fleet(s)?
        .devices
        .iter()
        .filter(|d| d.status == DeviceStatus::Pending)
        .collect();
    if pending.is_empty() {
        return None;
    }
    let cards = col()
        .w_full()
        .gap(space::X3)
        .children(pending.into_iter().enumerate().map(|(index, device)| {
            let id = device.id.clone();
            let kind = match device.role {
                Role::Client => th.tr("an app"),
                _ => th.tr("a machine"),
            };
            let card = col()
                .key(format!("pending-{}", device.id))
                .w_full()
                .padding(space::X4)
                .gap(space::X2)
                .child(
                    row()
                        .w_full()
                        .gap(space::X2)
                        .center_y()
                        .child(parts::mark(th, Status::Waiting))
                        .child(text::line(th, device.name.clone(), text::UI_STRONG).color(th.ink))
                        .child(
                            text::line(
                                th,
                                localized!(th, "wants to join as {kind}", "quiere unirse como {kind}"),
                                text::UI,
                            )
                            .color(th.ink2),
                        )
                        .child(el().grow(1.0))
                        .child(
                            theme::button(th, &format!("deny-{}", device.id), th.tr("Deny"), Tone::Quiet)
                                .on_press({
                                    let id = id.clone();
                                    move |s: &mut State| s.ask_revoke(id.clone())
                                }),
                        )
                        .child(
                            theme::button(
                                th,
                                &format!("review-{}", device.id),
                                th.tr("Compare phrase"),
                                if index == 0 {
                                    Tone::Primary
                                } else {
                                    Tone::Secondary
                                },
                            )
                            .on_press(move |s: &mut State| s.review(id.clone())),
                        ),
                )
                .children(device.phrase.as_ref().map(|phrase| parts::phrase(th, phrase)));
            theme::motion::unfold(card.fill(th.panel).border_sides(glass::BOTTOM, th.line))
        }));
    Some(cards)
}

fn machines(s: &State, th: &Theme, width: f32) -> Option<El> {
    let f = fleet(s)?;
    if f.machines.is_empty() {
        return None;
    }
    // Size columns from the available width once. A partial row keeps the same tracks.
    let columns = if width >= 2. * TILE + GUTTER { 2 } else { 1 };
    let tile_width = if columns == 2 {
        ((width - GUTTER) / 2.).floor()
    } else {
        width
    };
    let tiles =
        col()
            .key("machine-tiles")
            .w_full()
            .gap(22.)
            .children(f.machines.chunks(columns).enumerate().map(|(r, machines)| {
                row().w_full().min_h(200.).gap(GUTTER).items_start().children(
                    machines
                        .iter()
                        .enumerate()
                        .map(|(i, m)| tile(s, th, columns * r + i, m, tile_width).w(tile_width)),
                )
            }));
    Some(tiles)
}

/// What a route is called on a tile.
pub fn route_words(route: Route) -> &'static str {
    match route {
        Route::Local => "On this machine",
        Route::Lan => "Direct, on the LAN",
        Route::Direct => "Direct",
        Route::Relayed => "Relayed",
        Route::RelayedCommander => "Relayed through the construct",
        Route::RelayedN0 => "Relayed through n0",
        // SSH bootstrap (P2)
        Route::Ssh => "Over SSH",
    }
}

/// The meter's columns, 0..1, from the most runs in each step.
fn load(history: &[u32]) -> Vec<f32> {
    let peak = history.iter().copied().max().unwrap_or(0).max(FULL_LOAD);
    history.iter().map(|&runs| runs as f32 / peak as f32).collect()
}

/// One fact on a tile: a mark when it needs one, then its words.
fn fact(th: &Theme, key: String, status: Option<Status>, words: String, ink: rune::Color) -> El {
    row()
        .key(format!("{key}-row"))
        .w_full()
        .gap(space::X2)
        .center_y()
        .children(status.map(|st| parts::mark(th, st)))
        .child(
            text::caption(th, words.clone())
                .key(key)
                .help(words)
                .color(ink)
                .shrink(),
        )
}

/// A label typed by an admin can match a job but cannot identify hardware.
fn model(m: &FleetMachine) -> Option<&str> {
    m.host
        .as_ref()?
        .labels
        .iter()
        .find(|l| l.detected && l.key == "hardware")?
        .value
        .as_deref()
}

pub(crate) fn hardware(m: &FleetMachine) -> String {
    model(m).map_or_else(
        || format!("{} {}", os_name(&m.machine.os), m.machine.arch),
        |name| name.replace('-', " "),
    )
}

/// A route or a display name can change without changing the device. Prefer
/// the rental record and detected labels, then the reported OS and duties.
pub(crate) fn machine_icon(s: &State, m: &FleetMachine) -> MachineIcon {
    let host = m.host.as_ref();
    if crate::boat::rented_as(s, &m.machine.id).is_some()
        || host.is_some_and(|h| {
            h.labels
                .iter()
                .any(|l| l.detected && l.key == "provider" && l.value.as_deref() == Some("boat"))
        })
    {
        MachineIcon::Vm
    } else if model(m).is_some_and(|family| family.starts_with("MacBook")) {
        MachineIcon::Mac
    } else if m.machine.os == "macos" {
        MachineIcon::Studio
    } else if host.is_some_and(|h| h.roles.build || h.roles.devices) {
        MachineIcon::Server
    } else {
        MachineIcon::Terminal
    }
}

pub(crate) fn route_reading(
    s: &State,
    th: &Theme,
    machine: &ftll_protocol::machine::Machine,
    home: bool,
) -> (String, String) {
    // O2: on a client, "local" is the commander's machine, not this one.
    let route = match machine.route {
        Some(Route::Local) if home && super::remote_commander(s).is_none() => {
            localized!(
                th,
                "This Mac runs your construct",
                "Este Mac ejecuta tu constructo"
            )
        }
        Some(Route::Local) if super::remote_commander(s).is_some() => {
            localized!(
                th,
                "The machine running your construct",
                "El equipo del propio constructo"
            )
        }
        route => route
            .map_or(th.tr("Linked"), |route| th.tr(route_words(route)))
            .to_owned(),
    };
    let link = s.store.flows.as_ref().and_then(|flows| {
        let peer = if home {
            ftll_protocol::flows::Peer::Viewer
        } else {
            ftll_protocol::flows::Peer::Machine(machine.id.clone())
        };
        flows.link(&peer)
    });
    let reading = match link {
        Some(l) if l.rtt_ms.is_some() => crate::connection::route_chip(th, l.route, l.rtt_ms),
        _ => route.clone(),
    };
    (reading, route)
}

pub(crate) fn busy_threads(th: &Theme, n: u32, limit: u32) -> String {
    localized!(th, "{n} of {limit} busy", "{n} de {limit} ocupados")
}

pub(crate) fn thread_load(th: &Theme, m: &FleetMachine) -> Option<String> {
    let n = m.machine.load?.running_threads;
    Some(match m.host.as_ref().and_then(|host| host.roles.thread_slots) {
        Some(limit) => busy_threads(th, n, limit),
        None => localized!(th, "{n} running", "{n} en curso"),
    })
}

pub(crate) fn tile(s: &State, th: &Theme, index: usize, m: &FleetMachine, width: f32) -> El {
    let machine = &m.machine;
    let id = machine.id.clone();
    let online = machine.status == MachineStatus::Online;
    let home = super::home(s) == Some(&machine.id);
    let name = text::clipped(th, machine.display_name(), brand::geist(18., 550., 27.))
        .key(format!("machine-name-{id}"))
        .color(if online { th.ink } else { th.ink2 })
        .shrink();
    let system = hardware(m);
    let kind = if home {
        localized!(
            th,
            "{system} · Runs your construct",
            "{system} · Ejecuta tu constructo"
        )
    } else if m.host.as_ref().is_some_and(|h| h.roles.build) && crate::boat::rented_as(s, &id).is_none() {
        format!("{system} · {}", th.tr("Build machine"))
    } else {
        format!("{system} · {}", th.tr("Satellite"))
    };
    let inspector = crate::fleet::map::shown(s);
    // Keep the hardware alongside the name when there is room beside Details and the menu.
    let inline = !inspector && width >= 480.;
    let system_line = || {
        text::clipped(th, kind.clone(), brand::geist(13., 400., 20.))
            .help(kind.clone())
            .color(th.ink2)
            .shrink()
    };
    let head = row()
        .w_full()
        .h(size::CONTROL)
        .gap(10.)
        .center_y()
        .child(parts::lamp(
            th,
            if online {
                parts::Lamp::Live
            } else {
                parts::Lamp::Offline
            },
            7.,
        ))
        .child(name)
        // Boat machines (V1): a rented machine is a satellite like any other; the chip says its
        // provider side is in the Boat section below.
        .children(
            crate::boat::rented_as(s, &machine.id)
                .map(|_| parts::chip(th, "Boat", false, Look::Rest).key(format!("machine-boat-{id}"))),
        )
        .children(inline.then(system_line))
        .child(el().grow(1.0));
    let open = s.machines.details.contains(&id);
    let load_words = if !online {
        localized!(
            th,
            "Offline for {}",
            "Sin conexión desde hace {}",
            ago(th.language, s.sidebar.now(), machine.last_seen)
        )
    } else {
        thread_load(th, m).unwrap_or_else(|| localized!(th, "Load unavailable", "Carga no disponible"))
    };
    let mut figures = row()
        .key(format!("machine-figures-{id}"))
        .w_full()
        .center_y()
        .gap(12.);
    let mut facts = col().w_full().gap(space::X1);
    let mut details: Vec<El> = Vec::new();
    if open && index < METERS {
        details.push(text::caption(th, th.tr("last hour")));
        details.push(parts::load_meter(
            th,
            dither::id::METER + index as u32,
            &load(&m.history),
        ));
    }
    if online {
        // Route, backend, configuration, and (for a paired device) who approved it.
        // Boat machines (V1): a rented machine's Boat block follows its facts at once, so its
        // tile doesn't hold the room that lines up plain tiles' feet.
        let (reading, route) = route_reading(s, th, machine, home);
        figures = figures.child(
            text::clipped(th, reading, font::META)
                .key(format!("machine-route-{id}"))
                .help(route)
                .color(th.ink2)
                .shrink(),
        );
        let quiet = m
            .backend
            .as_ref()
            .is_some_and(|b| b.healthy && super::update::opencode_wanted(m).is_none());
        let backend = match &m.backend {
            // Self-update (U6): a version FTLL doesn't support says so.
            Some(b) if b.healthy => match super::update::opencode_wanted(m) {
                Some(wanted) => fact(
                    th,
                    format!("machine-backend-{id}"),
                    None,
                    localized!(
                        th,
                        "{} {}, and FTLL speaks {wanted}",
                        "{} {} y FTLL usa {wanted}",
                        backend_name(&b.id),
                        b.version.as_deref().unwrap_or(th.tr("of an unknown version"))
                    ),
                    th.ink,
                ),
                None => fact(
                    th,
                    format!("machine-backend-{id}"),
                    None,
                    format!("{} {}", backend_name(&b.id), b.version.as_deref().unwrap_or(""))
                        .trim()
                        .to_owned(),
                    th.ink2,
                ),
            },
            Some(b) => fact(
                th,
                format!("machine-backend-{id}"),
                Some(Status::Failed),
                localized!(
                    th,
                    "{} isn't answering{}",
                    "{} no responde{}",
                    backend_name(&b.id),
                    b.error.as_deref().map(|e| format!(": {e}")).unwrap_or_default()
                ),
                th.ink,
            ),
            None => fact(
                th,
                format!("machine-backend-{id}"),
                None,
                th.tr("No agent backend").to_owned(),
                th.ink3,
            ),
        };
        if quiet {
            details.push(backend);
        } else {
            facts = facts.child(backend);
        }
    }
    if let Some(config) = &m.config {
        let (status, words, ink) = match (&config.error, config.in_sync) {
            (Some(error), _) => (
                Some(Status::Failed),
                localized!(th, "Loadout failed: {error}", "Error de perfil: {error}"),
                th.ink,
            ),
            (None, true) => (
                None,
                localized!(
                    th,
                    "Loadout in sync, revision {}",
                    "Perfil sincronizado, revisión {}",
                    config.wanted.0
                ),
                th.ink2,
            ),
            (None, false) if online => (
                None,
                localized!(
                    th,
                    "Waiting for {} to confirm loadout revision {}.",
                    "Esperando que {} confirme la revisión {} del perfil.",
                    machine.display_name(),
                    config.wanted.0
                ),
                th.ink,
            ),
            (None, false) => (
                None,
                localized!(
                    th,
                    "Gets loadout revision {} when it's back",
                    "Recibirá la revisión {} del perfil al reconectarse",
                    config.wanted.0
                ),
                th.ink3,
            ),
        };
        let key = format!("machine-config-{id}");
        let line = if online && !config.in_sync && config.error.is_none() {
            text::para(th, words, text::CAPTION)
                .trace_name(text::CAPTION_TRACE)
                .key(key)
                .w_full()
                .color(ink)
        } else {
            fact(th, key, status, words, ink)
        };
        // In sync, it waits in Details; pending or failed, it shows.
        if config.error.is_none() && config.in_sync {
            details.push(line);
        } else {
            facts = facts.child(line);
        }
    }
    // Self-update (U6): what's out of date, on a card that's behind; nothing on one that's current.
    if let Some(words) = super::update::behind_words(s, machine) {
        facts = facts.child(fact(th, format!("machine-build-{id}"), None, words, th.ink));
    }
    // S5: a machine whose history went backwards mirrors nothing new until a person says so.
    if let Some(diverged) = &machine.diverged {
        details.push(
            text::para(th, diverged.reason.clone(), text::UI)
                .key(format!("machine-divergence-{id}"))
                .w_full()
                .color(th.ink2),
        );
        facts = facts.child(fact(
            th,
            format!("machine-diverged-{id}"),
            Some(Status::Failed),
            th.tr("Its history went backwards").to_owned(),
            th.ink,
        ));
    }
    // Build hosts and device mirrors (F1): what it offers the fleet.
    let roles = online
        .then(|| crate::fleet::view::roles(s, th, m, width))
        .flatten();
    let mut strip = None;
    let setup = roles.as_ref().is_some_and(|r| r.setting_up);
    if let Some(r) = roles {
        facts = facts.children(r.exceptions);
        details.extend(r.details);
        strip = Some(r.strip);
    }
    if let Some((target, repo)) = super::picker::preparing(s)
        && target == &id
    {
        facts = facts.child(fact(
            th,
            format!("machine-preparing-{id}"),
            Some(Status::Running),
            localized!(th, "Preparing {repo}", "Preparando {repo}"),
            th.ink,
        ));
    }
    let figures = figures.child(el().grow(1.)).child(
        text::line(th, load_words, brand::geist(13., 400., 20.))
            .key(format!("machine-load-{id}"))
            .color(th.ink2),
    );
    facts = facts.child(figures);
    let mut repos: Vec<_> = s
        .store
        .shell
        .projects
        .iter()
        .filter(|p| !p.sidebar.scratch && p.checkouts.iter().any(|c| c.machine == id))
        .filter_map(|p| {
            p.repo
                .as_ref()
                .map(|repo| repo.short())
                .or_else(|| (p.git == Some(true)).then_some(p.name.as_str()))
        })
        .collect();
    repos.sort_unstable();
    if let Some(first) = repos.first() {
        let more = repos.len() - 1;
        let words = if more == 0 {
            (*first).to_owned()
        } else {
            localized!(th, "{first} and {more} more", "{first} y {more} más")
        };
        facts = facts.child(fact(th, format!("machine-repos-{id}"), None, words, th.ink2));
        if s.machines.details.contains(&id) {
            for (i, repo) in repos.iter().enumerate().skip(1) {
                details.push(fact(
                    th,
                    format!("machine-repo-{id}-{i}"),
                    None,
                    (*repo).to_owned(),
                    th.ink2,
                ));
            }
        }
    }
    let head = if index < METERS || !details.is_empty() || repos.len() > 1 {
        let toggle = {
            let id = machine.id.clone();
            theme::motion::hover(
                row()
                    .key(format!("machine-details-{id}"))
                    .role("button")
                    .label(th.tr("Details"))
                    .checked(open)
                    .focusable(true)
                    .hit()
                    .gap(space::X1)
                    .center_y()
                    .child(text::caption(th, th.tr("Details")))
                    // Motion (A1): the chevron's two glyphs cross-fade in place as Details opens.
                    .child(
                        row()
                            .key(format!("machine-details-glyph-{id}"))
                            .child(theme::motion::swap(
                                &format!("machine-details-glyph-{id}"),
                                open,
                                parts::glyph_sized(
                                    if open {
                                        parts::Glyph::Down
                                    } else {
                                        parts::Glyph::Chevron
                                    },
                                    th.ink3,
                                    size::MARK,
                                ),
                            )),
                    ),
                th.hover,
            )
            .on_press(move |s: &mut State| s.toggle_machine_details(&id))
        };
        facts = facts.children(open.then(|| {
            theme::motion::unfold(
                col()
                    .key(format!("machine-details-body-{}", machine.id))
                    .w_full()
                    .gap(space::X1)
                    .pl(space::X2)
                    .border_sides(glass::LEFT, th.line)
                    .children(details),
            )
        }));
        head.child(toggle)
    } else {
        head
    };
    let head = head.child(super::actions::trigger(th, machine));
    let admin = fleet(s).is_some_and(|f| f.admin);
    // Self-update (U6): Update and an agent install can crowd it, so it wraps.
    // Boat machines (V1): a rented machine's actions lead the one row, and Delete ends it in
    // Revoke's place; while one of them asks, its confirm is the row. That row never wraps.
    let rented = crate::boat::rented_as(s, &machine.id)
        .filter(|_| admin)
        .map(|rented| crate::boat::view::actions(s, th, rented));
    let mut foot = row().w_full().gap(space::X1).center_y();
    if rented.is_none() {
        foot = foot.flex_wrap();
    }
    let is_rented = rented.is_some();
    let (rented_delete, rented_confirm) = match rented {
        Some(crate::boat::view::Foot::Buttons { lead, delete }) => {
            foot = foot.children(lead);
            (Some(delete), None)
        }
        Some(crate::boat::view::Foot::Confirm(confirm)) => (None, Some(confirm)),
        None => (None, None),
    };
    let update = admin.then(|| super::update::button(s, th, machine)).flatten();
    let install = admin.then(|| super::update::opencode_button(s, th, m)).flatten();
    let has_foot = is_rented || update.is_some() || install.is_some();
    foot = foot.children(update).children(install);
    if let Some(delete) = rented_delete {
        foot = foot.child(el().grow(1.0)).child(delete);
    }
    // Motion (A1): a rented machine's row is the closed form its confirm folds back into,
    // whatever buttons it holds; it shows once the confirm's words have gone.
    let foot = match rented_confirm {
        Some(confirm) => confirm,
        None if is_rented => theme::motion::folded(foot.key(format!("machine-foot-{id}"))),
        None => foot,
    };
    let node_size = if inspector || open || machine.diverged.is_some() {
        109.
    } else if setup {
        96.
    } else {
        72.
    };
    let art = if home && !setup {
        brand::construct(th, node_size * 0.72)
    } else {
        machine_icon(s, m).node(node_size)
    };
    // Reserve the expanded artwork's width so Details stays put as the icon grows.
    let slot = if home { 109. * 0.72 } else { 109. * 0.55 };
    let card = col()
        .key(format!("machine-{id}"))
        .role("group")
        .label(machine.display_name().to_owned())
        .border_sides(glass::TOP, th.line)
        .pt(17.)
        .pb(space::X3)
        .gap(16.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(space::X3)
                .min_h(52.)
                .child(el().w(slot).center().child(art.key(format!("machine-art-{id}"))))
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .w(0.)
                        .child(head)
                        .children((!inline).then(system_line)),
                ),
        )
        .children(strip)
        .child(facts.gap(space::X2))
        // Boat machines (V1): a rented machine's provider side, beside its FTLL health above.
        .children(
            crate::boat::rented_as(s, &machine.id)
                .map(|rented| crate::boat::view::in_fleet_tile(s, th, rented)),
        )
        .children(has_foot.then_some(foot));
    // Motion (A1): a rented machine that just registered unfolds into the grid as its tile in
    // Boat's strip folds away (`boat::view`).
    if crate::boat::rented_as(s, &machine.id).is_some() {
        theme::motion::unfold_late(card)
    } else {
        card
    }
}

/// Paired apps, one hairline row each.
fn apps(s: &State, th: &Theme) -> Option<El> {
    let f = fleet(s)?;
    let apps: Vec<&Device> = f
        .devices
        .iter()
        .filter(|d| d.role == Role::Client && d.status == DeviceStatus::Active)
        .collect();
    if apps.is_empty() {
        return None;
    }
    let now = s.sidebar.now();
    let count = apps.len();
    let rows = glass::card(
        th,
        col()
            .w_full()
            .children(apps.into_iter().enumerate().map(|(i, device)| {
                let id = device.id.clone();
                let scopes: Vec<&str> = device.scopes.iter().map(|s| s.name()).collect();
                let status = if f.you.as_ref() == Some(&device.id) {
                    localized!(th, "this app (you)", "esta app (tú)")
                } else {
                    match (device.links, device.last_seen) {
                        (0, Some(at)) => {
                            localized!(th, "Seen {} ago", "Visto hace {}", ago(th.language, now, at))
                        }
                        (0, None) => th.tr("Never linked").to_owned(),
                        _ => th.tr("Linked now").to_owned(),
                    }
                };
                parts::list_row(
                    th,
                    &format!("app-{}", device.id),
                    vec![
                        parts::mark(
                            th,
                            if device.links > 0 {
                                Status::Online
                            } else {
                                Status::Offline
                            },
                        ),
                        text::clipped(th, device.name.clone(), text::UI_STRONG)
                            .color(th.ink)
                            .grow(1.0)
                            .shrink(),
                        text::caption(th, scopes.join(", ")).shrink(),
                        text::figure(th, status)
                            .key(format!("app-status-{}", device.id))
                            .color(th.ink2),
                        theme::button(
                            th,
                            &format!("revoke-app-{}", device.id),
                            th.tr("Revoke"),
                            Tone::Quiet,
                        )
                        .on_press(move |s: &mut State| s.ask_revoke(id.clone())),
                    ],
                    i + 1 == count,
                )
            })),
    );
    Some(rows)
}

pub(crate) fn os_name(os: &str) -> &str {
    match os {
        "macos" => "macOS",
        "linux" => "Linux",
        "windows" => "Windows",
        other => other,
    }
}

pub(super) fn backend_name(id: &str) -> &str {
    match id {
        "opencode" => "OpenCode",
        other => other,
    }
}
