use ftll_design::theme::brand;
use ftll_protocol::MachineId;
use ftll_protocol::settings::{Level, Page};
use rune::{El, col, row};

use super::{preferences::section, schema_cards};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{self, Theme, glass, parts, parts::Tone, text};

pub(super) fn manage(s: &State, th: &Theme, id: &MachineId, tile: El, admin: bool) -> El {
    let level = Level::Machine { machine: id.clone() };
    let open = s.settings.context == level && s.settings.preference == Some("machine");
    let summary = row()
        .w_full()
        .min_h(82.)
        .gap(22.)
        .center_y()
        .border_sides(glass::TOP, th.line)
        .child(tile)
        .children(admin.then(|| {
            theme::button(
                th,
                &format!("context-machine-{id}"),
                if open { th.tr("Done") } else { th.tr("Manage") },
                Tone::Secondary,
            )
            .on_press(move |s: &mut State| {
                s.settings_context(if open { Level::Global } else { level.clone() });
                s.settings.preference = (!open).then_some("machine");
            })
        }));
    col().w_full().child(summary).children(
        (open && admin)
            .then(|| theme::motion::unfold(col().w_full().children(schema_cards(s, th, Page::Machines)))),
    )
}

pub(super) fn page(s: &State, th: &Theme) -> Vec<El> {
    let fleet = crate::machines::fleet(s);
    let admin = fleet.is_some_and(|f| f.admin);
    let title = row()
        .w_full()
        .center_y()
        .gap(12.)
        .flex_wrap()
        .child(
            col()
                .grow(1.)
                .min_w(195.)
                .gap(6.)
                .child(text::line(th, th.tr("Machines"), brand::PAGE_TITLE).color(th.ink))
                .child(
                    text::para(
                        th,
                        if admin {
                            localized!(
                                th,
                                "Choose a machine to manage its roles and limits.",
                                "Elige un equipo para gestionar sus roles y límites."
                            )
                        } else {
                            localized!(
                                th,
                                "Machines connected to your construct.",
                                "Equipos conectados a tu constructo."
                            )
                        },
                        brand::geist(15., 400., 23.),
                    )
                    .color(th.ink2),
                ),
        )
        .children(admin.then(|| {
            theme::button(th, "settings-pair", th.tr("Pair a machine"), Tone::Secondary).on_press(
                |s: &mut State| {
                    s.close_settings();
                    s.open_machines();
                    s.pair_machine();
                },
            )
        }));
    let mut out = vec![title];
    match fleet {
        Some(f) if !f.machines.is_empty() => out.extend(super::fleet_rows(s, th, true)),
        Some(_) => out.push(text::para(th, th.tr("No machines yet"), text::UI).color(th.ink2)),
        None => out.push(text::para(th, th.tr("Waiting for the construct"), text::UI).color(th.ink2)),
    }
    if admin && let Some(rent) = crate::boat::rent(s) {
        let connected = rent.provider.connected;
        let n = rent
            .machines
            .iter()
            .filter(|m| m.provider_state != "deleted")
            .count();
        let amount = crate::boat::view::dollars(rent.provider.spent_micro_dollars);
        let detail = if !connected {
            th.tr("Not connected").to_owned()
        } else if n == 1 {
            localized!(
                th,
                "1 machine · {amount} this month",
                "1 equipo · {amount} este mes"
            )
        } else {
            localized!(
                th,
                "{n} machines · {amount} this month",
                "{n} equipos · {amount} este mes"
            )
        };
        let active = s.settings.preference == Some("boat");
        let boat = row()
            .w_full()
            .gap(13.)
            .center_y()
            .min_h(70.)
            .border_sides(glass::TOP, th.line)
            .child(parts::lamp(
                th,
                if connected {
                    parts::Lamp::Live
                } else {
                    parts::Lamp::Offline
                },
                7.,
            ))
            .child(
                col()
                    .grow(1.)
                    .w(0.)
                    .shrink()
                    .gap(3.)
                    .child(text::line(th, "Boat", brand::geist(15., 500., 23.)).color(th.ink))
                    .child(text::para(th, detail, brand::geist(13., 400., 20.)).color(th.ink2)),
            )
            .child(
                theme::button(
                    th,
                    "settings-boat-manage",
                    if active { th.tr("Done") } else { th.tr("Manage") },
                    Tone::Secondary,
                )
                .on_press(|s: &mut State| s.settings.toggle_preference("boat")),
            );
        out.push(section(
            th,
            &localized!(th, "Cloud machines", "Equipos en la nube"),
            [boat],
        ));
        if active {
            out.extend(crate::boat::view::settings_card(s, th).map(theme::motion::unfold));
        }
    }
    if admin {
        out.push(
            col()
                .key("settings-reach")
                .w_full()
                .gap(12.)
                .child(text::line(th, th.tr("Who can reach this construct"), brand::SECTION).color(th.ink))
                .child(crate::machines::reach::control(s, th)),
        );

        let shown = s.settings.preference == Some("fleet-defaults");
        out.push(
            row().w_full().child(
                theme::button(
                    th,
                    "settings-fleet-defaults",
                    &if shown {
                        th.tr("Done").to_owned()
                    } else {
                        localized!(th, "Fleet defaults", "Valores de la flota")
                    },
                    Tone::Secondary,
                )
                .on_press(|s: &mut State| {
                    s.settings_context(Level::Global);
                    s.settings.toggle_preference("fleet-defaults");
                }),
            ),
        );
        if shown && s.settings.context == Level::Global {
            out.extend(
                schema_cards(s, th, Page::Machines)
                    .into_iter()
                    .map(theme::motion::unfold),
            );
        }
    }
    out.push(row().child(
        theme::button(th, "settings-open-machines", th.tr("Open Machines"), Tone::Quiet).on_press(
            |s: &mut State| {
                s.close_settings();
                s.open_machines();
            },
        ),
    ));
    out
}
