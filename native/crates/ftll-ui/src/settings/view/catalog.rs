use super::preferences::section;
use super::{
    action_row, add_provider, card, context_picker, control, current, custom_models, failure, picker,
    place_name, preference, provider_row, setting_row, source,
};
use crate::app::State;
use crate::i18n::Translate;
use crate::settings::{providers as prov, tools};
use crate::theme::font;
use crate::theme::{
    self, Theme, glass, parts,
    parts::{Look, Tone},
    space, text,
};
use ftll_design::theme::brand;
use ftll_protocol::config::{Catalogued, Transport};
use ftll_protocol::settings::{self, Level, Page};
use rune::{El, col, el, row};

fn scope(s: &State, th: &Theme, title: &str, about: &str) -> El {
    let here = if s.settings.context == Level::Global {
        th.tr("Everywhere").to_owned()
    } else {
        place_name(s, &s.settings.context)
    };
    let action = picker(th, "catalog-scope", &here)
        .on_press(|s: &mut State| s.settings.toggle_preference("catalog-scope"));
    col()
        .w_full()
        .child(preference(th, title, about, action))
        .children(
            (s.settings.preference == Some("catalog-scope"))
                .then(|| theme::motion::unfold(context_picker(s, th))),
        )
}

fn text_model(s: &State, th: &Theme) -> El {
    let def = settings::def("models.text").expect("text model");
    let value = current(s, def);
    let model = value
        .as_str()
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| th.tr("Automatic"));
    let action = picker(th, "providers-text", model)
        .on_press(|s: &mut State| s.settings.toggle_preference("models.text"));
    col()
        .w_full()
        .key("setting-models.text")
        .child(preference(
            th,
            th.tr("Text model"),
            &localized!(th, "Used for short text tasks.", "Para tareas de texto breves."),
            action,
        ))
        .children((s.settings.preference == Some(def.key)).then(|| {
            let (field, hints) = control(s, th, def);
            theme::motion::unfold(
                col()
                    .w_full()
                    .gap(10.)
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .flex_wrap()
                            .gap(10.)
                            .child(field)
                            .child(source(s, th, def)),
                    )
                    .children(hints),
            )
        }))
}

pub(super) fn providers(s: &State, th: &Theme) -> Vec<El> {
    let p = &s.settings.providers;
    let mut out = Vec::new();
    let machine = p
        .catalog
        .as_ref()
        .map(|c| crate::machines::name_of(s, &c.machine))
        .or_else(|| prov::machine(s).map(|m| crate::machines::name_of(s, &m)))
        .unwrap_or_else(|| th.tr("this machine").into());
    let harness = match (&p.catalog, &p.loading) {
        (Some(catalog), _) => {
            let server = match &catalog.server {
                ftll_protocol::provider::Server::Managed => th.tr("run by FTLL").to_owned(),
                ftll_protocol::provider::Server::External { url } => localized!(th, "at {url}", "en {url}"),
            };
            localized!(
                th,
                "{} on {machine}, {server}.",
                "{} en {machine}, {server}.",
                catalog.harness
            )
        }
        (None, Some(_)) => localized!(
            th,
            "Asking OpenCode on {machine}…",
            "Consultando a OpenCode en {machine}…"
        ),
        (None, None) => localized!(
            th,
            "OpenCode on {machine} hasn't answered.",
            "OpenCode no ha respondido en {machine}."
        ),
    };

    let project = matches!(s.settings.context, Level::Project { .. });
    let about = if project {
        localized!(
            th,
            "Switches apply to this project. Choose a machine or Everywhere to set models.",
            "Los interruptores se aplican al proyecto. Elige un equipo o Todos para configurar modelos."
        )
    } else if s.settings.context == Level::Global {
        localized!(
            th,
            "Showing models on {machine}. Changes apply everywhere.",
            "Modelos de {machine}. Los cambios se aplican en todas partes."
        )
    } else {
        localized!(
            th,
            "Available models depend on this machine.",
            "Los modelos disponibles dependen de este equipo."
        )
    };
    out.push(
        col()
            .w_full()
            .child(scope(
                s,
                th,
                if project {
                    th.tr("Project")
                } else {
                    th.tr("Machine")
                },
                &about,
            ))
            .children((!project).then(|| text_model(s, th))),
    );
    if let Some(error) = &p.error {
        out.push(failure(th, "providers-error", error));
    }
    let off = prov::disabled(s);
    if let Some(catalog) = &p.catalog {
        let ready: Vec<_> = catalog
            .providers
            .iter()
            .filter(|p| p.ready || !p.accounts.is_empty() || off.contains(&p.id))
            .collect();
        out.push(
            section(
                th,
                &localized!(th, "Model providers", "Proveedores de modelos"),
                if ready.is_empty() {
                    vec![action_row(
                        th,
                        th.tr("No provider yet"),
                        th.tr("Add an account for one below. OpenCode's own free models need no account."),
                        el(),
                    )]
                } else {
                    ready.into_iter().map(|p| provider_row(s, th, p, &off)).collect()
                },
            )
            .key("setting-providers.disabled"),
        );
    }
    if !project {
        out.push(col().w_full().children(custom_models(s, th)));
    }
    if let Some(catalog) = &p.catalog {
        out.push(add_provider(s, th, catalog));
    }
    out.push(card(
        th,
        "OpenCode",
        vec![action_row(
            th,
            th.tr("Agent harness"),
            &harness,
            parts::Button::new(th.tr("Refresh"))
                .tone(Tone::Secondary)
                .look(if p.loading.is_some() {
                    Look::Busy
                } else {
                    Look::Rest
                })
                .build(th)
                .key("providers-refresh")
                .on_press(State::list_providers),
        )],
    ));
    if !project {
        out.push(card(
            th,
            th.tr("OpenCode server"),
            settings::on_page(Page::Providers)
                .filter(|def| def.section == "OpenCode")
                .map(|def| setting_row(s, th, def))
                .collect(),
        ));
    }
    out
}

