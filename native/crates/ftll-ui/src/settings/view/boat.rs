use ftll_design::theme::brand::{self, MachineIcon};
use ftll_protocol::provision::{Provider, Rent};
use rune::{El, col, row, text_input};

use super::preferences::preference_row;
use crate::app::State;
use crate::boat::view::{dollars, hours_words};
use crate::i18n::Translate;
use crate::theme::parts::{Button, Keys, Tone};
use crate::theme::{self, Theme, glass, icon, motion, parts, space, text};

fn limits(th: &Theme, p: &Provider) -> El {
    let mut rows = Vec::new();
    if let Some(reference) = &p.reference {
        rows.push(
            text::caption(th, reference.clone())
                .key("boat-reference")
                .color(th.ink2),
        );
    }
    if let Some(scope) = &p.scope {
        rows.push(text::para(th, scope, text::UI).color(th.ink2));
    } else if p.connected {
        rows.push(
            text::para(
                th,
                localized!(
                    th,
                    "Scope not reported. Boat requires account.read to show it, which FTLL doesn’t request.",
                    "Alcance no indicado. Boat requiere account.read para mostrarlo y FTLL no lo solicita."
                ),
                text::UI,
            )
            .color(th.ink2),
        );
    }
    rows.push(text::para(th, localized!(th,
        "Use a scoped key with only sandbox.create, sandbox.read, sandbox.update, sandbox.stop, sandbox.resume, sandbox.delete-own and exec. Satellites never see the key.",
        "Usa una clave limitada a sandbox.create, sandbox.read, sandbox.update, sandbox.stop, sandbox.resume, sandbox.delete-own y exec. Los satélites nunca ven la clave."
    ), text::UI).color(th.ink2));
    let g = &p.guard;
    let limits = [
        (localized!(th, "Sizes", "Tamaños"), g.sizes.join(", ")),
        (
            localized!(th, "Auto-stop", "Parada automática"),
            localized!(
                th,
                "{} by default, {} at most{}",
                "{} por defecto, {} como máximo{}",
                hours_words(th, g.ttl_default_secs),
                hours_words(th, g.ttl_max_secs),
                if g.auto_extend {
                    localized!(th, ", kept alive while busy", ", se mantiene si está ocupada")
                } else {
                    String::new()
                }
            ),
        ),
        (
            localized!(th, "Running at once", "En marcha a la vez"),
            g.max_running.to_string(),
        ),
        (
            localized!(th, "Monthly cap", "Tope mensual"),
            localized!(
                th,
                "{}, {} spent",
                "{}, {} gastado",
                dollars(g.monthly_cap_micro_dollars),
                dollars(p.spent_micro_dollars)
            ),
        ),
    ];
    for (i, (name, value)) in limits.into_iter().enumerate() {
        rows.push(
            row()
                .key(format!("boat-limit-{i}"))
                .w_full()
                .px(space::X1)
                .py(space::X2)
                .gap(space::X3)
                .child(text::line(th, name, text::UI).color(th.ink2).grow(1.0))
                .child(
                    row()
                        .key(format!("boat-limit-{i}-value"))
                        .child(theme::motion::words(
                            th,
                            text::line(th, value.clone(), text::UI)
                                .key(format!("boat-limit-{i}-value.{value}"))
                                .color(th.ink),
                        )),
                ),
        );
    }
    rows.push(
        text::caption(
            th,
            localized!(
                th,
                "Change limits with ftll providers boat guard",
                "Cambia los límites con ftll providers boat guard"
            ),
        )
        .key("boat-limits-how")
        .color(th.ink3)
        .px(space::X1)
        .py(space::X2),
    );
    col().w_full().key("boat-limits").children(rows)
}

fn key_field(s: &State, th: &Theme, replacing: bool) -> El {
    let (label, style) = if replacing {
        (
            localized!(th, "New API key", "Nueva clave de API"),
            brand::geist(14., 400., 22.),
        )
    } else {
        (
            localized!(th, "Boat API key", "Clave de API de Boat"),
            brand::mono(14., 400., 22.),
        )
    };
    let palette = brand::palette(th);
    let input = text_input(&s.boat.key, th.text(style))
        .key("boat-key")
        .label(label.clone())
        .placeholder(
            localized!(th, "Paste your key", "Pega tu clave"),
            palette.foreground,
        )
        .single_line()
        .secure()
        .color(th.ink)
        .w_full()
        .min_h(44.)
        .px(14.)
        .py(11.)
        .radius(brand::RADIUS_FIELD)
        .fill(palette.well)
        .border(1., palette.input)
        .on_edit_opt(move |s: &mut State| {
            (!s.boat.connecting && s.boat.replacing == replacing && s.settings.preference == Some("boat"))
                .then_some(&mut s.boat.key)
        })
        .on_submit(|s: &mut State, _| s.connect_boat());
    col()
        .key("boat-key-form")
        .w_full()
        .gap(8.)
        .child(text::line(th, label, brand::geist(14., 500., 21.)).color(th.ink))
        .child(if replacing { input.autofocus() } else { input })
}

