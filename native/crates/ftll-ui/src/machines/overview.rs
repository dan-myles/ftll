use ftll_design::theme::brand;
use ftll_protocol::fleet::BuildState;
use ftll_protocol::machine::{Fleet, FleetMachine, MachineStatus};
use rune::{El, Tx, col, el, row};

use super::{fleet, view};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{Lamp, Tone};
use crate::theme::{self, Theme, glass, motion, parts, text};

#[derive(Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Overview,
    Controls,
    Satellite(ftll_protocol::MachineId),
    Boat,
    Updates,
    Tools(ftll_protocol::MachineId),
}

impl State {
    pub(crate) fn manage_host(&mut self, id: &ftll_protocol::MachineId, tx: &mut Tx) {
        self.show_fleet_controls();
        tx.scroll_into_view(format!("machine-{id}"));
    }

    pub(crate) fn show_fleet_controls(&mut self) {
        self.fleet_tab(crate::fleet::Tab::Machines);
        self.machines.page = Page::Controls;
    }

    pub(crate) fn show_boat_machines(&mut self) {
        self.fleet_tab(crate::fleet::Tab::Machines);
        self.machines.page = Page::Boat;
    }

    pub(crate) fn show_fleet_overview(&mut self) {
        self.fleet_tab(crate::fleet::Tab::Machines);
        self.machines.page = Page::Overview;
    }
}

pub(super) fn shown(s: &State) -> bool {
    s.machines.page == Page::Overview
        && s.fleet.tab == crate::fleet::Tab::Machines
        && fleet(s).is_some_and(|f| !f.machines.is_empty())
}

pub(crate) fn shows_minutes(s: &State) -> bool {
    if !s.machines.open || s.fleet.tab != crate::fleet::Tab::Machines {
        return false;
    }
    match &s.machines.page {
        Page::Satellite(id) => super::machine(s, id).is_some_and(|m| m.machine.last_mirrored.is_some()),
        Page::Boat => crate::boat::rent(s).is_some_and(|r| {
            r.machines.iter().any(|m| {
                m.stops_at.is_some_and(|at| at > s.sidebar.now())
                    && matches!(m.provider_state.as_str(), "starting" | "running")
            })
        }),
        _ => false,
    }
}

pub(crate) fn page_header(th: &Theme, art: El, title: &str, subtitle: String) -> El {
    let p = brand::palette(th);
    row().w_full().center_y().gap(16.).child(art).child(
        col()
            .w(0.)
            .grow(1.)
            .gap(4.)
            .child(
                text::clipped(th, title, text::FLEET_HEAD)
                    .help(title.to_owned())
                    .color(p.foreground),
            )
            .child(text::para(th, subtitle, brand::geist(14., 400., 21.)).color(p.muted_foreground)),
    )
}

pub(super) fn header(s: &State, th: &Theme, f: &Fleet, title: String, line: String) -> El {
    let p = brand::palette(th);
    let online = f
        .machines
        .iter()
        .filter(|m| m.machine.status == MachineStatus::Online)
        .count();
    let threads = crate::fleet::view::running_threads(f).map_or_else(|| "–".into(), |n| n.to_string());
    let builds = f
        .activity
        .builds
        .iter()
        .filter(|b| matches!(b.state, BuildState::Running | BuildState::Syncing))
        .count();
    let figures = [
        (
            "online",
            th.tr("Online"),
            format!("{online} / {}", f.machines.len()),
        ),
        ("threads", th.tr("Threads"), threads),
        ("builds", th.tr("Builds"), builds.to_string()),
        ("devices", th.tr("Devices"), f.activity.leases.len().to_string()),
    ];
    col()
        .key("machines-head")
        .w_full()
        .gap(21.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(16.)
                .child(brand::construct(th, 74.))
                .child(
                    col()
                        .grow(1.)
                        .w(0.)
                        .gap(4.)
                        .child(
                            text::para(th, title, text::FLEET_HEAD)
                                .key("machines-fact")
                                .color(p.foreground),
                        )
                        .child(
                            text::para(th, line, brand::geist(14., 400., 21.))
                                .key("machines-line")
                                .color(p.muted_foreground),
                        ),
                )
                .children(view::pair(s, th)),
        )
        .child(
            row()
                .key("overview-counts")
                .w_full()
                .gap(12.)
                .py(20.)
                .border_sides([1., 0., 1., 0.], p.border)
                .children(figures.into_iter().map(|(key, label, value)| {
                    col()
                        .w(0.)
                        .grow(1.)
                        .gap(3.)
                        .child(text::line(th, label, brand::geist(13., 400., 20.)).color(p.muted_foreground))
                        .child(motion::words(
                            th,
                            text::line(th, value.clone(), text::RESULT_VALUE)
                                .key(format!("overview-{key}.{value}"))
                                .color(p.foreground),
                        ))
                })),
        )
}

