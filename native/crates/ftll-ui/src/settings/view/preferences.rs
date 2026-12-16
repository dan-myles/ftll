use super::{context_picker, control, current, picker, source, unit_for};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{self, Status, Theme, glass, motion, parts, parts::Tone, text};
use ftll_design::theme::brand;
use ftll_protocol::settings::{self, Control, Def, Level, Page, Scope};
use rune::{El, col, row};
use serde_json::Value;

pub(crate) fn preference(th: &Theme, title: &str, detail: &str, action: El) -> El {
    preference_row(th, title, detail, action, None)
}

pub(super) fn preference_row(th: &Theme, title: &str, detail: &str, action: El, glyph: Option<El>) -> El {
    row()
        .w_full()
        .min_h(if glyph.is_some() { 68. } else { 70. })
        .py(10.)
        .gap(13.)
        .center_y()
        .flex_wrap()
        .border_sides(glass::TOP, th.line)
        .children(glyph)
        .child(
            col()
                .min_w(170.)
                .grow(1.)
                .gap(3.)
                .child(
                    text::para(th, title, brand::geist(15., 500., 23.))
                        .color(th.ink)
                        .wrap_anywhere(),
                )
                .children((!detail.is_empty()).then(|| {
                    text::para(th, detail, brand::geist(13., 400., 20.))
                        .color(th.ink2)
                        .wrap_anywhere()
                })),
        )
        .child(action)
}

pub(super) fn section(th: &Theme, title: &str, rows: impl IntoIterator<Item = El>) -> El {
    col()
        .w_full()
        .gap(13.)
        .child(text::line(th, title, brand::SECTION).color(th.ink))
        .child(col().w_full().children(rows))
}

pub(super) fn options(content: El) -> El {
    motion::unfold(row().w_full().justify_end().pb(12.).child(content))
}

pub(super) fn choice(s: &State, th: &Theme, def: &'static Def, about: &str) -> El {
    let Control::Choice(choices) = def.control else {
        unreachable!()
    };
    let selected = current(s, def);
    let on = choices
        .iter()
        .position(|c| Some(c.value) == selected.as_str())
        .unwrap_or(0);
    let key = def.key;
    let label = |at: usize| {
        if key == "appearance.texture" && choices[at].value == "quiet" {
            localized!(th, "Subtle", "Sutil")
        } else {
            th.tr(choices[at].label).to_owned()
        }
    };
    let action = picker(th, &format!("choose-{key}"), &label(on))
        .on_press(move |s: &mut State| s.settings.toggle_preference(key));
    col()
        .w_full()
        .child(preference(th, th.tr(def.title), about, action).key(format!("setting-{key}")))
        .children((s.settings.preference == Some(key)).then(|| {
            options(
                row()
                    .flex_wrap()
                    .gap(5.)
                    .justify_end()
                    .children(choices.iter().enumerate().map(|(at, c)| {
                        theme::button(
                            th,
                            &format!("choice-{key}-{}", c.label),
                            &label(at),
                            if at == on { Tone::Secondary } else { Tone::Quiet },
                        )
                        .on_press(move |s: &mut State| {
                            s.set_setting(key, Some(Value::from(c.value)));
                            s.settings.preference = None;
                        })
                    })),
            )
        }))
}

