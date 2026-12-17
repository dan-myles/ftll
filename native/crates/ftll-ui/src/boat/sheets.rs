use ftll_design::theme::brand;
use ftll_protocol::provision::{Provider, Rented};
use rune::{El, Key, KeyEvent, ScrollSpec, col, el, row, text_input};

use super::view::{hours_words, provider_words, shape};
use super::{AddForm, Picker, Sheet, TTL_HOURS, rent, setting_up};
use crate::app::State;
use crate::i18n::Translate;
use crate::machines::dialogs::step;
use crate::theme::parts::{Keys, Lamp, Look, Tone};
use crate::theme::{Theme, icon, motion, parts, text};

fn sheet(th: &Theme, key: &str, title: String) -> El {
    let p = brand::palette(th);
    col()
        .key(key.to_owned())
        .w(526.)
        .gap(21.)
        .padding(4.)
        .role("dialog")
        .label(title.clone())
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.)
                .child(
                    text::para(th, title, text::IMAGE_TITLE)
                        .grow(1.)
                        .shrink()
                        .color(p.foreground),
                )
                .child(
                    parts::icon_button(th, &icon::X, th.tr("Close"))
                        .key("boat-close")
                        .on_press(State::close_boat_sheet),
                ),
        )
}

fn button(th: &Theme, key: &str, words: &str, primary: bool, enabled: bool) -> El {
    let mut b = parts::Button::new(words).large().tone(Tone::Quiet);
    if primary {
        b = b.tone(Tone::Primary).keys(Keys::Return);
    }
    if !enabled {
        b = b.look(Look::Disabled);
    }
    b.build(th).key(key.to_owned())
}

pub(super) fn size_name(size: &str) -> String {
    let mut label = size.to_owned();
    if let Some(first) = label.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    label
}

fn field(th: &Theme, label: String, control: El) -> El {
    col()
        .w_full()
        .gap(8.)
        .child(text::line(th, label, brand::geist(14., 500., 21.)).color(brand::palette(th).foreground))
        .child(control)
}

fn well(th: &Theme, control: El) -> El {
    let p = brand::palette(th);
    control
        .w_full()
        .min_h(44.)
        .px(14.)
        .py(11.)
        .radius(brand::RADIUS_FIELD)
        .fill(p.well)
        .border(1., p.input)
}

fn picker(th: &Theme, which: Picker, label: String, value: String, options: Option<Vec<El>>) -> El {
    let p = brand::palette(th);
    let key = match which {
        Picker::Size => "boat-size",
        Picker::AutoStop => "boat-ttl",
    };
    let choice = well(
        th,
        row()
            .key(key)
            .center_y()
            .gap(12.)
            .hit()
            .role("button")
            .label(value.clone())
            .press_on_return()
            .focusable(true)
            .child(
                text::line(th, value, brand::geist(14., 400., 22.))
                    .grow(1.)
                    .color(p.foreground),
            )
            .child(icon::small(&icon::CHEVRON_DOWN, p.muted_foreground))
            .on_press(move |s: &mut State| s.toggle_boat_picker(which)),
    );
    field(
        th,
        label,
        col()
            .w_full()
            .child(motion::hover(choice, th.hover))
            .children(options.map(|options| {
                motion::unfold(
                    col()
                        .key(format!("{key}-options"))
                        .w_full()
                        .pt(4.)
                        .max_h(126.)
                        .scroll(ScrollSpec { stick_bottom: false })
                        .children(options),
                )
            })),
    )
}

fn auto_stop(th: &Theme, secs: u64) -> String {
    if secs == 3600 {
        localized!(th, "After 1 hour", "Después de 1 hora")
    } else if secs.is_multiple_of(3600) {
        localized!(th, "After {} hours", "Después de {} horas", secs / 3600)
    } else if secs.is_multiple_of(60) {
        localized!(th, "After {}", "Después de {}", hours_words(th, secs))
    } else {
        localized!(th, "After {secs} s", "Después de {secs} s")
    }
}