pub(super) fn list(s: &State, th: &Theme, f: &Fleet) -> El {
    let actions = row()
        .w_full()
        .center_y()
        .gap(9.)
        .flex_wrap()
        .mt(12.)
        .children((!s.machines.fixed_commander).then(|| view::change_construct(s, th, false)))
        .child(el().grow(1.))
        .children(f.admin.then(|| {
            theme::button(
                th,
                "show-updates",
                &localized!(th, "Update machines", "Actualizar equipos"),
                Tone::Secondary,
            )
            .on_press(|s: &mut State| s.machines.page = Page::Updates)
        }))
        .children(f.admin.then(|| {
            theme::button(th, "add-ssh", th.tr("Add over SSH"), Tone::Secondary).on_press(State::open_ssh)
        }));
    motion::page(
        th,
        col()
            .key("fleet-overview-list")
            .w_full()
            .children(f.machines.iter().map(|m| machine(s, th, m)))
            .child(actions),
    )
}

fn machine(s: &State, th: &Theme, m: &FleetMachine) -> El {
    let p = brand::palette(th);
    let machine = &m.machine;
    let id = machine.id.clone();
    let online = machine.status == MachineStatus::Online;
    let home = super::home(s) == Some(&id);
    let name = machine.display_name();
    let manage = online && fleet(s).is_some_and(|f| f.admin);
    let role = if home {
        th.tr("Construct")
    } else if crate::boat::rented_as(s, &id).is_some() {
        "Boat VM"
    } else if m.host.as_ref().is_some_and(|h| h.roles.build) {
        th.tr("Build machine")
    } else {
        th.tr("Satellite")
    };
    let system = view::os_name(&machine.os);
    let subtitle = if system.is_empty() {
        role.to_owned()
    } else {
        format!("{role} · {system}")
    };
    let (reading, route) = if online {
        view::route_reading(s, th, machine, home)
    } else {
        (th.tr("Offline").to_owned(), th.tr("Offline").to_owned())
    };
    let warning = if machine.diverged.is_some() {
        Some(th.tr("Its history went backwards").to_owned())
    } else if m.config.as_ref().is_some_and(|c| c.error.is_some()) {
        Some(localized!(th, "Loadout failed", "Error de perfil"))
    } else if online && let Some(issue) = m.host.as_ref().and_then(|host| host.problems.first()) {
        Some(issue.clone())
    } else if online && m.backend.as_ref().is_some_and(|b| !b.healthy) {
        Some(localized!(th, "Agent unavailable", "Agente no disponible"))
    } else {
        None
    };
    row()
        .key(format!("machine-{id}"))
        .role("group")
        .label(name.to_owned())
        .w_full()
        .min_h(82.)
        .gap(22.)
        .center_y()
        .border_sides(glass::TOP, p.border)
        .child(
            el().size(72., 72.).center().child(
                view::machine_icon(s, m)
                    .node(72.)
                    .key(format!("machine-art-{id}")),
            ),
        )
        .child(
            col()
                .w(0.)
                .grow(1.)
                .gap(3.)
                .child(
                    text::clipped(th, name, brand::geist(16., 510., 24.))
                        .help(name.to_owned())
                        .color(p.foreground),
                )
                .child(text::clipped(th, subtitle, brand::geist(13., 400., 20.)).color(p.muted_foreground))
                .children(warning.map(|w| text::para(th, w, brand::geist(13., 400., 20.)).color(th.fail))),
        )
        .child(
            row()
                .center_y()
                .gap(8.)
                .shrink()
                .min_w(0.)
                .child(parts::lamp(
                    th,
                    if online { Lamp::Live } else { Lamp::Offline },
                    7.,
                ))
                .child(
                    text::clipped(th, reading, brand::geist(13., 400., 20.))
                        .key(format!("machine-route-{id}"))
                        .help(route)
                        .color(p.muted_foreground)
                        .shrink(),
                ),
        )
        .children(manage.then(|| {
            let id = id.clone();
            theme::button(
                th,
                &format!("satellite-details-{id}"),
                th.tr("Details"),
                Tone::Quiet,
            )
            .on_press(move |s: &mut State| s.machines.page = Page::Satellite(id.clone()))
        }))
        .children(m.host.as_ref().filter(|h| h.roles.devices).map(|_| {
            let id = id.clone();
            theme::button(
                th,
                &format!("show-tools-{id}"),
                th.tr("Worker tools"),
                Tone::Quiet,
            )
            .on_press(move |s: &mut State| s.show_worker_tools(id.clone()))
        }))
        .child(
            theme::button(
                th,
                &format!("manage-{id}"),
                if manage { th.tr("Manage") } else { th.tr("Details") },
                Tone::Secondary,
            )
            .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                if manage {
                    s.manage_host(&id, tx);
                } else {
                    s.machines.page = Page::Satellite(id.clone());
                }
            }),
        )
}
