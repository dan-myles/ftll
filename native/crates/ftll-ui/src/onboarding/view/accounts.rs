//! Setup borrows the account editor and sign-in flow from Settings. Only the
//! provider list and the summary of the user's choices differ here.
use super::*;
use crate::settings::{accounts as acc, providers};
use ftll_design::theme::provider;
use ftll_protocol::credential::{Account, Applied, Kind, Scope, State as Standing};

fn name(id: &str, fallback: String) -> String {
    match id {
        "openai" | "codex" => "Codex".into(),
        "anthropic" => "Claude".into(),
        "google-antigravity" => "Antigravity".into(),
        _ => fallback,
    }
}

fn label(s: &State, a: &Account) -> String {
    if let Some(endpoint) = &a.endpoint {
        return endpoint.name.clone();
    }
    let provider = acc::provider_name(s, &a.integration);
    let title = if a.kind == Kind::Oauth {
        name(&a.integration, provider.clone())
    } else {
        provider.clone()
    };
    if a.label.is_empty() || a.label == title || a.label == provider {
        title
    } else {
        format!("{title} · {}", a.label)
    }
}

fn line(th: &Theme, id: &str, title: String, detail: El, action: El) -> El {
    row()
        .w_full()
        .gap(12.)
        .center_y()
        .py(15.)
        .border_sides(glass::BOTTOM, th.line)
        .children(provider::mark(th, id, 28.))
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(3.)
                .child(text::para(th, title, brand::geist(16., 500., 22.)).color(th.ink))
                .child(detail),
        )
        // Centre the action on the row's layout spring. The button's shorter
        // press spring would pull it down as a wrapped reading lifts the row.
        .child(row().child(motion::screen(action)))
}

fn available(a: &Account) -> bool {
    a.state == Standing::Ok
        && !a.machines.is_empty()
        && a.machines.iter().all(|m| m.applied == Applied::Applied)
}

fn status(th: &Theme, a: &Account) -> String {
    if a.state == Standing::Ok {
        if a.machines
            .iter()
            .any(|m| matches!(m.applied, Applied::Failed { .. }))
        {
            return localized!(
                th,
                "Couldn’t sync to every machine",
                "No se pudo sincronizar con todos los equipos"
            );
        }
        if a.machines.is_empty() {
            return localized!(th, "Saved", "Guardada");
        }
        if available(a) {
            return localized!(th, "Available", "Disponible");
        }
    }
    th.tr(acc::state_words(a)).to_owned()
}

fn existing(s: &State, th: &Theme, a: &Account) -> El {
    let id = a.id.clone();
    let again = matches!(a.state, Standing::NeedsSignIn { .. }) && a.kind == Kind::Oauth;
    let action = if again {
        theme::button(
            th,
            &format!("ob-again-{}", id.0),
            th.tr("Sign in again"),
            Tone::Secondary,
        )
        .on_press(move |s: &mut State| s.start_account_sign_in(Some(id.clone())))
    } else {
        theme::button(th, &format!("ob-manage-{}", id.0), th.tr("Manage"), Tone::Quiet)
            .on_press(move |s: &mut State| s.manage_account(&id))
    };
    let detail = usage(s, th, a);
    motion::unfold_late(
        line(th, &a.integration, label(s, a), detail, action).key(format!("ob-saved-{}", a.id.0)),
    )
}

/// Keep the reset on one line. The tooltip and screen reader get the full window.
fn usage(s: &State, th: &Theme, a: &Account) -> El {
    let reading = acc::usage_line(s, a);
    let (words, color) = if !available(a) {
        (status(th, a), th.ink2)
    } else if let Some(meter) = acc::current_meter(s, a)
        && let ftll_protocol::credential::Reading::Allowance { percent, limited } = meter.reading
    {
        if limited {
            let mut limit = localized!(th, "Limit reached", "Límite alcanzado");
            if let Some(at) = meter.resets_at {
                let delay = crate::machines::ago(s.language(), at, s.sidebar.now());
                limit.push_str(&localized!(
                    th,
                    " · Resets in {delay}",
                    " · Se restablece en {delay}"
                ));
            }
            (limit, brand::palette(th).signal)
        } else if f32::from(percent) >= crate::composer::limits::SHOWN_FROM {
            (
                localized!(
                    th,
                    "Near limit · {percent}% used",
                    "Cerca del límite · {percent}% usado"
                ),
                th.ink2,
            )
        } else {
            (localized!(th, "Available", "Disponible"), th.ink2)
        }
    } else {
        (reading.clone(), th.ink2)
    };
    let detail = text::para(th, words.clone(), brand::geist(13., 400., 18.))
        .key(format!("ob-usage-{}", a.id))
        .label(if available(a) {
            reading.clone()
        } else {
            format!("{words}. {reading}")
        })
        .help(reading)
        .color(color);
    motion::words(
        th,
        col()
            .w_full()
            .key(format!("ob-detail-{}", rune::memo::digest(&words).0))
            .child(motion::cut(detail)),
    )
}

