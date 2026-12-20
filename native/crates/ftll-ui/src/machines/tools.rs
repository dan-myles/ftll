//! A device host's tools. The controls tile and this page share one Simlock
//! offer, the same machine confirmation and the result of the same request.

use crate::theme::font;
use ftll_design::theme::brand;
use ftll_protocol::MachineId;
use ftll_protocol::fleet::{self, CapState, Host, Tool};
use ftll_protocol::machine::{FleetMachine, MachineStatus};
use rune::{El, Tx, col, row};

use super::{actions, dialogs, overview::Page, view};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{Lamp, Tone};
use crate::theme::{self, Theme, glass, motion, parts, text};

impl State {
    pub(crate) fn show_worker_tools(&mut self, id: MachineId) {
        self.fleet_tab(crate::fleet::Tab::Machines);
        self.machines.page = Page::Tools(id);
    }

    pub(crate) fn ask_simlock(&mut self, id: MachineId) {
        let action = actions::Action::Simlock(id);
        if super::fleet(self).is_some_and(|f| action.available(f)) {
            self.machines.action = Some(action);
        }
    }
}

pub(super) fn missing(host: &Host) -> bool {
    host.roles.devices
        && host.capabilities.iter().find(|c| c.key == "simlock").map_or_else(
            || host.problems.iter().any(|p| p == "Simlock isn't installed"),
            |c| c.state == CapState::Unavailable,
        )
}

fn badge(th: &Theme, label: &str, online: bool) -> El {
    let p = brand::palette(th);
    text::line(th, label, font::META)
        .color(if online { th.live } else { p.muted_foreground })
        .px(8.)
        .py(3.)
        .border(1., p.border)
        .radius(theme::radius::EXCERPT)
}

fn line(th: &Theme, lamp: Lamp, title: &str, detail: &str) -> El {
    let p = brand::palette(th);
    row()
        .w_full()
        .center_y()
        .gap(13.)
        .min_h(68.)
        .border_sides(glass::TOP, p.border)
        .child(parts::lamp(th, lamp, 7.))
        .child(
            col()
                .grow(1.)
                .w(0.)
                .gap(3.)
                .child(text::clipped(th, title, brand::geist(15., 500., 23.)).color(p.foreground))
                .child(text::para(th, detail, brand::geist(13., 400., 20.)).color(p.muted_foreground)),
        )
}

pub(crate) fn offer(s: &State, th: &Theme, m: &FleetMachine, tone: Tone) -> Option<El> {
    let id = &m.machine.id;
    if !m.host.as_ref().is_some_and(missing)
        || m.machine.status != MachineStatus::Online
        || !super::fleet(s).is_some_and(|f| f.admin)
        || s.fleet.setup.running(id, Tool::Simlock)
    {
        return None;
    }
    let id = id.clone();
    Some(
        theme::button(th, &format!("simlock-setup-{id}"), th.tr("Set up Simlock"), tone)
            .on_press(move |s: &mut State| s.ask_simlock(id.clone())),
    )
}

pub(crate) fn progress(s: &State, th: &Theme, id: &MachineId) -> Option<El> {
    let setup = &s.fleet.setup;
    let (key, lamp, words) = if setup.running(id, Tool::Simlock) {
        ("running", Lamp::Signal, th.tr("Setting Simlock up…").to_owned())
    } else {
        let (lamp, words) = match setup.said.get(&(id.clone(), Tool::Simlock))? {
            Ok(steps) => (Lamp::Live, steps.last()?.clone()),
            Err(why) => (Lamp::Fault, why.clone()),
        };
        ("said", lamp, words)
    };
    Some(
        row()
            .key(format!("simlock-{key}-{id}"))
            .w_full()
            .center_y()
            .gap(8.)
            .child(parts::lamp(th, lamp, 7.))
            .child(
                text::para(th, words, brand::geist(13., 400., 20.))
                    .shrink()
                    .color(th.ink2),
            ),
    )
}