pub(super) fn general(s: &State, th: &Theme) -> Vec<El> {
    use crate::connection::{self, Phase};
    let home = connection::commander(s);
    let (status, mut detail) = connection::lamp_line(s, th);
    if matches!(connection::phase(s), Phase::Connected | Phase::Back)
        && let Some(link) = &s.store.link
        && let Some(route) = link.route
    {
        let route = connection::route_word(th, route);
        detail = localized!(th, "Connected over {route}", "Conectado por {route}");
        if let Some(ms) = link.rtt_ms {
            detail.push_str(&format!(" · {ms} ms"));
        }
    }
    let link = row()
        .w_full()
        .gap(16.)
        .center_y()
        .flex_wrap()
        .child(brand::construct(th, 60.))
        .child(
            col()
                .min_w(140.)
                .grow(1.)
                .gap(4.)
                .child(
                    text::para(th, &home, brand::geist(29., 480., 43.))
                        .color(th.ink)
                        .wrap_anywhere(),
                )
                .child(text::para(th, detail, brand::geist(14., 400., 21.)).color(th.ink2)),
        )
        .child(
            theme::button(
                th,
                "settings-connect",
                &localized!(th, "Change connection", "Cambiar conexión"),
                Tone::Secondary,
            )
            .on_press(State::open_connect),
        );
    let language = if th.language == theme::Language::Spanish {
        "Español"
    } else {
        "English"
    };
    let language_row = preference(
        th,
        th.tr("Language"),
        &localized!(th, "Interface language", "Idioma de la interfaz"),
        picker(th, "choose-language", language)
            .on_press(|s: &mut State| s.settings.toggle_preference("interface-language")),
    )
    .key("setting-interface-language");
    let languages = col().w_full().child(language_row).children(
        (s.settings.preference == Some("interface-language")).then(|| {
            options(parts::segmented_on(
                th,
                "interface-language",
                &["English", "Español"],
                usize::from(th.language == theme::Language::Spanish),
                |s: &mut State, at| {
                    s.settings.preference = None;
                    s.set_language(if at == 1 {
                        theme::Language::Spanish
                    } else {
                        theme::Language::English
                    });
                },
            ))
        }),
    );
    let editor = settings::def("editor.default").expect("device editor preference");
    let editor_row = choice(
        s,
        th,
        editor,
        &localized!(
            th,
            "Use this editor when it’s available.",
            "Usa este editor cuando esté disponible."
        ),
    );
    let label = |word: &str| text::line(th, word, brand::mono(12., 400., 18.)).color(th.ink2);
    let synced = match status {
        Status::Online if s.settings.commander.is_some() => {
            (parts::Lamp::Live, localized!(th, "Synced", "Sincronizado"))
        }
        Status::Offline => (parts::Lamp::Offline, th.tr("Offline").to_owned()),
        _ => (parts::Lamp::Signal, th.tr("Waiting for the construct").to_owned()),
    };
    let stores = section(
        th,
        th.tr("Where settings live"),
        [
            preference(
                th,
                &localized!(th, "This device", "Este dispositivo"),
                &localized!(
                    th,
                    "Appearance, shortcuts and editor preferences.",
                    "Apariencia, atajos y preferencias del editor."
                ),
                label(th.tr("Local")),
            ),
            preference(
                th,
                th.tr("Construct"),
                &localized!(
                    th,
                    "Projects, accounts and the fleet.",
                    "Proyectos, cuentas y flota."
                ),
                row()
                    .gap(8.)
                    .center_y()
                    .child(parts::lamp(th, synced.0, 7.))
                    .child(label(&synced.1)),
            ),
        ],
    );
    let about = row()
        .key("settings-about")
        .role("group")
        .label(th.tr("About FTLL"))
        .w_full()
        .border_sides(glass::TOP, th.line)
        .py(16.)
        .gap(12.)
        .center_y()
        .flex_wrap()
        .child(
            text::line(th, "FTLL", brand::SECTION)
                .key("about-name")
                .color(th.ink),
        )
        .child(
            label(&localized!(
                th,
                "Version {}",
                "Versión {}",
                env!("CARGO_PKG_VERSION")
            ))
            .grow(1.),
        )
        .child(
            theme::button(th, "settings-setup-again", th.tr("Set up again"), Tone::Quiet)
                .on_press(|s: &mut State| s.onboarding_again()),
        );
    vec![
        link,
        section(th, th.tr("This Mac"), [languages, editor_row]),
        stores,
        about,
    ]
}