pub(super) fn managing(s: &State) -> bool {
    matches!(
        &s.settings.accounts.sheet,
        Some(acc::Sheet::Manage { id, .. }) if s.settings.accounts.account(id).is_some()
    )
}

/// Change the form when its controls change. Typing and adding a second
/// provider keep the existing fields and accounts mounted.
pub(super) fn form(s: &State) -> &'static str {
    if managing(s) {
        "manage"
    } else if s.settings.providers.sign_in.is_some() {
        "sign-in"
    } else if choosing(s) {
        "subscriptions"
    } else {
        s.settings.accounts.path.label()
    }
}

pub(super) fn choosing(s: &State) -> bool {
    let a = &s.settings.accounts;
    a.path == acc::Path::SignIn && a.provider.is_none() && s.settings.providers.sign_in.is_none()
}

/// Only a confirmed default for this endpoint earns the ready screen.
pub(super) fn first_endpoint(s: &State) -> Option<&Account> {
    let [account] = s.settings.accounts.list.as_deref()? else {
        return None;
    };
    let model = s.settings.first_model.set()?;
    (!s.onboarding.more_accounts
        && choosing(s)
        && account.endpoint.is_some()
        && available(account)
        && acc::model_of(s, account).as_deref() == Some(model))
    .then_some(account)
}

pub(super) fn picker(s: &State, th: &Theme) -> El {
    let accounts = &s.settings.accounts;
    let saved = accounts.list.as_deref().unwrap_or_default();
    let adding = saved.is_empty() || s.onboarding.more_accounts;
    let mut rows = col()
        .key("account-providers")
        .w_full()
        .border_sides(glass::TOP, th.line)
        .children(saved.iter().map(|a| existing(s, th, a)));
    if adding {
        let mut any = false;
        for p in s
            .settings
            .providers
            .catalog
            .iter()
            .flat_map(|c| &c.providers)
            .filter(|p| !p.disabled)
        {
            let Some(method) = acc::sign_in_methods(p).next() else {
                continue;
            };
            any = true;
            let id = p.id.clone();
            let action = theme::button(
                th,
                &format!("account-provider-{id}"),
                th.tr("Sign in"),
                Tone::Secondary,
            )
            .label(format!("{}. {}", p.name, method.label))
            .on_press(move |s: &mut State| s.pick_account_provider(Some(&id)));
            rows = rows.child(motion::unfold_late(
                line(
                    th,
                    &p.id,
                    name(&p.id, p.name.clone()),
                    text::para(th, method.label.clone(), brand::geist(13., 400., 18.)).color(th.ink2),
                    action,
                )
                .key(format!("ob-provider-{}", p.id)),
            ));
        }
        if !any {
            let copy = if s.settings.providers.loading.is_some() {
                th.tr("Asking OpenCode for its providers").to_owned()
            } else {
                localized!(
                    th,
                    "OpenCode has no subscription sign-ins available here.",
                    "OpenCode no ofrece inicios de sesión con suscripción aquí."
                )
            };
            rows = rows.child(paper::lead(th, copy).py(space::X4));
        }
    }
    col()
        .key("account-inline")
        .w_full()
        .gap(12.)
        .child(rows)
        .children(
            accounts
                .error
                .as_ref()
                .or(accounts.sheet_error.as_ref())
                .map(|err| parts::failure(th, err.clone())),
        )
        .children(
            s.settings
                .providers
                .error
                .as_ref()
                .map(|err| parts::failure(th, err.clone())),
        )
}