fn role(th: &Theme, key: &'static str, name: String, on: bool) -> El {
    crate::machines::dialogs::checkbox(th, &format!("boat-role-{key}"), name, on)
        .press_on_return()
        .on_press(move |s: &mut State| s.toggle_boat_role(key))
}

fn add(s: &State, th: &Theme, form: &AddForm, provider: &Provider) -> El {
    let p = brand::palette(th);
    let g = &provider.guard;
    let sizes = (form.picker == Some(Picker::Size)).then(|| {
        g.sizes
            .iter()
            .map(|size| {
                let label = shape(size).map_or_else(
                    || size_name(size),
                    |(cpu, gb)| format!("{} · {cpu} vCPU, {gb} GB", size_name(size)),
                );
                let size = size.clone();
                parts::menu_row(th, &label, size == form.size, false, None)
                    .key(format!("boat-size-{size}"))
                    .focusable(true)
                    .press_on_return()
                    .on_press(move |s: &mut State| s.pick_boat_size(size.clone()))
            })
            .collect()
    });
    let times = (form.picker == Some(Picker::AutoStop)).then(|| {
        let mut secs: Vec<_> = TTL_HOURS
            .iter()
            .map(|h| h * 3600)
            .filter(|secs| *secs <= g.ttl_max_secs)
            .collect();
        secs.extend([g.ttl_default_secs, g.ttl_max_secs]);
        secs.sort_unstable();
        secs.dedup();
        secs.into_iter()
            .map(|secs| {
                parts::menu_row(th, &auto_stop(th, secs), secs == form.ttl_secs, false, None)
                    .key(format!("boat-ttl-{secs}"))
                    .focusable(true)
                    .press_on_return()
                    .on_press(move |s: &mut State| s.pick_boat_ttl(secs))
            })
            .collect()
    });
    let label = localized!(th, "Machine name", "Nombre de la máquina");
    let name = well(
        th,
        text_input(&s.boat.name, th.text(brand::geist(14., 400., 22.)))
            .key("boat-name")
            .label(label.clone())
            .color(p.foreground)
            .single_line()
            .on_edit(|s: &mut State| &mut s.boat.name)
            .on_submit(|s: &mut State, _| s.add_boat_machine()),
    );
    let allowed = provider.connected && !s.boat.adding() && !g.sizes.is_empty();
    let form = col()
        .w_full()
        .gap(21.)
        .max_h(420.)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(field(th, label, name))
        .child(picker(
            th,
            Picker::Size,
            localized!(th, "Size", "Tamaño"),
            size_name(&form.size),
            sizes,
        ))
        .child(picker(
            th,
            Picker::AutoStop,
            localized!(th, "Auto-stop", "Parada automática"),
            auto_stop(th, form.ttl_secs),
            times,
        ))
        .child(
            row()
                .center_y()
                .gap(16.)
                .w_full()
                .flex_wrap()
                .child(role(
                    th,
                    "builds",
                    localized!(th, "Run builds", "Compilar"),
                    form.builds,
                ))
                .child(role(
                    th,
                    "threads",
                    localized!(th, "Run threads", "Ejecutar hilos"),
                    form.threads,
                ))
                .child(role(
                    th,
                    "devices",
                    localized!(th, "Android devices", "Dispositivos Android"),
                    form.devices,
                )),
        );
    sheet(
        th,
        "boat-add",
        localized!(th, "Add a Boat machine", "Añadir una máquina de Boat"),
    )
    .child(form)
    .children(s.boat.error.as_ref().map(|error| {
        text::para(th, error.clone(), text::UI)
            .key("boat-error")
            .color(p.destructive)
    }))
    .child(
        parts::sheet_actions(th)
            .pt(18.)
            .gap(9.)
            .child(
                button(th, "boat-add-cancel", th.tr("Cancel"), false, true).on_press(State::close_boat_sheet),
            )
            .child(
                button(
                    th,
                    "boat-add-go",
                    &localized!(th, "Rent machine", "Alquilar máquina"),
                    true,
                    allowed,
                )
                .on_press(State::add_boat_machine),
            ),
    )
}