pub(super) fn chat(s: &State, th: &Theme) -> Vec<El> {
    let def = settings::def("models.default").expect("chat model");
    let controls = |level: Level, key: String, title: &str, about: &str| {
        let selected = s.settings.context == level && s.settings.preference == Some(def.key);
        let configured = s
            .settings
            .commander
            .as_ref()
            .and_then(|values| values.get(def.key, &level))
            .and_then(Value::as_str);
        let label = match configured {
            Some(model) => model,
            None if s.settings.commander.is_none() => th.tr("Waiting for the construct"),
            None if level == Level::Global => th.tr("Automatic"),
            None => th.tr("Automatic"),
        };
        let global = level == Level::Global;
        let pick = picker(th, &key, label)
            .label(format!("{title} · {label}"))
            .on_press_tx(move |s: &mut State, tx: &mut rune::Tx| {
                s.settings.preference = (!selected).then_some(def.key);
                if !selected {
                    s.settings_context(level.clone());
                    s.list_providers();
                    tx.scroll_into_view("chat-model-options");
                }
            });
        let mut line = preference(th, title, about, pick);
        if global {
            line = line.key("setting-models.default");
        }
        col().w_full().child(line).children(selected.then(|| {
            let (model, suggestions) = control(s, th, def);
            motion::unfold(
                col()
                    .key("chat-model-options")
                    .w_full()
                    .gap(10.)
                    .pb(12.)
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .flex_wrap()
                            .gap(12.)
                            .child(source(s, th, def).grow(1.))
                            .child(model),
                    )
                    .children(suggestions),
            )
        }))
    };
    let mut out = vec![section(
        th,
        th.tr("New threads"),
        [controls(
            Level::Global,
            "context-everywhere".into(),
            th.tr(def.title),
            &localized!(
                th,
                "Let the agent choose when no model is set.",
                "Si no hay modelo, deja que el agente elija."
            ),
        )],
    )];
    if !s.store.shell.projects.is_empty() {
        let projects = s.store.shell.projects.iter().map(|p| {
            let level = Level::Project {
                project: p.id.clone(),
            };
            let explicit = s
                .settings
                .commander
                .as_ref()
                .is_some_and(|v| v.get(def.key, &level).is_some());
            let about = if explicit {
                localized!(th, "New threads only", "Solo hilos nuevos")
            } else {
                localized!(
                    th,
                    "Uses the machine or fleet default.",
                    "Usa el valor del equipo o de la flota."
                )
            };
            controls(level, format!("context-project-{}", p.id), &p.name, &about)
        });
        out.push(section(
            th,
            &localized!(th, "Project overrides", "Ajustes por proyecto"),
            projects,
        ));
    }
    if let Some(fleet) = crate::machines::fleet(s)
        && !fleet.machines.is_empty()
    {
        out.push(section(
            th,
            &localized!(th, "Machine overrides", "Ajustes por equipo"),
            fleet.machines.iter().map(|m| {
                controls(
                    Level::Machine {
                        machine: m.machine.id.clone(),
                    },
                    format!("context-machine-{}", m.machine.id),
                    m.machine.display_name(),
                    &localized!(
                        th,
                        "Used unless the project chooses a model.",
                        "Se usa si el proyecto no elige un modelo."
                    ),
                )
            }),
        ));
    }
    out
}

pub(super) fn threads(s: &State, th: &Theme) -> Vec<El> {
    let item = |def: &'static Def| {
        let about = match def.key {
            "threads.group" if crate::settings::device_str(s, def.key) == "project" => localized!(
                th,
                "Keep each repo together.",
                "Agrupa los hilos por repositorio."
            ),
            "threads.working" => localized!(
                th,
                "Show running threads at the top when grouped by project.",
                "Muestra los hilos activos arriba al agrupar por proyecto."
            ),
            "threads.idle_compact_minutes" => localized!(
                th,
                "Keep a summary for the next turn. Uses tokens. Set to 0 to turn off.",
                "Guarda un resumen para el siguiente turno. Consume tokens. Usa 0 para desactivarlo."
            ),
            "threads.settle_days" => localized!(
                th,
                "Move inactive work to Settled. Set to 0 to turn off.",
                "Mueve el trabajo inactivo a Archivados. Usa 0 para desactivarlo."
            ),
            "threads.settle_on_merge" => localized!(
                th,
                "Keep the thread available in Settled.",
                "El hilo seguirá disponible en Archivados."
            ),
            _ => th.tr(def.about).to_owned(),
        };
        let level = crate::settings::level_for(s, def);
        let key = def.key;
        let row = match def.control {
            Control::Choice(_) => return choice(s, th, def, &about),
            Control::Number { unit, .. } => {
                let n = current(s, def).as_i64().unwrap_or_default();
                let unit = if unit == "min" { "minutes" } else { unit };
                let value = format!("{n} {}", th.tr(unit_for(unit, n)));
                let button = picker(th, &format!("choose-{key}"), &value)
                    .on_press(move |s: &mut State| s.settings.toggle_preference(key));
                col()
                    .w_full()
                    .child(preference(th, th.tr(def.title), &about, button).key(format!("setting-{key}")))
                    .children((s.settings.preference == Some(key)).then(|| options(control(s, th, def).0)))
            }
            _ => {
                preference(th, th.tr(def.title), &about, control(s, th, def).0).key(format!("setting-{key}"))
            }
        };
        if def.scope == Scope::Commander
            && (crate::settings::saving(s, def.key, &level)
                || crate::settings::resolved(s, def.key).is_none_or(|r| r.from.is_some())
                || level != Level::Global)
        {
            col().w_full().child(row).child(source(s, th, def))
        } else {
            row
        }
    };
    let rows = |scope| {
        settings::on_page(Page::Threads)
            .filter(move |def| def.scope == scope)
            .map(item)
    };
    vec![
        section(th, th.tr("Sidebar"), rows(Scope::Device)),
        section(
            th,
            &localized!(th, "Inactive work", "Trabajo inactivo"),
            rows(Scope::Commander),
        ),
        context_picker(s, th),
    ]
}