pub(super) fn foot(s: &State, th: &Theme, label: String, enabled: bool) -> El {
    let empty = s.settings.accounts.list.as_ref().is_none_or(Vec::is_empty);
    let key = acc::Path::Key;
    let secondary = if empty || s.onboarding.more_accounts {
        theme::button(
            th,
            &format!("account-path-{}", key.label()),
            &localized!(th, "Use an API key", "Usar una clave API"),
            Tone::Quiet,
        )
        .on_press(move |s: &mut State| s.account_path(key))
    } else {
        Button::new(if first_endpoint(s).is_some() {
            localized!(th, "Add account", "Añadir cuenta")
        } else {
            localized!(th, "Add another account", "Añadir otra cuenta")
        })
        .tone(Tone::Quiet)
        .keys(Keys::Text("+"))
        .build(th)
        .key("ob-add-account")
        .on_press(|s: &mut State| s.onboarding.more_accounts = true)
    };
    row()
        .key("onboarding-foot")
        .w_full()
        .center_y()
        .gap(12.)
        .child(action(th, label, enabled, !empty))
        .child(motion::screen(secondary))
}

/// Do not hide a device code, remote instructions, or the URL fallback.
pub(super) fn browser(s: &State, th: &Theme) -> Option<El> {
    let flow = s.settings.providers.sign_in.as_ref()?;
    let providers::Step::Waiting(sign) = &flow.step else {
        return None;
    };
    if flow.provider != "openai"
        || flow.open_failed
        || !providers::is_local(s, flow)
        || sign.paste
        || sign.code.is_some()
        || sign.url.is_empty()
        || !sign.instructions.trim().is_empty()
    {
        return None;
    }
    let account = match &flow.start {
        Some(ftll_protocol::credential::Command::SignIn {
            label: Some(label), ..
        }) => label.as_str(),
        _ => flow.name.as_str(),
    };
    Some(
        col()
            .key("step-Connect")
            .w_full()
            .gap(23.)
            .child(
                row()
                    .center_y()
                    .gap(12.)
                    .children(provider::mark(th, &flow.provider, 36.))
                    .child(text::line(th, flow.name.clone(), brand::BODY).color(th.ink)),
            )
            .child(header(
                th,
                localized!(th, "Finish in your browser.", "Termina en el navegador."),
                localized!(
                    th,
                    "Sign in with ChatGPT to use Codex. Return here when you’re done.",
                    "Inicia sesión con ChatGPT para usar Codex. Vuelve aquí cuando termines."
                ),
            ))
            .child(
                col()
                    .w_full()
                    .gap(8.)
                    .child(
                        text::line(
                            th,
                            localized!(th, "Account name", "Nombre de la cuenta"),
                            brand::geist(13., 400., 18.),
                        )
                        .color(th.ink2),
                    )
                    .child(
                        text::para(th, account, brand::BODY)
                            .color(th.ink)
                            .w_full()
                            .px(14.)
                            .py(10.)
                            .fill(th.well)
                            .border(1., th.line)
                            .radius(brand::RADIUS_CARD),
                    ),
            )
            .child(
                row()
                    .gap(10.)
                    .center_y()
                    .child(parts::lamp(th, parts::Lamp::Unavailable, 7.))
                    .child(
                        text::line(
                            th,
                            localized!(th, "Waiting for ChatGPT…", "Esperando a ChatGPT…"),
                            brand::BODY,
                        )
                        .color(th.ink2),
                    ),
            )
            .child(
                row()
                    .center_y()
                    .gap(12.)
                    .child(
                        paper::primary(
                            th,
                            localized!(th, "Reopen browser", "Volver a abrir el navegador"),
                            true,
                            false,
                        )
                        .key("sign-in-open")
                        .on_press_tx(State::open_sign_in_page),
                    )
                    .child(
                        theme::button(th, "sign-in-cancel", th.tr("Cancel"), Tone::Quiet)
                            .on_press(State::close_sign_in),
                    ),
            ),
    )
}

pub(super) fn free_models(s: &State) -> bool {
    s.settings.providers.catalog.as_ref().is_some_and(|c| {
        c.providers
            .iter()
            .any(|p| p.ready && !p.disabled && p.models.iter().any(|m| m.free))
    })
}