fn setup(s: &State, th: &Theme, m: &Rented) -> El {
    let name = &m.name;
    let host = crate::connection::commander(s);
    let running = m.provider_state == "running";
    let installed = running
        && matches!(
            m.health.as_str(),
            "pairing" | "registered" | "healthy" | "degraded"
        );
    let p = brand::palette(th);
    let done = usize::from(running) + usize::from(installed) + usize::from(m.ready);
    let lamp = |i| {
        if i < done {
            Lamp::Live
        } else if i == done {
            Lamp::Signal
        } else {
            Lamp::Offline
        }
    };
    let waiting = localized!(th, "Waiting", "En espera");
    let install = if !setting_up(m) && !installed {
        localized!(th, "Incomplete", "Incompleta")
    } else if installed {
        localized!(th, "Done", "Listo")
    } else if running {
        localized!(th, "Installing", "Instalando")
    } else {
        waiting.clone()
    };
    let join = if !installed {
        waiting
    } else if m.health == "pairing" {
        localized!(th, "Pairing", "Enlazando")
    } else {
        super::view::health_words(th, &m.health)
    };
    let cancelling = m.op.as_deref() == Some("cancel");
    let title = if m.ready {
        localized!(th, "{name} is ready", "{name} está lista")
    } else if !setting_up(m) && !cancelling {
        localized!(th, "Setup ended for {name}", "Terminó la configuración de {name}")
    } else if cancelling {
        localized!(
            th,
            "Cancelling setup for {name}",
            "Cancelando la configuración de {name}"
        )
    } else {
        localized!(th, "Setting up {name}", "Configurando {name}")
    };
    sheet(th, "boat-setup", title)
        .child(
            col()
                .w_full()
                .child(step(
                    th,
                    "boat-create",
                    lamp(0),
                    localized!(th, "Create VM", "Crear máquina virtual"),
                    provider_words(th, &m.provider_state),
                ))
                .child(step(
                    th,
                    "boat-install",
                    lamp(1),
                    localized!(th, "Install FTLL", "Instalar FTLL"),
                    install,
                ))
                .child(step(
                    th,
                    "boat-join",
                    lamp(2),
                    localized!(th, "Join {host}", "Unirse a {host}"),
                    join,
                )),
        )
        .child(
            row()
                .key("boat-progress")
                .role("progressbar")
                .label(localized!(
                    th,
                    "{done} of 3 steps complete",
                    "{done} de 3 pasos completos"
                ))
                .w_full()
                .gap(3.)
                .children((0..40).map(|i| {
                    el().grow(1.)
                        .h(12.)
                        .fill(if i < 40 * done / 3 { p.live } else { p.input })
                })),
        )
        .children(
            m.error
                .as_ref()
                .map(|e| parts::failure(th, e.lines().next().unwrap_or_default().to_owned())),
        )
        .child(
            parts::sheet_actions(th)
                .pt(18.)
                .gap(9.)
                .children(s.can_cancel_setup(&m.id).then(|| {
                    button(th, "boat-setup-cancel", th.tr("Cancel"), false, true)
                        .on_press(|s: &mut State| s.confirm_setup_cancel(true))
                }))
                .child(button(th, "boat-hide", th.tr("Hide"), true, true).on_press(State::close_boat_sheet)),
        )
}