pub(super) fn servers(s: &State, th: &Theme) -> Vec<El> {
    let t = &s.settings.tools;
    let here = place_name(s, &s.settings.context);
    let mut out = vec![
        row()
            .w_full()
            .gap(12.)
            .center_y()
            .flex_wrap()
            .child(
                col()
                    .min_w(200.)
                    .grow(1.)
                    .gap(6.)
                    .child(text::line(th, th.tr("Tools"), brand::PAGE_TITLE).color(th.ink))
                    .child(
                        text::para(
                            th,
                            localized!(
                                th,
                                "MCP servers shared by your construct.",
                                "Servidores MCP compartidos por tu constructo."
                            ),
                            brand::geist(15., 400., 23.),
                        )
                        .color(th.ink2),
                    ),
            )
            .child(
                theme::button(
                    th,
                    "tool-add",
                    &localized!(th, "Add server", "Añadir servidor"),
                    Tone::Primary,
                )
                .on_press(State::add_tool),
            ),
        scope(
            s,
            th,
            &localized!(th, "Assign servers for", "Asignar servidores a"),
            &localized!(
                th,
                "Each switch changes only this assignment.",
                "Cada interruptor cambia solo esta asignación."
            ),
        ),
    ];
    if let Some(error) = &t.error {
        out.push(failure(th, "tools-error", error));
    }
    let rows: Vec<El> = match &t.servers {
        None => vec![action_row(
            th,
            th.tr("Asking the construct"),
            th.tr("The catalog shows once it answers."),
            el(),
        )],
        Some(servers) if servers.is_empty() => vec![action_row(
            th,
            th.tr("No servers yet"),
            th.tr("Add one with the command that runs it or its address."),
            el(),
        )],
        Some(servers) => servers.iter().map(|entry| server(s, th, entry, &here)).collect(),
    };
    out.push(col().w_full().children(rows));
    out
}

