use ftll_design::theme::brand::{self, MachineIcon};
use ftll_protocol::provision::{Rent, Rented};
use rune::{El, col, el, row};

use super::{Act, setting_up, sheets, view};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{Lamp, Tone};
use crate::theme::{self, Theme, glass, motion, parts, text};

fn status(th: &Theme, m: &Rented) -> (Lamp, String) {
    if let Some(op) = m.op.as_deref() {
        if setting_up(m) {
            return (Lamp::Signal, localized!(th, "Joining", "Conectando"));
        }
        return (Lamp::Signal, view::op_words(th, op));
    }
    if m.ready {
        (Lamp::Live, th.tr("Ready").into())
    } else if m.provider_state == "stopped" {
        (Lamp::Offline, th.tr("Stopped").into())
    } else if m.provider_state == "running" {
        let health = view::health_words(th, &m.health);
        (
            Lamp::Signal,
            localized!(th, "Running · {health}", "En marcha · {health}"),
        )
    } else {
        (Lamp::Signal, view::provider_words(th, &m.provider_state))
    }
}

fn action(s: &State, th: &Theme, m: &Rented) -> El {
    let id = m.id.clone();
    if m.op.is_none() && matches!(m.provider_state.as_str(), "running" | "stopped") {
        let act = if m.provider_state == "stopped" {
            Act::Delete
        } else {
            Act::Stop
        };
        return theme::button(
            th,
            &format!("boat-{}-{id}", view::act_key(act)),
            &view::act_label(th, act),
            Tone::Secondary,
        )
        .on_press(move |s: &mut State| s.confirm_boat(id.clone(), act));
    }
    let setup = setting_up(m) || m.op.as_deref() == Some("cancel");
    let machine = m
        .machine
        .clone()
        .filter(|id| crate::machines::machine(s, id).is_some());
    theme::button(
        th,
        &format!("boat-details-{id}"),
        th.tr("Details"),
        Tone::Secondary,
    )
    .on_press_tx(move |s: &mut State, tx| {
        if setup {
            s.show_boat_setup(id.clone());
        } else if let Some(machine) = &machine {
            s.manage_host(machine, tx);
        } else {
            s.show_fleet_overview();
            tx.scroll_into_view(format!("boat-machine-{id}"));
        }
    })
}

fn remaining(th: &Theme, m: &Rented, now: i64) -> String {
    let Some(at) = m
        .stops_at
        .filter(|_| matches!(m.provider_state.as_str(), "starting" | "running"))
    else {
        return "–".into();
    };
    let minutes = (at.saturating_sub(now).max(0) as u64).div_ceil(60_000);
    if minutes == 0 {
        th.tr("now").into()
    } else if minutes.is_multiple_of(60) {
        format!("{}h", minutes / 60)
    } else {
        format!("{minutes}m")
    }
}