pub(super) fn ready(s: &State, th: &Theme) -> (El, El) {
    let accounts = s.settings.accounts.list.as_deref();
    let list = accounts.unwrap_or_default();
    let free = free_models(s);
    let shared = |a: &Account| a.kind == Kind::Oauth && a.scope == Scope::All && available(a);
    let two = matches!(list, [a, b] if a.integration != b.integration && shared(a) && shared(b));
    let lead = if two {
        let display = |a: &Account| name(&a.integration, acc::provider_name(s, &a.integration));
        localized!(
            th,
            "{} and {} are connected. Your construct makes both available across your fleet.",
            "{} y {} están conectados. Tu constructo permite usarlos en toda la flota.",
            display(&list[0]),
            display(&list[1])
        )
    } else if list.is_empty() && free {
        localized!(
            th,
            "FTLL is experimental. We recommend a quick tour before you start your first thread.",
            "FTLL es experimental. Te recomendamos hacer un recorrido breve antes de empezar tu primer hilo."
        )
    } else {
        localized!(
            th,
            "FTLL is experimental. We recommend a quick tour to see where your agents run and how to follow their work.",
            "FTLL es experimental. Te recomendamos hacer un recorrido breve para ver dónde se ejecutan tus agentes y cómo seguir su trabajo."
        )
    };
    let line = |key: &str, mark: Option<El>, title: String, detail: String, ok: bool| {
        let fact = row()
            .key(key.to_owned())
            .w_full()
            .min_h(48.)
            .center_y()
            .gap(12.)
            .border_sides(glass::BOTTOM, th.line)
            .children(mark)
            .child(
                text::para(th, title, brand::BODY)
                    .color(th.ink)
                    .grow(1.)
                    .min_w(0.),
            )
            .child(parts::lamp(
                th,
                if ok {
                    parts::Lamp::Live
                } else {
                    parts::Lamp::Offline
                },
                7.,
            ))
            .child(
                text::para(th, detail, brand::geist(13., 400., 18.))
                    .color(th.ink2)
                    .shrink()
                    .min_w(0.),
            );
        motion::unfold_late(fact)
    };
    let mut rows = col().key("done-facts").w_full().border_sides(glass::TOP, th.line);
    if !two && (!list.is_empty() || !free) {
        let connected = matches!(s.store.connection, ftll_client::Connection::Connected { .. });
        rows = rows.child(line(
            "done-mac",
            None,
            th.tr("This Mac").into(),
            if connected {
                localized!(th, "Connected", "Conectado")
            } else {
                th.tr("Offline").to_owned()
            },
            connected,
        ));
    }
    for a in list {
        let state = if available(a) && a.kind == Kind::Oauth {
            localized!(th, "Signed in", "Sesión iniciada")
        } else {
            status(th, a)
        };
        let title = if two {
            name(&a.integration, acc::provider_name(s, &a.integration))
        } else {
            label(s, a)
        };
        rows = rows.child(line(
            &format!("done-account-{}", a.id.0),
            provider::mark(th, &a.integration, 29.),
            title,
            state,
            available(a),
        ));
    }
    if free && !two {
        rows = rows.child(line(
            "done-free",
            None,
            localized!(th, "Free models", "Modelos gratuitos"),
            if list.is_empty() {
                localized!(th, "Ready", "Listos")
            } else {
                localized!(th, "Available", "Disponibles")
            },
            true,
        ));
    }
    if accounts.is_none()
        && let Some(fact) = s.onboarding.fact(Step::Accounts)
    {
        rows = rows.child(line(
            "done-accounts",
            None,
            th.tr("Accounts").to_owned(),
            fact_text(th, fact),
            false,
        ));
    }
    if accounts.is_some() && list.is_empty() {
        rows = rows.child(line(
            "done-subscriptions",
            None,
            localized!(th, "Subscriptions", "Suscripciones"),
            localized!(th, "None connected", "Ninguna conectada"),
            false,
        ));
    }
    let lead = prose(th, &lead, brand::BODY, th.ink2)
        .wrap()
        .key(format!("ready-lead.{two}.{}", list.is_empty() && free));
    (lead, rows)
}