pub(super) fn page(s: &State, th: &Theme, m: &FleetMachine, host: &Host) -> El {
    let p = brand::palette(th);
    let machine = &m.machine;
    let id = &machine.id;
    let online = machine.status == MachineStatus::Online;
    let admin = online && super::fleet(s).is_some_and(|f| f.admin);
    let role = if !online {
        th.tr("Offline").into()
    } else if host.roles.build && host.roles.devices {
        localized!(
            th,
            "Build and device host",
            "Equipo de compilación y dispositivos"
        )
    } else if host.roles.devices {
        localized!(th, "Device host", "Equipo de dispositivos")
    } else {
        th.tr("Satellite").to_owned()
    };
    let os = view::os_name(&machine.os);
    let manage = id.clone();
    let head = row()
        .w_full()
        .center_y()
        .gap(16.)
        .child(view::machine_icon(s, m).node(96.))
        .child(
            col()
                .w(0.)
                .grow(1.)
                .gap(4.)
                .child(text::clipped(th, machine.display_name(), text::FLEET_HEAD).color(p.foreground))
                .child(
                    text::line(th, format!("{role} · {os}"), brand::geist(14., 400., 21.))
                        .color(p.muted_foreground),
                ),
        )
        .child(
            theme::button(
                th,
                "tools-manage",
                if admin { th.tr("Manage") } else { th.tr("Details") },
                Tone::Secondary,
            )
            .on_press_tx(move |s: &mut State, tx: &mut Tx| s.manage_host(&manage, tx)),
        );
    let capability = |key: &str| host.capabilities.iter().find(|c| c.key == key);
    let available = |key: &str| capability(key).is_some_and(|c| c.state == CapState::Available);
    let unavailable = localized!(th, "Unavailable", "No disponible");
    let tool = |key: &str, title: &str, ready: String| {
        let cap = capability(key);
        let (lamp, detail) = if !online {
            (Lamp::Offline, th.tr("Offline").to_owned())
        } else if key == "simlock" && missing(host) {
            (
                Lamp::Signal,
                localized!(
                    th,
                    "Needed to lease and mirror simulators.",
                    "Se necesita para asignar y ver simuladores."
                ),
            )
        } else if available(key) {
            (Lamp::Live, ready)
        } else {
            let (lamp, fallback) = match cap.map(|c| c.state) {
                Some(CapState::Failed) => (Lamp::Fault, th.tr("Failed")),
                Some(CapState::Installing) => (Lamp::Signal, th.tr("Installing…")),
                Some(CapState::Off) => (Lamp::Off, th.tr("Off")),
                _ => (Lamp::Offline, unavailable.as_str()),
            };
            (
                lamp,
                cap.and_then(|c| c.reason.as_deref())
                    .unwrap_or(fallback)
                    .to_owned(),
            )
        };
        line(th, lamp, title, &detail)
            .key(format!("tools-{key}"))
            .children(
                (online && available(key))
                    .then(|| badge(th, &localized!(th, "Installed", "Instalado"), false)),
            )
    };
    let simlock = tool(
        "simlock",
        "Simlock",
        if available("devices") {
            localized!(th, "Device mirroring ready", "Vista de dispositivos disponible")
        } else {
            capability("devices")
                .and_then(|c| c.reason.clone())
                .unwrap_or_else(|| th.tr("Off").into())
        },
    )
    .children(offer(s, th, m, Tone::Primary));
    let baku = tool(
        "baku",
        "Baku",
        if available("3d") {
            localized!(th, "3D rendering ready", "Renderizado 3D disponible")
        } else {
            localized!(th, "3D is off", "3D desactivado")
        },
    );
    let on = host.roles.build;
    let free = host.roles.build_slots.saturating_sub(host.builds_running);
    let (lamp, slots) = if !online {
        (Lamp::Offline, th.tr("Offline").to_owned())
    } else if !on {
        (Lamp::Off, th.tr("Off").to_owned())
    } else if host.roles.cordon {
        (Lamp::Off, localized!(th, "Draining", "En pausa"))
    } else if free == 1 {
        (
            Lamp::Live,
            localized!(th, "1 slot available", "1 plaza disponible"),
        )
    } else {
        (
            Lamp::Live,
            localized!(th, "{free} slots available", "{free} plazas disponibles"),
        )
    };
    let builds = line(th, lamp, th.tr("Builds"), &slots).children(admin.then(|| {
        let id = id.clone();
        parts::switch(th, "tools-builds", on)
            .label(th.tr("Builds"))
            .on_press(move |s: &mut State| s.set_role(id.clone(), fleet::BUILD, !on))
    }));
    motion::page(
        th,
        col()
            .key(format!("worker-tools-{id}"))
            .w_full()
            .gap(21.)
            .child(head)
            .child(
                col()
                    .w_full()
                    .gap(13.)
                    .child(text::line(th, th.tr("Worker tools"), brand::SECTION).color(p.foreground))
                    .child(
                        col()
                            .w_full()
                            .child(simlock)
                            .children(progress(s, th, id))
                            .child(baku)
                            .child(builds),
                    ),
            ),
    )
}

pub(super) fn sheet(s: &State, th: &Theme, id: &MachineId) -> Option<El> {
    let machine = &super::machine(s, id)?.machine;
    let name = machine.display_name();
    let os = view::os_name(&machine.os);
    let arch = match (machine.os.as_str(), machine.arch.as_str()) {
        ("macos", "aarch64" | "arm64") => "Apple silicon",
        (_, arch) => arch,
    };
    let version = fleet::SIMLOCK_VERSION;
    let title = localized!(th, "Install Simlock on {name}?", "¿Instalar Simlock en {name}?");
    Some(dialogs::panel(th, &format!("simlock-confirm-{id}"), title).w(504.)
        .child(text::para(th, localized!(th,
            "Simlock lets agents lease simulators and stream their screens to this Mac.",
            "Simlock permite a los agentes asignar simuladores y transmitir sus pantallas a este Mac."),
            brand::BODY.lh(23.)).color(th.ink))
        .child(text::para(th, localized!(th,
            "npm installs Simlock {version} and sets it to start at login. It needs Node 22 or later.",
            "npm instala Simlock {version} y lo inicia al abrir sesión. Necesita Node 22 o posterior."),
            brand::geist(14., 400., 21.)).color(th.ink2))
        .child(line(th, Lamp::Live, name, &format!("{os} · {arch}")).min_h(70.)
            .child(badge(th, th.tr("Online"), true)))
        .child(actions::buttons(th, format!("simlock-cancel-{id}"), format!("simlock-go-{id}"),
            &localized!(th, "Install Simlock", "Instalar Simlock"))))
}