fn server(s: &State, th: &Theme, entry: &Catalogued, here: &str) -> El {
    let t = &s.settings.tools;
    let name = &entry.server.name;
    let busy = t.busy.contains(name);
    let assigned = s.tool_assigned_here(name);
    let open = t.managing.as_ref() == Some(name);
    let levels = t.assignments.get(name).map(Vec::as_slice).unwrap_or_default();
    let kind = match &entry.server.transport {
        Transport::Local { .. } => th.tr("Local server"),
        Transport::Remote { .. } => "HTTP",
        Transport::Executor => "Executor",
    };
    let mut facts = format!("{kind} · {}", tools::where_assigned(s, levels));
    if entry.server.disabled {
        facts.push_str(" · ");
        facts.push_str(th.tr("Turned off"));
    }
    if t.exposed.contains_key(name) {
        facts.push_str(" · ");
        facts.push_str(th.tr("In Executor"));
    }
    let lamp = match t.tested.get(name) {
        Some(Err(error)) => {
            facts.push_str(&localized!(
                th,
                " · Test failed: {error}",
                " · Falló la prueba: {error}"
            ));
            parts::Lamp::Signal
        }
        tested => {
            if let Some(Ok(n)) = tested {
                facts.push_str(&localized!(th, " · {n} tools", " · {n} herramientas"));
            }
            if !levels.is_empty() && !entry.server.disabled {
                parts::Lamp::Live
            } else {
                parts::Lamp::Offline
            }
        }
    };

    let manage = name.clone();
    let toggle = name.clone();
    let label = if open { th.tr("Done") } else { th.tr("Manage") };
    let controls = row()
        .gap(10.)
        .center_y()
        .child(
            theme::button(th, &format!("tool-manage-{name}"), label, Tone::Secondary)
                .on_press(move |s: &mut State| s.settings.tools.managing = (!open).then(|| manage.clone())),
        )
        .child(
            parts::switch(th, &format!("tool-assign-{name}"), assigned)
                .label(localized!(
                    th,
                    "Assign {name} for {here}",
                    "Asignar {name} a {here}"
                ))
                .checked(assigned)
                .disabled(busy)
                .on_press(move |s: &mut State| s.assign_tool(&toggle, !assigned)),
        );
    let details = col()
        .min_w(150.)
        .grow(1.)
        .gap(3.)
        .child(
            text::para(th, name, brand::geist(15., 500., 23.))
                .color(th.ink)
                .wrap_anywhere(),
        )
        .child(
            text::para(th, facts, font::UI)
                .color(th.ink2)
                .key(format!("tool-facts-{name}"))
                .wrap_anywhere(),
        );
    col()
        .key(format!("tool-{name}"))
        .w_full()
        .border_sides(glass::TOP, th.line)
        .child(
            row()
                .w_full()
                .min_h(80.)
                .py(10.)
                .gap(13.)
                .center_y()
                .flex_wrap()
                .child(parts::lamp(th, lamp, 7.))
                .child(details)
                .child(controls),
        )
        .children(open.then(|| theme::motion::unfold(actions(s, th, entry))))
}

fn actions(s: &State, th: &Theme, entry: &Catalogued) -> El {
    let name = &entry.server.name;
    let executor = matches!(entry.server.transport, Transport::Executor);
    let can_add = !executor && !s.settings.tools.exposed.contains_key(name);
    let action = |key: &str, label: &str, run: fn(&mut State, &str)| {
        let target = name.clone();
        theme::button(th, &format!("tool-{key}-{name}"), label, Tone::Quiet)
            .on_press(move |s: &mut State| run(s, &target))
    };
    let buttons = row()
        .gap(space::X1)
        .center_y()
        .flex_wrap()
        .child(action("test", th.tr("Test"), State::test_tool))
        .children(can_add.then(|| action("executor", th.tr("Add to Executor"), State::tool_to_executor)))
        .child(action("edit", th.tr("Edit"), State::edit_tool).disabled(executor))
        .child(action("remove", th.tr("Remove"), State::remove_tool))
        .disabled(s.settings.tools.busy.contains(name));
    let about = localized!(
        th,
        "Executor keeps tools and their keys on your construct. Add a server to Executor to sign in there.",
        "Executor guarda las herramientas y sus claves en tu constructo. Añade un servidor a Executor para iniciar sesión allí."
    );
    col()
        .w_full()
        .gap(10.)
        .pb(16.)
        .child(
            text::para(th, tools::target(&entry.server), text::CODE)
                .color(th.ink2)
                .wrap_anywhere(),
        )
        .child(buttons)
        .child(text::para(th, about, text::UI).color(th.ink3))
}
