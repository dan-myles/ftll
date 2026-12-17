use ftll_design::theme::brand;
use ftll_protocol::fleet::CapState;
use ftll_protocol::machine::{FleetMachine, MachineStatus};
use rune::{El, col, el, row};

use super::{actions, fleet, home, view};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{Keys, Lamp, Tone};
use crate::theme::{self, Theme, glass, motion, parts, text};

fn tools(th: &Theme, m: &FleetMachine) -> El {
    let p = brand::palette(th);
    let mut rows = Vec::new();
    let mut add = |name: &str, status: String| {
        rows.push(
            row()
                .w_full()
                .center_y()
                .h(47.)
                .gap(10.)
                .border_sides(glass::TOP, p.border)
                .child(parts::lamp(th, Lamp::Live, 7.))
                .child(
                    text::clipped(th, name, brand::geist(14., 400., 21.))
                        .grow(1.)
                        .shrink()
                        .color(p.foreground),
                )
                .child(text::line(th, status, brand::mono(12., 400., 18.)).color(p.muted_foreground)),
        );
    };
    let online = m.machine.status == MachineStatus::Online;
    if online {
        if let Some(backend) = m.backend.as_ref().filter(|b| b.healthy) {
            add(view::backend_name(&backend.id), th.tr("Ready").into());
        }
        if let Some(host) = &m.host {
            for cap in host
                .capabilities
                .iter()
                .filter(|cap| cap.state == CapState::Available)
            {
                let name = match cap.key.as_str() {
                    "simlock" => "Simlock",
                    "baku" => "Baku",
                    "xcode" => "Xcode",
                    "executor" => "Executor",
                    _ => continue,
                };
                let status = match (cap.key.as_str(), host.device_capacity) {
                    ("simlock", 1) => localized!(th, "1 device slot", "1 plaza de dispositivo"),
                    ("simlock", n) if n > 1 => {
                        localized!(th, "{n} device slots", "{n} plazas de dispositivo")
                    }
                    _ => th.tr("Ready").to_owned(),
                };
                add(name, status);
            }
        }
    }
    if rows.is_empty() {
        let message = if online {
            localized!(th, "No tools reported", "Sin herramientas registradas")
        } else {
            th.tr("Offline").to_owned()
        };
        rows.push(text::caption(th, message).color(p.muted_foreground));
    }
    col()
        .w_full()
        .gap(13.)
        .child(
            text::line(
                th,
                localized!(th, "Available tools", "Herramientas disponibles"),
                brand::SECTION,
            )
            .color(p.foreground),
        )
        .child(col().w_full().children(rows))
}

pub(super) fn page(s: &State, th: &Theme, m: &FleetMachine) -> El {
    let p = brand::palette(th);
    let machine = &m.machine;
    let id = &machine.id;
    let is_home = home(s) == Some(id);
    let online = machine.status == MachineStatus::Online;
    let role = if is_home {
        th.tr("Construct")
    } else {
        th.tr("Satellite")
    };
    let route = if online {
        view::route_reading(s, th, machine, is_home).0
    } else {
        th.tr("Offline").to_owned()
    };
    let header = super::overview::page_header(
        th,
        view::machine_icon(s, m).node(109.),
        machine.display_name(),
        format!("{role} · {route}"),
    )
    .children((!online || fleet(s).is_some_and(|f| !f.admin)).then(|| {
        let id = id.clone();
        theme::button(
            th,
            "satellite-controls",
            &localized!(th, "Controls", "Controles"),
            Tone::Quiet,
        )
        .on_press_tx(move |s: &mut State, tx| s.manage_host(&id, tx))
    }))
    .children(fleet(s).is_some_and(|f| f.admin).then(|| {
        let id = id.clone();
        theme::button(th, "satellite-rename", th.tr("Rename"), Tone::Secondary)
            .on_press(move |s: &mut State| s.rename_satellite(&id))
    }));
    let projects = s
        .store
        .shell
        .projects
        .iter()
        .filter(|project| !project.sidebar.scratch && project.checkouts.iter().any(|c| &c.machine == id))
        .count();
    let system = view::os_name(&machine.os);
    let arch = match (machine.os.as_str(), machine.arch.as_str()) {
        ("macos", "aarch64") => "Apple silicon",
        (_, arch) => arch,
    };
    let running = online && m.backend.as_ref().is_some_and(|b| b.healthy);
    let unknown = localized!(th, "Unknown", "Desconocido");
    let agent = if !online {
        th.tr("Offline")
    } else if running {
        th.tr("Running")
    } else if m.backend.is_some() {
        th.tr("Failed")
    } else {
        &unknown
    };
    let when = |now| {
        machine.last_mirrored.map_or_else(
            || unknown.clone(),
            |at| crate::settings::backups::when(th.language(), now, at),
        )
    };
    let facts = [
        ("host", localized!(th, "Host", "Servidor"), machine.name.clone()),
        ("system", th.tr("System").to_owned(), format!("{system} · {arch}")),
        ("agent", th.tr("Agent").to_owned(), agent.to_owned()),
        ("projects", th.tr("Projects").to_owned(), projects.to_string()),
        (
            "mirror",
            localized!(th, "Last mirror", "Última sincronización"),
            when(Some(s.sidebar.now())),
        ),
    ];
    let facts = col()
        .w_full()
        .children(facts.into_iter().map(|(key, label, value)| {
            let hint = if key == "mirror" {
                when(None)
            } else {
                value.clone()
            };
            row()
                .w_full()
                .center_y()
                .h(46.)
                .gap(12.)
                .border_sides(glass::TOP, p.border)
                .child(text::line(th, label, brand::geist(14., 400., 21.)).color(p.muted_foreground))
                .child(el().grow(1.))
                .child(motion::words(
                    th,
                    text::clipped(th, value.clone(), brand::mono(13., 400., 20.))
                        .key(format!("satellite-{key}.{value}"))
                        .help(hint)
                        .shrink()
                        .color(if key == "agent" && running {
                            p.live
                        } else {
                            p.foreground
                        }),
                ))
        }));
    let threads = id.clone();
    let footer = row()
        .w_full()
        .pt(18.)
        .gap(9.)
        .center_y()
        .flex_wrap()
        .border_sides(glass::TOP, p.border)
        .child(el().grow(1.))
        .children(actions::disconnect_device(s, machine).map(|device| {
            parts::Button::new(localized!(th, "Disconnect", "Desconectar"))
                .large()
                .tone(Tone::Quiet)
                .build(th)
                .key("satellite-disconnect")
                .on_press(move |s: &mut State| s.ask_revoke(device.clone()))
        }))
        .child(
            parts::Button::new(localized!(th, "Open threads", "Abrir hilos"))
                .large()
                .tone(Tone::Primary)
                .keys(Keys::Return)
                .build(th)
                .key("satellite-threads")
                .press_on_return()
                .on_press(move |s: &mut State| {
                    s.machines.action = Some(actions::Action::Threads(threads.clone()))
                }),
        );
    motion::page(
        th,
        col()
            .key("satellite-page")
            .w_full()
            .gap(21.)
            .child(header)
            .child(facts)
            .child(tools(th, m))
            .child(footer),
    )
}