fn submit(s: &State, th: &Theme, replacing: bool) -> El {
    let label = if s.boat.connecting {
        localized!(th, "Checking", "Comprobando")
    } else if replacing {
        localized!(th, "Check and replace", "Comprobar y reemplazar")
    } else {
        th.tr("Connect").to_owned()
    };
    let button = Button::new(&label).tone(Tone::Primary);
    let button = if replacing {
        button.large().keys(Keys::Return)
    } else {
        button
    };
    let button = button.build_paper(th).key("boat-connect");
    motion::words(
        th,
        row()
            .key(format!("boat-connect-label.{label}"))
            .child(if s.boat.connecting {
                button
            } else {
                button.on_press(State::connect_boat)
            }),
    )
}

fn failure(s: &State, th: &Theme) -> Option<El> {
    s.boat
        .error
        .as_ref()
        .map(|error| motion::unfold(super::failure(th, "boat-settings-error", error)))
}

pub(super) fn replace_sheet(s: &State, th: &Theme) -> El {
    let dismiss = if s.boat.connecting {
        th.tr("Close")
    } else {
        th.tr("Cancel")
    };
    super::panel(
        th,
        "boat-replace-sheet",
        localized!(th, "Replace Boat key", "Reemplazar clave de Boat"),
        State::dismiss_boat_key,
    )
    .child(key_field(s, th, true))
    .child(
        text::para(
            th,
            localized!(
                th,
                "FTLL checks the new key before replacing the current one.",
                "FTLL comprueba la nueva clave antes de reemplazar la actual."
            ),
            brand::geist(14., 400., 21.),
        )
        .color(th.ink2),
    )
    .children(failure(s, th))
    .child(
        parts::sheet_actions(th)
            .pt(18.)
            .gap(9.)
            .flex_wrap()
            .child(motion::words(
                th,
                row().key(format!("boat-dismiss.{dismiss}")).child(
                    Button::new(dismiss)
                        .tone(Tone::Quiet)
                        .large()
                        .build_paper(th)
                        .key("boat-replace-cancel")
                        .on_press(State::dismiss_boat_key),
                ),
            ))
            .child(submit(s, th, true)),
    )
}

fn totals(th: &Theme, rent: &Rent) -> El {
    let count = |state: &str| {
        rent.machines
            .iter()
            .filter(|m| m.provider_state == state)
            .count()
            .to_string()
    };
    let cells = [
        (
            "spent",
            localized!(th, "Month to date", "Este mes"),
            dollars(rent.provider.spent_micro_dollars),
        ),
        ("active", localized!(th, "Active", "Activas"), count("running")),
        (
            "stopped",
            localized!(th, "Stopped", "Detenidas"),
            count("stopped"),
        ),
    ];
    row()
        .key("boat-totals")
        .w_full()
        .gap(12.)
        .py(20.)
        .border_sides(glass::HORIZONTAL, th.line)
        .children(cells.into_iter().map(|(id, name, value)| {
            col()
                .grow(1.)
                .w(0.)
                .gap(3.)
                .child(text::para(th, name, text::NEW_THREAD_META).color(th.ink2))
                .child(motion::words(
                    th,
                    text::line(th, value.clone(), text::RESULT_VALUE)
                        .key(format!("boat-{id}.{value}"))
                        .color(th.ink),
                ))
        }))
}

fn account_button(th: &Theme, key: &str, label: &str) -> El {
    Button::new(label).build_paper(th).key(key)
}

fn connected(s: &State, th: &Theme) -> El {
    let host = crate::connection::commander(s);
    let replace = if s.boat.connecting && !s.boat.replacing {
        localized!(th, "Checking", "Comprobando")
    } else {
        localized!(th, "Replace key", "Cambiar clave")
    };
    let key = preference_row(
        th,
        th.tr("API key"),
        &localized!(th, "Stored on {host}", "Guardada en {host}"),
        motion::words(
            th,
            row()
                .key(format!("boat-replace-label.{replace}"))
                .child(account_button(th, "boat-replace", &replace).on_press(State::toggle_boat_replace)),
        ),
        Some(icon::icon(&icon::LOCK, th.ink2)),
    );
    let rentals = preference_row(
        th,
        &localized!(th, "Rented machines", "Equipos alquilados"),
        &localized!(
            th,
            "View active sessions and costs.",
            "Ver sesiones activas y costes."
        ),
        account_button(th, "boat-rentals", th.tr("Manage")).on_press(|s: &mut State| {
            s.close_settings();
            s.open_machines();
            s.show_boat_machines();
        }),
        Some(icon::icon(&icon::PANEL_RIGHT, th.ink2)),
    );
    col()
        .key("boat-account-actions")
        .w_full()
        .child(key.min_h(70.))
        .child(rentals.min_h(70.))
}