pub(super) fn appearance(s: &State, th: &Theme) -> Vec<El> {
    let rows = settings::on_page(Page::Appearance).map(|def| {
        let about = match def.key {
            "appearance.theme" => localized!(
                th,
                "Follow the system or choose a theme.",
                "Sigue el sistema o elige un tema."
            ),
            "appearance.motion" => localized!(
                th,
                "Spring transitions and dither reveals.",
                "Transiciones elásticas y apariciones con tramado."
            ),
            "appearance.texture" => localized!(th, "Dither intensity.", "Intensidad del tramado."),
            "appearance.text_size" => localized!(
                th,
                "Interface and transcript text.",
                "Texto de la interfaz y la conversación."
            ),
            "appearance.spellcheck" => localized!(
                th,
                "Underline misspelled words in the composer.",
                "Subraya las faltas de ortografía al escribir."
            ),
            _ => th.tr(def.about).to_owned(),
        };
        match def.control {
            Control::Choice(_) => choice(s, th, def, &about),
            Control::Backdrop => backdrop(s, th, def),
            _ => preference(th, th.tr(def.title), &about, control(s, th, def).0)
                .key(format!("setting-{}", def.key)),
        }
    });
    vec![col().w_full().children(rows), preview(s, th)]
}

fn backdrop(s: &State, th: &Theme, def: &'static Def) -> El {
    let on = !s.keys.remembered.hide_connection_activity;
    let switch = parts::switch(th, "toggle-connection-activity", on)
        .label(th.tr(def.title))
        .checked(on)
        .on_press(|s: &mut State| {
            s.keys.remembered.hide_connection_activity = !s.keys.remembered.hide_connection_activity;
            s.save_remembered();
        });
    let pictures = theme::button(
        th,
        "choose-appearance.backdrop",
        &localized!(th, "Picture", "Imagen"),
        Tone::Quiet,
    )
    .on_press(|s: &mut State| s.settings.toggle_preference("appearance.backdrop"));
    let actions = row().gap(12.).center_y().child(pictures).child(switch);
    col()
        .key("setting-appearance.backdrop")
        .w_full()
        .child(preference(
            th,
            th.tr(def.title),
            &localized!(
                th,
                "Show connection activity behind the heading.",
                "Muestra la actividad de la conexión detrás del encabezado."
            ),
            actions,
        ))
        .children((s.settings.preference == Some(def.key)).then(|| motion::unfold(super::backdrops(s, th))))
}

fn preview(s: &State, th: &Theme) -> El {
    let title = s
        .current_thread()
        .map(|t| t.title.trim())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| th.tr("New thread"));
    let (status, mut detail) = crate::connection::lamp_line(s, th);
    let lamp = match status {
        Status::Online => {
            detail = crate::connection::commander(s);
            if let Some(ms) = s.store.link.as_ref().and_then(|link| link.rtt_ms) {
                detail.push_str(&format!(" · {ms} ms"));
            }
            parts::Lamp::Live
        }
        Status::Offline => parts::Lamp::Offline,
        _ => parts::Lamp::Off,
    };
    let link = row()
        .center_y()
        .gap(10.)
        .shrink()
        .min_w(0.)
        .child(
            text::clipped(th, &detail, brand::mono(12., 400., 18.))
                .key("appearance-preview-link")
                .shrink()
                .color(th.ink2)
                .help(detail),
        )
        .child(parts::lamp(th, lamp, 7.));
    preference_row(
        th,
        th.tr("Preview"),
        title,
        link,
        Some(rune::icon(&theme::icon::GIT_BRANCH, 16.).color(th.ink2)),
    )
    .key("appearance-preview")
    .min_h(70.)
}
