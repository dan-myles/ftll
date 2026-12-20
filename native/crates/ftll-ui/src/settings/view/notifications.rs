use super::preferences::{choice, options, preference};
use super::{card, control, current, picker, setting_row, source, unit_for};
use crate::app::State;
use crate::i18n::Translate;
use crate::settings::{resolved, saving};
use crate::theme::font;
use crate::theme::{self, Theme, motion, parts::Tone, text};
use ftll_design::theme::brand;
use ftll_protocol::settings::{self, Control, Def, Level, Page};
use rune::{El, col, row};

fn minutes(th: &Theme, n: i64) -> String {
    match n {
        60 => th.tr("1 hour").to_owned(),
        n if n > 0 && n % 60 == 0 => localized!(th, "{} hours", "{} horas", n / 60),
        _ => format!("{n} {}", th.tr(unit_for("minutes", n))),
    }
}

fn editor(s: &State, th: &Theme, def: &'static Def) -> El {
    let key = def.key;
    let action = control(s, th, def).0;
    let Control::Number { min, max, .. } = def.control else {
        return options(
            row()
                .flex_wrap()
                .center_y()
                .gap(12.)
                .child(text::para(th, th.tr(def.about), brand::geist(13., 400., 20.)).color(th.ink2))
                .child(action),
        );
    };
    let presets = [0, 5, 15, 30, 60, 120, 240]
        .into_iter()
        .filter(|n| (min..=max).contains(n))
        .map(|n| {
            theme::button(th, &format!("minutes-{key}-{n}"), &minutes(th, n), Tone::Quiet).on_press(
                move |s: &mut State| {
                    s.set_setting(key, Some(n.into()));
                    s.settings.preference = None;
                },
            )
        });
    options(
        row()
            .flex_wrap()
            .gap(5.)
            .center_y()
            .justify_end()
            .children(presets)
            .child(action),
    )
}

fn time(s: &State, th: &Theme, def: &'static Def) -> El {
    let value = current(s, def);
    let raw = value.as_str().unwrap_or_default();
    let label = match raw.parse::<jiff::civil::Time>() {
        Ok(time) if th.language != theme::Language::Spanish => time.strftime("%-I:%M %p").to_string(),
        _ => raw.to_owned(),
    };
    let key = def.key;
    motion::hover(
        row()
            .key(format!("choose-{key}"))
            .role("button")
            .label(format!("{} {label}", th.tr(def.title)))
            .focusable(true)
            .hit()
            .press_on_return()
            .px(8.)
            .py(3.)
            .radius(theme::radius::EXCERPT)
            .border(1., brand::palette(th).input)
            .child(text::line(th, label, font::META).color(th.ink)),
        th.hover,
    )
    .on_press(move |s: &mut State| s.settings.toggle_preference(key))
}

fn reading(s: &State, th: &Theme, def: &'static Def) -> Option<El> {
    (saving(s, def.key, &Level::Global) || resolved(s, def.key).is_none_or(|r| r.from.is_some()))
        .then(|| source(s, th, def))
}

fn policy(s: &State, th: &Theme, def: &'static Def) -> El {
    let key = def.key;
    let selected = current(s, def);
    let detail = match key {
        "attention.mode" => match selected.as_str() {
            Some("quiet") => localized!(
                th,
                "Quiet only lets urgent updates through.",
                "Silencioso solo permite avisos urgentes."
            ),
            Some("active") => localized!(
                th,
                "Active includes every swarm update.",
                "Activo incluye cada aviso del enjambre."
            ),
            _ => localized!(
                th,
                "Balanced includes anything that needs you.",
                "Equilibrado incluye todo lo que requiere tu atención."
            ),
        },
        "attention.quiet_hours" => {
            localized!(th, "Hold non-urgent updates.", "Retén los avisos no urgentes.")
        }
        _ => String::new(),
    };
    if key == "attention.quiet_from" {
        let until = settings::def("attention.quiet_to").unwrap();
        let times = row()
            .gap(10.)
            .center_y()
            .child(time(s, th, def))
            .child(time(s, th, until));
        let zone = resolved(s, "attention.timezone")
            .and_then(|r| r.value.as_str().filter(|v| !v.is_empty()).map(str::to_owned));
        let detail = zone.map_or_else(
            || localized!(th, "Local time on your construct.", "Hora local del constructo."),
            |z| localized!(th, "Local time in {z}.", "Hora local en {z}."),
        );
        return col()
            .w_full()
            .key("setting-attention.quiet_to")
            .child(
                preference(
                    th,
                    &localized!(th, "From and until", "Desde y hasta"),
                    &detail,
                    times,
                )
                .min_h(64.)
                .key(format!("setting-{key}")),
            )
            .children(
                [def, until]
                    .into_iter()
                    .filter(|d| s.settings.preference == Some(d.key))
                    .map(|d| col().w_full().child(editor(s, th, d)).children(reading(s, th, d))),
            );
    }
    if matches!(def.control, Control::Choice(_)) {
        return col()
            .w_full()
            .child(choice(s, th, def, &detail))
            .children(reading(s, th, def));
    }
    let mut title = th.tr(def.title).to_owned();
    let action = if matches!(def.control, Control::Toggle) {
        control(s, th, def).0
    } else {
        let value = if key == "attention.timezone" {
            title = localized!(th, "Time zone", "Zona horaria");
            selected
                .as_str()
                .filter(|v| !v.is_empty())
                .map_or_else(|| th.tr("Construct").to_owned(), str::to_owned)
        } else {
            minutes(th, selected.as_i64().unwrap_or_default())
        };
        picker(th, &format!("choose-{key}"), &value)
            .on_press(move |s: &mut State| s.settings.toggle_preference(key))
    };
    col()
        .w_full()
        .child(
            preference(
                th,
                &title,
                &detail,
                row()
                    .center_y()
                    .gap(10.)
                    .children(reading(s, th, def))
                    .child(action),
            )
            .min_h(64.)
            .key(format!("setting-{key}")),
        )
        .children(
            (s.settings.preference == Some(key) && !matches!(def.control, Control::Toggle))
                .then(|| editor(s, th, def)),
        )
}

pub(super) fn page(s: &State, th: &Theme) -> Vec<El> {
    let slack = s.settings.preference == Some("slack");
    let configure = theme::button(
        th,
        "settings-slack-manage",
        &if slack {
            th.tr("Done").to_owned()
        } else {
            localized!(th, "Configure", "Configurar")
        },
        Tone::Secondary,
    )
    .on_press(|s: &mut State| {
        s.settings.slack = None;
        s.settings.toggle_preference("slack");
    });
    if slack {
        let rows = settings::on_page(Page::Notifications)
            .filter(|d| d.key.starts_with("slack."))
            .map(|d| setting_row(s, th, d))
            .collect();
        return vec![
            row().w_full().justify_end().child(configure),
            motion::unfold(card(th, "Slack", rows)),
        ];
    }
    let (about, pause) = crate::queue::view::dnd_row(s, th);
    let policy_rows = settings::on_page(Page::Notifications)
        .filter(|d| d.key.starts_with("attention.") && d.key != "attention.quiet_to")
        .map(|def| policy(s, th, def));
    let integration = preference(
        th,
        "Slack",
        &localized!(
            th,
            "Deliver updates to one workspace.",
            "Envía avisos a un espacio de trabajo."
        ),
        configure,
    );
    vec![
        col()
            .w_full()
            .child(preference(th, th.tr("Pause notifications"), &about, pause))
            .children(policy_rows)
            .child(integration),
    ]
}