fn disconnect(th: &Theme) -> El {
    let detail = localized!(
        th,
        "Disconnect? The key leaves the vault and automation stops. Machines stay at Boat, running or stopped as they are.",
        "¿Desconectar? La clave sale del almacén y la automatización se detiene. Los equipos permanecen en Boat en su estado actual."
    );
    motion::unfold_over(
        row()
            .key("boat-disconnect-confirm")
            .w_full()
            .gap(8.)
            .center_y()
            .flex_wrap()
            .child(
                text::para(th, detail, text::UI)
                    .color(th.ink)
                    .grow(1.)
                    .min_w(200.),
            )
            .child(
                theme::button(th, "boat-disconnect-cancel", th.tr("Cancel"), Tone::Quiet)
                    .on_press(State::cancel_boat_disconnect),
            )
            .child(
                theme::button(
                    th,
                    "boat-disconnect-go",
                    &localized!(th, "Disconnect", "Desconectar"),
                    Tone::Primary,
                )
                .on_press(State::disconnect_boat),
            ),
    )
}

pub(super) fn page(s: &State, th: &Theme, rent: &Rent) -> Vec<El> {
    let p = &rent.provider;
    let n = rent
        .machines
        .iter()
        .filter(|m| m.provider_state != "deleted")
        .count();
    let line = if !p.connected {
        localized!(th, "No account connected", "Ninguna cuenta conectada")
    } else if n == 1 {
        localized!(th, "Connected · 1 machine", "Conectada · 1 equipo")
    } else {
        localized!(th, "Connected · {n} machines", "Conectada · {n} equipos")
    };
    let title = row()
        .key("settings-boat")
        .w_full()
        .center_y()
        .gap(12.)
        .child(
            col()
                .grow(1.)
                .shrink()
                .gap(6.)
                .child(text::line(th, "Boat", brand::PAGE_TITLE).color(th.ink))
                .child(
                    text::para(
                        th,
                        localized!(
                            th,
                            "Rent build machines and run them as satellites.",
                            "Alquila equipos de compilación y úsalos como satélites."
                        ),
                        brand::geist(15., 400., 23.),
                    )
                    .color(th.ink2),
                ),
        )
        .child(
            theme::button(th, "settings-boat-manage", th.tr("Done"), Tone::Quiet)
                .on_press(State::leave_boat_settings),
        );
    let account = row()
        .key("boat-connection")
        .w_full()
        .gap(16.)
        .center_y()
        .flex_wrap()
        .child(
            col()
                .size(92., 92.)
                .center()
                .child(MachineIcon::Vm.node(92.).key("boat-account-art")),
        )
        .child(
            col()
                .grow(1.)
                .min_w(130.)
                .gap(4.)
                .child(text::line(th, "Boat", text::FLEET_HEAD).color(th.ink))
                .child(motion::words(
                    th,
                    text::para(th, &line, brand::geist(14., 400., 21.))
                        .key(format!("boat-connection-line.{line}"))
                        .color(th.ink2),
                )),
        )
        .child(if p.connected {
            account_button(
                th,
                "boat-disconnect",
                &localized!(th, "Disconnect", "Desconectar"),
            )
            .on_press(State::ask_boat_disconnect)
        } else {
            submit(s, th, false)
        });
    let mut out = vec![title, account];
    if s.boat.disconnecting {
        out.push(disconnect(th));
    }
    if p.connected {
        out.push(totals(th, rent));
        out.push(connected(s, th));
    } else {
        out.push(key_field(s, th, false));
        out.push(
            text::para(
                th,
                localized!(
                    th,
                    "Your construct keeps this key in its vault.",
                    "Tu constructo guarda esta clave en su almacén."
                ),
                brand::geist(14., 400., 21.),
            )
            .color(th.ink2),
        );
    }
    if !s.boat.replacing {
        out.extend(failure(s, th));
    }
    if let Some(note) = &s.boat.note {
        out.push(motion::unfold(
            text::para(th, note, text::UI).key("boat-note").color(th.ink),
        ));
    }
    if let Some(warning) = &p.vault {
        out.push(text::para(th, warning, text::UI).key("boat-vault").color(th.ink));
    }
    let label = if s.boat.limits {
        localized!(th, "Hide limits and key scope", "Ocultar límites y permisos")
    } else {
        localized!(th, "Limits and key scope", "Límites y permisos")
    };
    out.push(
        row().key("boat-disclosure").w_full().child(motion::words(
            th,
            row().key(format!("boat-limits-label.{}", s.boat.limits)).child(
                theme::button(th, "boat-limits-toggle", &label, Tone::Quiet)
                    .on_press(|s: &mut State| s.boat.limits = !s.boat.limits),
            ),
        )),
    );
    if s.boat.limits {
        out.push(motion::unfold_late(limits(th, p)));
    }
    out
}