fn table(s: &State, th: &Theme, rent: &Rent, width: f32) -> El {
    let p = brand::palette(th);
    let now = s.sidebar.now();
    let narrow = width < 720.;
    let scale = ((width.min(940.) - 280.) / 660.).clamp(0.67, 1.);
    let labels = [
        th.tr("Machine").to_owned(),
        localized!(th, "Size", "Tamaño"),
        th.tr("Status").to_owned(),
        localized!(th, "Auto-stop", "Parada automática"),
        th.tr("Session").to_owned(),
        String::new(),
    ];
    let cell = |i: usize, child: El| {
        let slot = row().center_y().child(child);
        if i == 0 {
            slot.w(0.).grow(1.)
        } else if i == 5 {
            slot.w(90.)
        } else {
            slot.w([0., 125., 142., 115., 90.][i] * scale)
        }
    };
    let head = row()
        .w_full()
        .h(42.)
        .center_y()
        .gap(15.)
        .children(labels.iter().enumerate().map(|(i, label)| {
            cell(
                i,
                text::clipped(th, label, brand::geist(13., 400., 20.)).color(p.muted_foreground),
            )
        }));
    col()
        .w_full()
        .children((!narrow).then_some(head))
        .children(rent.machines.iter().map(|m| {
            let id = &m.id;
            let (lamp, state) = status(th, m);
            let value = |key: &str, words: String| {
                motion::words(
                    th,
                    text::clipped(th, words.clone(), brand::geist(14., 400., 22.))
                        .key(format!("boat-{key}-{id}.{words}"))
                        .help(words)
                        .shrink()
                        .color(p.foreground),
                )
            };
            let name = value("name", m.name.clone());
            let size = value("size", sheets::size_name(&m.size));
            let health = row()
                .center_y()
                .gap(8.)
                .shrink()
                .child(parts::lamp(th, lamp, 7.))
                .child(
                    text::clipped(th, state.clone(), brand::geist(13., 400., 20.))
                        .help(state.clone())
                        .key(format!("boat-state-{id}.{state}"))
                        .shrink()
                        .color(p.muted_foreground),
                );
            let ttl = value("ttl", remaining(th, m, now));
            let cost = value(
                "session",
                m.session_micro_dollars
                    .map_or_else(|| "–".to_owned(), view::dollars),
            );
            let confirming =
                rent.provider.connected && s.boat.confirm.as_ref().is_some_and(|(target, _)| target == id);
            let action = if rent.provider.connected && !confirming {
                action(s, th, m)
            } else {
                el()
            };
            let body = if narrow {
                col()
                    .w_full()
                    .py(12.)
                    .gap(8.)
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .gap(12.)
                            .child(cell(0, name))
                            .child(size)
                            .child(action),
                    )
                    .child(health)
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .gap(10.)
                            .flex_wrap()
                            .child(text::caption(th, labels[3].clone()))
                            .child(ttl)
                            .child(text::caption(th, labels[4].clone()))
                            .child(cost),
                    )
            } else {
                row().w_full().gap(15.).min_h(77.).center_y().children(
                    [name, size, health, ttl, cost, action]
                        .into_iter()
                        .enumerate()
                        .map(|(i, v)| cell(i, v)),
                )
            };
            let mut line = col()
                .key(format!("boat-row-{id}"))
                .w_full()
                .border_sides(glass::TOP, p.border)
                .child(body);
            if let Some(error) = &m.error {
                line = line.child(text::para(th, error, brand::BODY).color(p.destructive).pb(12.));
            }
            if confirming && let view::Foot::Confirm(confirm) = view::actions(s, th, m) {
                line = line.child(confirm.pb(12.));
            }
            line
        }))
}

pub(crate) fn page(s: &State, th: &Theme, rent: &Rent, width: f32) -> El {
    let p = brand::palette(th);
    let n = rent.machines.len();
    let total = view::dollars(rent.provider.spent_micro_dollars);
    let line = if n == 1 {
        localized!(
            th,
            "1 rented machine · {total} this month",
            "1 máquina alquilada · {total} este mes"
        )
    } else {
        localized!(
            th,
            "{n} rented machines · {total} this month",
            "{n} máquinas alquiladas · {total} este mes"
        )
    };
    let connected = rent.provider.connected;
    let header = crate::machines::page_header(
        th,
        MachineIcon::Vm.node(100.),
        &localized!(th, "Boat machines", "Máquinas Boat"),
        line,
    )
    .children((connected && !s.boat.adding()).then(|| {
        theme::button(
            th,
            "boat-add-open",
            &localized!(th, "Add machine", "Añadir equipo"),
            Tone::Primary,
        )
        .on_press(State::open_boat_add)
    }));
    let account = if connected {
        let host = crate::connection::commander(s);
        localized!(th, "Connected on {host}", "Conectada en {host}")
    } else {
        localized!(th, "Disconnected", "Sin conexión")
    };
    let settings = row()
        .w_full()
        .min_h(70.)
        .gap(13.)
        .center_y()
        .border_sides(glass::TOP, p.border)
        .child(parts::lamp(
            th,
            if connected { Lamp::Live } else { Lamp::Offline },
            7.,
        ))
        .child(
            col()
                .grow(1.)
                .w(0.)
                .gap(3.)
                .child(
                    text::line(
                        th,
                        localized!(th, "Boat account", "Cuenta de Boat"),
                        brand::geist(15., 500., 23.),
                    )
                    .color(p.foreground),
                )
                .child(text::clipped(th, account, brand::geist(13., 400., 20.)).color(p.muted_foreground)),
        )
        .child(
            theme::button(th, "boat-account-settings", th.tr("Settings"), Tone::Secondary).on_press(
                |s: &mut State| {
                    s.open_settings_page(ftll_protocol::settings::Page::Machines);
                    s.settings.preference = Some("boat");
                },
            ),
        );
    motion::page(
        th,
        col()
            .key("boat-machines")
            .w_full()
            .gap(21.)
            .child(header)
            .children(
                s.boat
                    .error
                    .as_ref()
                    .filter(|_| !s.boat.dialog())
                    .map(|e| text::para(th, e, brand::BODY).color(p.destructive)),
            )
            .child(table(s, th, rent, width))
            .child(settings),
    )
}