fn confirm(th: &Theme, m: &Rented) -> El {
    let name = &m.name;
    sheet(
        th,
        "boat-cancel-confirm",
        localized!(
            th,
            "Cancel setup for {name}?",
            "¿Cancelar la configuración de {name}?"
        ),
    )
    .child(
        text::para(
            th,
            localized!(
                th,
                "Boat will delete this VM and its disk. This can't be undone.",
                "Boat eliminará esta máquina y su disco. No se puede deshacer."
            ),
            brand::BODY.lh(23.),
        )
        .color(th.ink),
    )
    .child(
        parts::sheet_actions(th)
            .pt(18.)
            .gap(9.)
            .child(
                button(
                    th,
                    "boat-keep",
                    &localized!(th, "Keep setting up", "Continuar la configuración"),
                    false,
                    true,
                )
                .on_press(|s: &mut State| s.confirm_setup_cancel(false)),
            )
            .child(
                button(
                    th,
                    "boat-cancel-go",
                    &localized!(th, "Cancel setup", "Cancelar configuración"),
                    true,
                    true,
                )
                .on_press(State::cancel_boat_setup),
            ),
    )
}

fn delete_stopped(th: &Theme, m: &Rented) -> El {
    let name = &m.name;
    let id = &m.id;
    let body = localized!(
        th,
        "This removes the stopped VM and its local files. The other Boat machines will keep running. This can't be undone.",
        "Se eliminarán la máquina virtual detenida y sus archivos locales. Las demás máquinas de Boat seguirán funcionando. No se puede deshacer."
    );
    sheet(
        th,
        "boat-delete-confirm",
        localized!(th, "Delete {name}?", "¿Eliminar {name}?"),
    )
    .child(
        text::para(th, body, brand::geist(15., 400., 23.))
            .key(format!("boat-confirm-{id}"))
            .color(brand::palette(th).foreground),
    )
    .child(
        parts::sheet_actions(th)
            .pt(18.)
            .gap(9.)
            .child(
                button(th, &format!("boat-cancel-{id}"), th.tr("Cancel"), false, true)
                    .on_press(State::close_boat_sheet),
            )
            .child(
                button(
                    th,
                    &format!("boat-do-{id}"),
                    &localized!(th, "Delete machine", "Eliminar máquina"),
                    true,
                    true,
                )
                .on_press(State::delete_stopped),
            ),
    )
}

pub(crate) fn view(s: &State, th: &Theme) -> Option<El> {
    let state = s.boat.sheet.as_ref()?;
    if let Some(r) = rent(s) {
        match state {
            Sheet::DeleteStopped(id) => {
                if let Some(m) = super::stopped(r, id) {
                    return Some(delete_stopped(th, m));
                }
            }
            Sheet::Add(form) => return Some(add(s, th, form, &r.provider)),
            Sheet::Setup { id, confirm: asking } => {
                if let Some(m) = r.machines.iter().find(|m| &m.id == id) {
                    if *asking && s.can_cancel_setup(id) {
                        return Some(confirm(th, m));
                    }
                    return Some(setup(s, th, m));
                }
            }
        }
    }
    Some(
        sheet(
            th,
            "boat-waiting",
            localized!(
                th,
                "Waiting for machine status",
                "Esperando el estado de la máquina"
            ),
        )
        .child(
            parts::sheet_actions(th)
                .child(button(th, "boat-hide", th.tr("Hide"), true, true).on_press(State::close_boat_sheet)),
        ),
    )
}

pub(crate) fn on_key(s: &mut State, key: &KeyEvent) -> bool {
    let Some(sheet) = &s.boat.sheet else {
        return false;
    };
    match (&key.key, sheet) {
        (Key::Escape, _) => s.dismiss_boat_sheet(),
        (Key::Enter, Sheet::DeleteStopped(_)) => s.delete_stopped(),
        (Key::Enter, Sheet::Add(form)) if form.picker.is_none() => s.add_boat_machine(),
        (Key::Enter, Sheet::Setup { confirm: true, .. }) => s.cancel_boat_setup(),
        (Key::Enter, Sheet::Setup { .. }) => s.close_boat_sheet(),
        _ => return false,
    }
    true
}
