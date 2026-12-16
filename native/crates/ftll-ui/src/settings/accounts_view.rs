//! The Accounts page and its sheets (`docs/BYOK.md` §4.4). A row per
//! account: its name, what kind it is, the active marker, how each machine's copy stands, and
//! what the user can do with it. The add sheet's body is also onboarding's "Connect an account"
//! step ([`add_body`] with `inline`).

mod sheets;
use crate::i18n::Translate;
use ftll_design::theme::{brand, provider};
use ftll_protocol::credential::{Account, Applied, Kind, State as Standing, Where};
use ftll_protocol::provider::Provider;
use rune::{El, TextEdit, col, el, row, text_input};
pub(super) use sheets::sign_in;

use super::accounts::{self as acc, Path, Sheet};
use crate::app::State;
use crate::theme::parts::{self, Keys, Look, Tone};
use crate::theme::{self, Status, Theme, glass, motion, radius, size, space, text};

/// The most providers the picker lists at once.
const LISTED: usize = 6;

// The page

fn notice(th: &Theme, lamp: parts::Lamp, title: &str, detail: &str, action: El) -> El {
    row()
        .role("status")
        .w_full()
        .gap(14.)
        .py(18.)
        .center_y()
        .border_sides([1., 0., 1., 0.], th.line)
        .child(parts::lamp(th, lamp, 7.))
        .child(
            col()
                .min_w(0.)
                .grow(1.)
                .gap(3.)
                .child(text::para(th, title, brand::geist(15., 510., 23.)).color(th.ink))
                .child(
                    text::para(th, detail, brand::geist(14., 400., 21.))
                        .color(th.ink2)
                        .wrap_anywhere(),
                ),
        )
        .child(action)
}

pub fn page(s: &State, th: &Theme) -> Vec<El> {
    let a = &s.settings.accounts;
    let subscriptions = a.subscriptions;
    let home = crate::connection::commander(s);
    let title: String = if subscriptions {
        localized!(th, "Subscriptions", "Suscripciones")
    } else {
        th.tr("Accounts").into()
    };
    let populated = a.list.as_ref().is_some_and(|list| !list.is_empty());
    let detail = if subscriptions {
        localized!(
            th,
            "Add as many accounts as you like. Your construct stores them on {home}.",
            "Añade las cuentas que quieras. Tu constructo las guarda en {home}."
        )
    } else if populated {
        localized!(
            th,
            "{home} shares these accounts across your fleet.",
            "{home} comparte estas cuentas con tu flota."
        )
    } else {
        localized!(
            th,
            "Subscriptions, keys and endpoints.",
            "Suscripciones, claves y endpoints."
        )
    };
    let add = || {
        theme::button(th, "account-add", th.tr("Add account"), Tone::Primary)
            .on_press(State::choose_account_path)
    };
    let import = || {
        theme::button(th, "account-import", th.tr("Import from a machine"), Tone::Quiet)
            .on_press(|s: &mut State| s.add_account(Path::Import, None))
    };
    let switch = || {
        theme::button(
            th,
            "account-subscriptions",
            &if subscriptions {
                localized!(th, "All accounts", "Todas las cuentas")
            } else {
                localized!(th, "Subscriptions", "Suscripciones")
            },
            Tone::Quiet,
        )
        .on_press(|s: &mut State| s.settings.accounts.subscriptions = !s.settings.accounts.subscriptions)
    };
    let header = row()
        .key("accounts-actions")
        .w_full()
        .gap(12.)
        .center_y()
        .flex_wrap()
        .child(
            col()
                .grow(1.)
                .min_w(200.)
                .gap(6.)
                .child(text::line(th, title, brand::PAGE_TITLE).color(th.ink))
                .child(text::para(th, detail, brand::geist(15., 400., 23.)).color(th.ink2)),
        )
        .children(populated.then(add));
    let mut out = vec![header];
    let Some(list) = &a.list else {
        if a.loading.is_some() {
            out.push(
                text::line(th, th.tr("Loading accounts…"), text::UI)
                    .color(th.ink2)
                    .key("accounts-loading"),
            );
        } else {
            let message = localized!(
                th,
                "Check the connection to {home}.",
                "Comprueba la conexión a {home}."
            );
            out.push(
                notice(
                    th,
                    parts::Lamp::Signal,
                    &localized!(
                        th,
                        "Couldn’t reach the account store",
                        "No se pudo acceder a las cuentas"
                    ),
                    &message,
                    theme::button(th, "accounts-retry", th.tr("Retry"), Tone::Secondary)
                        .on_press(State::list_accounts),
                )
                .key("accounts-failed")
                .help(a.error.clone().unwrap_or(message)),
            );
        }
        return out;
    };
    if let Some(error) = &a.error {
        out.push(super::view::failure(th, "accounts-error", error));
    }
    let rows: Vec<_> = list
        .iter()
        .filter(|a| !subscriptions || a.kind == Kind::Oauth)
        .map(|a| account_row(s, th, a))
        .collect();
    if rows.is_empty() {
        let title: String = if subscriptions {
            localized!(
                th,
                "No subscriptions connected",
                "No hay suscripciones conectadas"
            )
        } else {
            localized!(th, "No accounts connected", "No hay cuentas conectadas")
        };
        out.push(
            notice(
                th,
                parts::Lamp::Offline,
                &title,
                &localized!(
                    th,
                    "Add a subscription or use free models through OpenCode.",
                    "Añade una suscripción o usa modelos gratuitos de OpenCode."
                ),
                if populated { switch() } else { add() },
            )
            .key("accounts-empty"),
        );
    } else {
        out.push(
            col()
                .key(if subscriptions {
                    "subscriptions-list"
                } else {
                    "accounts-list"
                })
                .w_full()
                .children(rows),
        );
        if subscriptions {
            let heading = localized!(th, "Choosing an account", "Elegir una cuenta");
            let detail = localized!(
                th,
                "If you reach a usage limit, switch accounts or wait for the limit to reset.",
                "Si alcanzas un límite de uso, cambia de cuenta o espera a que se restablezca."
            );
            out.push(
                col()
                    .w_full()
                    .border_sides(glass::TOP, th.line)
                    .pt(23.)
                    .gap(9.)
                    .child(text::para(th, heading, brand::geist(16., 520., 24.)).color(th.ink))
                    .child(
                        text::para(th, detail, brand::geist(14., 400., 22.))
                            .max_w(680.)
                            .color(th.ink2),
                    )
                    .child(row().child(switch())),
            );
        } else {
            out.push(notice(
                th,
                parts::Lamp::Live,
                &localized!(th, "Account selection", "Selección de cuenta"),
                &localized!(
                    th,
                    "You choose when to switch accounts, including when you reach a limit.",
                    "Tú eliges cuándo cambiar de cuenta, incluso cuando llegas a un límite."
                ),
                switch(),
            ));
        }
    }
    let mut footer = row().w_full().flex_wrap().child(import());
    if !populated && subscriptions {
        footer = footer.child(switch());
    }
    out.push(footer);
    // Dogfood follow-ups (F3): the first account made the default model its own.
    out.extend(super::first_model::line(s).map(|line| first_model_line(th, line)));
    out
}

/// Dogfood follow-ups (F3): what new threads use since the first account, and where to change it.
pub fn first_model_line(th: &Theme, line: String) -> El {
    row()
        .key("first-model")
        .w_full()
        .gap(space::X2)
        .center_y()
        .child(parts::mark(th, Status::Done))
        .child(text::para(th, line, text::UI).color(th.ink2).grow(1.0).shrink())
}

/// What an account's state says, and its mark: amber only when it waits on the user.
fn standing(th: &Theme, account: &Account) -> (Option<Status>, Option<String>) {
    match &account.state {
        Standing::Ok => (None, None),
        Standing::Expiring => (
            None,
            Some(th.tr("Its login expires soon; a machine will refresh it.").into()),
        ),
        Standing::NeedsSignIn { reason } => (
            Some(Status::Waiting),
            Some(if reason.is_empty() {
                th.tr("Needs signing in again.").into()
            } else {
                ftll_design::theme::text::sentence(reason)
            }),
        ),
        Standing::Rejected { reason } => (
            Some(Status::Failed),
            Some(localized!(
                th,
                "The provider refused it: {}",
                "El proveedor ha rechazado la solicitud: {}",
                acc::clause(reason)
            )),
        ),
    }
}

fn account_row(s: &State, th: &Theme, a: &Account) -> El {
    let id = a.id.clone();
    let (mark, said) = standing(th, a);
    let title = row()
        .gap(space::X2)
        .center_y()
        .flex_wrap()
        .child(
            text::para(th, acc::login_label(s, a), brand::geist(16., 500., 22.))
                .color(th.ink)
                .wrap_anywhere()
                .shrink(),
        )
        .children(a.active.then(|| {
            parts::chip(th, th.tr("Active"), false, Look::Rest).key(format!("account-active-{}", a.id))
        }));
    let failures = a.machines.iter().filter_map(|m| match &m.applied {
        Applied::Failed { reason } => Some(
            text::para(
                th,
                localized!(
                    th,
                    "{} couldn't take it: {}",
                    "{} no pudo recibirla: {}",
                    crate::machines::name_of(s, &m.machine),
                    acc::clause(reason)
                ),
                text::UI,
            )
            .key(format!("account-failed-{}-{}", a.id, m.machine))
            .color(th.ink2),
        ),
        _ => None,
    });
    let again = (a.kind == Kind::Oauth && matches!(a.state, Standing::NeedsSignIn { .. })).then(|| {
        let id = id.clone();
        theme::button(
            th,
            &format!("account-again-{}", a.id),
            th.tr("Sign in again"),
            Tone::Secondary,
        )
        .on_press(move |s: &mut State| s.start_account_sign_in(Some(id.clone())))
    });
    let activate = (!a.active).then(|| {
        let id = id.clone();
        theme::button(
            th,
            &format!("account-activate-{}", a.id),
            th.tr("Make active"),
            Tone::Quiet,
        )
        .on_press(move |s: &mut State| s.activate_account(&id, Where::Everywhere))
    });
    let actions = row()
        .gap(space::X1)
        .center_y()
        .children(again)
        .children(activate)
        .child(
            theme::button(
                th,
                &format!("account-manage-{}", a.id),
                th.tr("Manage"),
                Tone::Quiet,
            )
            .on_press(move |s: &mut State| s.manage_account(&id)),
        );
    let usage = acc::usage_line(s, a);
    let limited = matches!(
        acc::current_meter(s, a).map(|m| m.reading),
        Some(ftll_protocol::credential::Reading::Allowance { limited: true, .. })
    );
    let status = col()
        .min_w(0.)
        .grow(1.)
        .gap(3.)
        .child(title)
        // Keep the reporting key for automation. An unchanged reading
        // stays put when the next background request finishes.
        .child(motion::words(
            th,
            col()
                .w_full()
                .key(format!("reading-{}", rune::memo::digest(&usage).0))
                .child(motion::cut(
                    text::para(th, usage, brand::geist(13., 400., 18.))
                        .key(if s.settings.accounts.usage_request.is_some() {
                            format!("account-usage-pending-{}", a.id)
                        } else {
                            format!("account-usage-{}", a.id)
                        })
                        .color(if limited {
                            brand::palette(th).signal
                        } else {
                            th.ink2
                        })
                        .wrap_anywhere(),
                )),
        ))
        .children(said.map(|w| {
            row()
                .gap(6.)
                .center_y()
                .children(mark.map(|m| parts::mark(th, m)))
                .child(
                    text::para(th, w, brand::geist(13., 400., 18.))
                        .key(format!("account-state-{}", a.id))
                        .color(th.ink2)
                        .shrink(),
                )
        }))
        .children(failures);
    row()
        .key(format!("account-{}", a.id))
        .w_full()
        .py(15.)
        .gap(12.)
        .center_y()
        .border_sides(glass::TOP, th.line)
        .children(provider::mark(th, &a.integration, 28.))
        .child(status)
        .child(actions.flex_wrap().shrink())
}

fn machine_details(s: &State, th: &Theme, a: &Account) -> El {
    let mut meta = vec![th.tr(acc::kind_words(a.kind)).to_owned()];
    if let Some(endpoint) = &a.endpoint {
        meta.push(endpoint.base_url.clone());
    }
    if let (Some(now), Some(used)) = (s.sidebar.clock.or(s.settings.clock), a.last_used_at) {
        meta.push(localized!(
            th,
            "used {} ago",
            "se usó hace {}",
            crate::machines::ago(th.language, now, used)
        ));
    }
    let machines = row()
        .key(format!("account-machines-{}", a.id))
        .flex_wrap()
        .gap(space::X3)
        .children(a.machines.iter().map(|m| {
            let status = match &m.applied {
                Applied::Applied => Status::Done,
                Applied::Pending if crate::machines::is_offline(s, &m.machine) => Status::Offline,
                Applied::Pending => Status::Running,
                Applied::Failed { .. } => Status::Failed,
            };
            let mut name = crate::machines::name_of(s, &m.machine);
            if m.active && !a.active {
                name.push_str(th.tr(", active here"));
            }
            row()
                .key(format!("account-on-{}-{}", a.id, m.machine))
                .label(format!("{name}: {}", applied_words(th, &m.applied)))
                .gap(space::X1)
                .center_y()
                .child(parts::mark(th, status))
                .child(text::line(th, name, text::UI).color(th.ink2))
        }));
    col()
        .w_full()
        .gap(6.)
        .child(
            text::para(th, meta.join(" · "), text::UI)
                .key(format!("account-meta-{}", a.id))
                .color(th.ink2)
                .wrap_anywhere(),
        )
        .children((!a.machines.is_empty()).then_some(machines))
}

fn applied_words(th: &Theme, applied: &Applied) -> String {
    match applied {
        Applied::Applied => th.tr("has it").into(),
        Applied::Pending => th.tr("on its way").into(),
        Applied::Failed { reason } => localized!(th, "failed, {reason}", "error, {reason}"),
    }
}

// Fields

fn field(th: &Theme, edit: &TextEdit, key: &str, label: &str, placeholder: &str, mono: bool) -> El {
    text_input(edit, th.text(if mono { text::CODE } else { text::UI }))
        .key(key.to_owned())
        .label(label.to_owned())
        .placeholder(placeholder, th.ink3)
        .color(th.ink)
        .single_line()
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .radius(radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line_strong)
}

/// A field under its name.
fn labelled(th: &Theme, name: &str, input: El) -> El {
    col()
        .w_full()
        .gap(space::X1)
        .child(text::para(th, name, brand::geist(13., 480., 20.)).color(th.ink2))
        .child(input)
}

/// The key, as dots: never drawn, copied, kept in undo, read out or printed.
fn key_field(th: &Theme, edit: &TextEdit, placeholder: &str) -> El {
    labelled(
        th,
        &localized!(th, "API key", "Clave de API"),
        field(
            th,
            edit,
            "account-key",
            &localized!(th, "API key", "Clave de API"),
            placeholder,
            true,
        )
        .secure()
        .on_edit(|s: &mut State| &mut s.settings.accounts.key)
        .on_submit(|s: &mut State, _| s.submit_account_sheet()),
    )
}

/// A row to choose, with the check on the chosen one.
fn choice(
    th: &Theme,
    key: String,
    chosen: bool,
    title: &str,
    detail: Option<String>,
    mark: Option<El>,
) -> El {
    let r = row()
        .key(key)
        .role("radio")
        .label(title.to_owned())
        .checked(chosen)
        .focusable(true)
        .w_full()
        .min_h(size::ROW + space::X2)
        .px(space::X3)
        .py(space::X1)
        .gap(space::X3)
        .center_y()
        .radius(radius::CONTROL)
        .children(mark)
        .child(text::line(th, title, text::UI_STRONG).color(th.ink))
        .child(
            text::clipped(th, detail.unwrap_or_default(), text::UI)
                .color(th.ink3)
                .grow(1.0)
                .shrink()
                .w(0.0),
        );
    if chosen {
        glass::lit(th, r).child(parts::glyph(parts::Glyph::Check, th.ink))
    } else {
        motion::hover(r.hit(), th.hover).child(el().size(size::GLYPH, size::GLYPH))
    }
}

/// A pill that is on or off, as the context picker's are.
fn pill(th: &Theme, key: String, name: &str, on: bool) -> El {
    let p = row()
        .key(key)
        .role("checkbox")
        .label(name.to_owned())
        .checked(on)
        .focusable(true)
        .hit()
        .h(size::PILL)
        .px(space::X3)
        .center()
        .radius(radius::pill(size::PILL))
        .border(1.0, if on { th.line_strong } else { th.line });
    let p = if on {
        p.fill(th.select)
    } else {
        motion::hover(p, th.hover)
    };
    p.child(
        text::line(th, name, if on { text::UI_STRONG } else { text::UI }).color(if on {
            th.ink
        } else {
            th.ink2
        }),
    )
}

// The add sheet

/// The providers a path can add an account for.
fn candidates(s: &State, path: Path) -> Vec<&Provider> {
    let Some(catalog) = &s.settings.providers.catalog else {
        return Vec::new();
    };
    catalog
        .providers
        .iter()
        .filter(|p| path != Path::SignIn || acc::sign_in_methods(p).next().is_some())
        .collect()
}

/// Choosing a provider: the chosen one with a way to change it, or a filter over the list.
fn provider_picker(s: &State, th: &Theme, path: Path) -> El {
    let mark = |id: &str| provider::mark(th, id, if s.onboarding.open { size::GLYPH } else { 28. });
    let a = &s.settings.accounts;
    if let Some(id) = &a.provider {
        return labelled(
            th,
            th.tr("Provider"),
            row()
                .key("account-provider")
                .w_full()
                .min_h(size::CONTROL)
                .gap(space::X3)
                .center_y()
                .children(provider::mark(
                    th,
                    id,
                    if s.onboarding.open { size::GLYPH } else { 36. },
                ))
                .child(
                    text::line(th, acc::provider_name(s, id), text::READ_STRONG)
                        .color(th.ink)
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    theme::button(th, "account-provider-change", th.tr("Change"), Tone::Quiet)
                        .on_press(|s: &mut State| s.pick_account_provider(None)),
                ),
        );
    }
    let all = candidates(s, path);
    if s.settings.providers.catalog.is_none() {
        let words = if s.settings.providers.loading.is_some() {
            th.tr("Asking OpenCode for its providers")
        } else {
            th.tr("OpenCode hasn't listed its providers")
        };
        let state = if s.settings.providers.loading.is_some() {
            parts::state(th, Status::Running, words)
        } else {
            row()
                .w_full()
                .gap(12.)
                .center_y()
                .child(
                    text::para(
                        th,
                        s.settings.providers.error.as_deref().unwrap_or(words),
                        text::UI,
                    )
                    .color(th.ink2)
                    .min_w(0.)
                    .grow(1.),
                )
                .child(
                    theme::button(th, "account-provider-retry", th.tr("Retry"), Tone::Secondary)
                        .on_press(State::list_providers),
                )
        };
        return labelled(th, th.tr("Provider"), state);
    }
    let filter = a.filter.text.trim().to_lowercase();
    let found: Vec<&Provider> = all
        .into_iter()
        .filter(|p| filter.is_empty() || p.name.to_lowercase().contains(&filter) || p.id.contains(&filter))
        .collect();
    let total = found.len();
    let list = col()
        .key("account-providers")
        .role("radiogroup")
        .w_full()
        .gap(2.0)
        .children(found.into_iter().take(LISTED).map(|p| {
            let id = p.id.clone();
            let detail = match path {
                Path::SignIn => acc::sign_in_methods(p).next().map(|m| m.label.clone()),
                _ => None,
            };
            choice(
                th,
                format!("account-provider-{}", p.id),
                false,
                &p.name,
                detail,
                mark(&id),
            )
            .on_press(move |s: &mut State| s.pick_account_provider(Some(&id)))
        }))
        .children((total > LISTED).then(|| {
            text::line(
                th,
                localized!(
                    th,
                    "{} more; type to find one",
                    "{} más. Escribe para buscar",
                    total - LISTED
                ),
                text::UI,
            )
            .color(th.ink3)
            .px(space::X3)
            .py(space::X1)
        }))
        .children((total == 0).then(|| {
            text::line(th, th.tr("No provider matches"), text::UI)
                .color(th.ink3)
                .px(space::X3)
                .py(space::X1)
        }));
    labelled(
        th,
        th.tr("Provider"),
        col().w_full().gap(space::X2).child(
            field(
                th,
                &a.filter,
                "account-filter",
                th.tr("Find a provider"),
                th.tr("Find a provider"),
                false,
            )
            .on_edit(|s: &mut State| &mut s.settings.accounts.filter),
        ),
    )
    .child(list)
}

fn sign_in_form(s: &State, th: &Theme) -> El {
    let a = &s.settings.accounts;
    let mut body = col()
        .w_full()
        .gap(space::X4)
        .child(provider_picker(s, th, Path::SignIn));
    let Some(provider) = a.provider.as_deref().and_then(|id| acc::catalog_provider(s, id)) else {
        return body;
    };
    let methods: Vec<_> = acc::sign_in_methods(provider).collect();
    let chosen = acc::chosen_method(s);
    if methods.len() > 1 {
        body = body.child(labelled(
            th,
            th.tr("How"),
            col()
                .key("account-methods")
                .role("radiogroup")
                .w_full()
                .gap(2.0)
                .children(methods.iter().map(|m| {
                    let id = m.id.clone().unwrap_or_default();
                    let on = chosen.is_some_and(|c| c.id == m.id);
                    choice(th, format!("account-method-{id}"), on, &m.label, None, None)
                        .on_press(move |s: &mut State| s.pick_account_method(&id))
                })),
        ));
    }
    if let Some(method) = chosen {
        for q in acc::questions(method, &a.answers) {
            let key = q.key.clone();
            let answer = a.answers.get(&q.key).map(|t| t.text.as_str()).unwrap_or_default();
            let input = if q.options.is_empty() {
                let k = key.clone();
                field(
                    th,
                    a.answers.get(&q.key).unwrap_or(&TextEdit::default()),
                    &format!("account-answer-{key}"),
                    &q.title,
                    &q.placeholder,
                    false,
                )
                .on_edit(move |s: &mut State| s.settings.accounts.answers.entry(k.clone()).or_default())
                .on_submit(|s: &mut State, _| s.submit_account_sheet())
            } else {
                let labels: Vec<&str> = q.options.iter().map(|o| o.label.as_str()).collect();
                let values: Vec<String> = q.options.iter().map(|o| o.value.clone()).collect();
                let on = values.iter().position(|v| v == answer).unwrap_or(0);
                row().child(parts::segmented_with(
                    th,
                    &format!("account-answer-{key}"),
                    &labels,
                    on,
                    move |s: &mut State, i| s.answer_account_question(&key, &values[i]),
                ))
            };
            body = body.child(labelled(th, &q.title, input));
        }
    }
    body.child(labelled(
        th,
        &localized!(th, "Account name", "Nombre de la cuenta"),
        field(
            th,
            &a.label,
            "account-label",
            th.tr("Name"),
            th.tr("Work, Personal"),
            false,
        )
        .on_edit(|s: &mut State| &mut s.settings.accounts.label)
        .on_submit(|s: &mut State, _| s.submit_account_sheet()),
    ))
    .child(
        text::para(
            th,
            if provider.id == "openai" || provider.id == "codex" {
                localized!(
                    th,
                    "Continue with your ChatGPT subscription in a browser.",
                    "Continúa con tu suscripción de ChatGPT en el navegador."
                )
            } else {
                let home = home_words(s);
                localized!(
                    th,
                    "{home} handles the browser sign-in.",
                    "{home} gestiona el inicio de sesión en el navegador."
                )
            },
            text::UI,
        )
        .color(th.ink3),
    )
}

/// "OpenCode on studio", the machine that runs a sign-in.
fn home_words(s: &State) -> String {
    match crate::machines::home(s) {
        Some(home) => localized!(
            s,
            "OpenCode on {}",
            "OpenCode en {}",
            crate::machines::name_of(s, home)
        ),
        None => s.tr("OpenCode on the machine running the construct").into(),
    }
}

fn key_form(s: &State, th: &Theme) -> El {
    let a = &s.settings.accounts;
    let name = a.provider.as_deref().map(|id| acc::provider_name(s, id));
    let mut body = col()
        .w_full()
        .gap(space::X4)
        .child(provider_picker(s, th, Path::Key));
    if let Some(name) = name {
        body = body
            .child(labelled(
                th,
                &localized!(th, "Account name", "Nombre de la cuenta"),
                field(
                    th,
                    &a.label,
                    "account-label",
                    th.tr("Name"),
                    &localized!(th, "{name} key", "Clave de {name}"),
                    false,
                )
                .on_edit(|s: &mut State| &mut s.settings.accounts.label)
                .on_submit(|s: &mut State, _| s.submit_account_sheet()),
            ))
            .child(key_field(
                th,
                &a.key,
                &localized!(th, "Paste the {name} key", "Pega la clave de {name}"),
            ))
            .child(
                text::para(
                    th,
                    localized!(
                        th,
                        "Stored on {} and shared with the machines you allow.",
                        "Se guarda en {} y se comparte con los equipos que permitas.",
                        crate::connection::commander(s)
                    ),
                    text::UI,
                )
                .color(th.ink3),
            );
    }
    body
}

fn endpoint_form(s: &State, th: &Theme) -> El {
    let a = &s.settings.accounts;
    let name = a.endpoint_name.text.trim();
    let id = ftll_protocol::credential::provider_id(name);
    col()
        .w_full()
        .gap(space::X4)
        .child(labelled(
            th,
            &localized!(th, "Endpoint name", "Nombre del endpoint"),
            field(
                th,
                &a.endpoint_name,
                "endpoint-name",
                th.tr("Name"),
                th.tr("Company gateway"),
                false,
            )
            .on_edit(|s: &mut State| &mut s.settings.accounts.endpoint_name),
        ))
        .child(labelled(
            th,
            th.tr("Base URL"),
            field(
                th,
                &a.endpoint_url,
                "endpoint-url",
                th.tr("Base URL"),
                "https://gateway.example.com/v1",
                true,
            )
            .on_edit(|s: &mut State| &mut s.settings.accounts.endpoint_url),
        ))
        .child(key_field(th, &a.key, th.tr("Paste the endpoint's key")))
        .child(labelled(
            th,
            th.tr("Models (optional)"),
            field(
                th,
                &a.endpoint_models,
                "endpoint-models",
                th.tr("Models"),
                th.tr("Leave empty to ask the endpoint"),
                true,
            )
            .on_edit(|s: &mut State| &mut s.settings.accounts.endpoint_models)
            .on_submit(|s: &mut State, _| s.submit_account_sheet()),
        ))
        .child(
            text::para(
                th,
                if name.is_empty() {
                    th.tr("Any OpenAI-compatible server: a gateway, a router or one on your network.")
                        .to_owned()
                } else {
                    localized!(
                        th,
                        "Agents name its models {id}/model.",
                        "Los agentes usan {id}/modelo para sus modelos."
                    )
                },
                text::UI,
            )
            .key("endpoint-id")
            .color(th.ink3),
        )
}

fn import_form(s: &State, th: &Theme) -> El {
    let a = &s.settings.accounts;
    let machines = acc::fleet_machines(s);
    let from = col()
        .w_full()
        .gap(space::X1)
        .child(text::label(th, th.tr("From")).color(th.ink3))
        .child(
            row()
                .key("import-machines")
                .role("radiogroup")
                .flex_wrap()
                .gap(space::X1)
                .children(machines.into_iter().map(|(id, name)| {
                    let on = a.import_from.as_ref() == Some(&id);
                    pill(th, format!("import-from-{id}"), &name, on)
                        .role("radio")
                        .on_press(move |s: &mut State| s.import_from(id.clone()))
                })),
        );
    let mut body = col().w_full().gap(space::X4).child(from);
    let Some(machine) = &a.import_from else {
        return body.child(
            text::para(
                th,
                th.tr("Logins already in a machine's OpenCode come over as accounts every machine gets."),
                text::UI,
            )
            .color(th.ink3),
        );
    };
    let name = crate::machines::name_of(s, machine);
    body = match &a.local {
        None if a.local_ask.is_some() => body.child(parts::state(
            th,
            Status::Running,
            &localized!(th, "Asking {name}", "Consultando a {name}"),
        )),
        None => body,
        Some(local) if local.is_empty() => body.child(
            text::para(
                th,
                localized!(
                    th,
                    "{name} has no logins of its own to bring over.",
                    "{name} no tiene sesiones propias que importar."
                ),
                text::UI,
            )
            .color(th.ink2),
        ),
        Some(local) => body
            .child(
                text::para(
                    th,
                    match local.len() {
                        1 => localized!(
                            th,
                            "FTLL found one OpenCode login on {name}.",
                            "FTLL encontró una sesión de OpenCode en {name}."
                        ),
                        n => localized!(
                            th,
                            "FTLL found {n} OpenCode logins on {name}.",
                            "FTLL encontró {n} sesiones de OpenCode en {name}."
                        ),
                    },
                    brand::BODY,
                )
                .color(th.ink2),
            )
            .child(
                col()
                    .key("import-list")
                    .w_full()
                    .gap(2.0)
                    .children(local.iter().map(|c| {
                        let picked = a.picked.contains(&c.id);
                        let provider = acc::provider_name(s, &c.integration);
                        let name = if c.kind == Kind::Oauth {
                            acc::subscription_name(&c.integration, provider.clone())
                        } else {
                            provider.clone()
                        };
                        let label = if c.label == provider || c.label == name || c.label.is_empty() {
                            name
                        } else {
                            format!("{name} · {}", c.label)
                        };
                        let mut detail = th.tr(acc::kind_words(c.kind)).to_owned();
                        if c.active {
                            detail.push_str(th.tr(", active there"));
                        }
                        let box_ = el()
                            .size(16.0, 16.0)
                            .radius(radius::CHIP)
                            .center()
                            .border(1.0, if picked { th.ink } else { th.line_strong })
                            .fill(if picked { th.ink } else { rune::Color::TRANSPARENT })
                            .children(picked.then(|| parts::glyph(parts::Glyph::Check, th.base)));
                        let r = row()
                            .key(format!("import-{}", c.id))
                            .role("checkbox")
                            .label(label.clone())
                            .checked(picked)
                            .w_full()
                            .px(space::X3)
                            .py(space::X2)
                            .gap(space::X3)
                            .radius(radius::CONTROL)
                            .center_y()
                            .child(box_)
                            .children(provider::mark(th, &c.integration, 28.))
                            .child(
                                col()
                                    .grow(1.0)
                                    .shrink()
                                    .min_w(0.0)
                                    .child(
                                        text::para(th, label, brand::geist(15., 480., 23.))
                                            .color(th.ink)
                                            .wrap_anywhere(),
                                    )
                                    .child(
                                        text::para(th, c.unsupported.clone().unwrap_or(detail), text::UI)
                                            .color(th.ink3),
                                    ),
                            );
                        if c.unsupported.is_some() {
                            r
                        } else {
                            let id = c.id.clone();
                            motion::hover(r.hit().focusable(true), th.hover)
                                .on_press(move |s: &mut State| s.toggle_import(&id))
                        }
                    })),
            )
            .child(
                text::para(
                    th,
                    localized!(
                        th,
                        "Your construct receives a copy. Your local sign-ins stay in place.",
                        "Tu constructo recibe una copia. Tus sesiones locales se conservan."
                    ),
                    text::UI,
                )
                .color(th.ink2),
            ),
    };
    body
}

/// The filled action's words for the path, and whether it can act now.
fn primary(s: &State) -> (String, bool) {
    let a = &s.settings.accounts;
    match a.path {
        Path::SignIn => (
            if s.onboarding.open {
                s.tr("Sign in").into()
            } else {
                localized!(s, "Open browser", "Abrir navegador")
            },
            acc::chosen_method(s).is_some(),
        ),
        Path::Key => (
            s.tr("Add key").into(),
            a.provider.is_some() && !a.key.text.trim().is_empty(),
        ),
        Path::Endpoint => (
            localized!(s, "Save endpoint", "Guardar endpoint"),
            !a.endpoint_name.text.trim().is_empty()
                && !a.endpoint_url.text.trim().is_empty()
                && !a.key.text.trim().is_empty(),
        ),
        Path::Import => match a.picked.len() {
            0 => (s.tr("Import").into(), false),
            1 => (localized!(s, "Import 1 account", "Importar 1 cuenta"), true),
            n => (localized!(s, "Import {n} accounts", "Importar {n} cuentas"), true),
        },
    }
}

/// The add sheet's body: the paths, the chosen one's form, its failure and its action. In a
/// sheet it has a title and Cancel; `inline` (onboarding) it sits in the step, whose foot has
/// the step's own filled action.
pub fn add_body(s: &State, th: &Theme, inline: bool) -> El {
    let a = &s.settings.accounts;
    let labels: Vec<&str> = Path::ALL.iter().map(|p| th.tr(p.label())).collect();
    let on = Path::ALL.iter().position(|p| *p == a.path).unwrap_or(0);
    let form = match a.path {
        Path::SignIn => sign_in_form(s, th),
        Path::Key => key_form(s, th),
        Path::Endpoint => endpoint_form(s, th),
        Path::Import => import_form(s, th),
    };
    let (label, ready) = primary(s);
    let busy = a.saving.is_some();
    // Inline, the step's foot owns ↵: the field's own Return still sends it.
    let act = parts::Button::new(label).tone(if inline { Tone::Secondary } else { Tone::Primary });
    let act = if inline {
        act
    } else {
        act.large().keys(Keys::Return)
    };
    let act = act
        .look(if busy {
            Look::Busy
        } else if ready {
            Look::Rest
        } else {
            Look::Disabled
        })
        .build(th)
        .key("account-submit")
        .on_press(|s: &mut State| {
            if acc_ready(s) {
                s.submit_account_sheet();
            }
        });
    if !inline {
        return sheets::add(s, th, form, act);
    }
    let actions = row().w_full().pt(space::X2).gap(space::X2).center_y().child(act);
    col()
        .key("account-inline")
        .role("group")
        .label(th.tr("Add an account"))
        .w_full()
        .gap(space::X4)
        .child(row().child(parts::segmented_with(
            th,
            "account-path",
            &labels,
            on,
            |s: &mut State, i| s.account_path(Path::ALL[i]),
        )))
        .child(form)
        .children(
            a.sheet_error
                .as_ref()
                .map(|e| super::view::failure(th, "account-sheet-error", e)),
        )
        .child(actions)
}

fn acc_ready(s: &State) -> bool {
    primary(s).1
}

// The manage sheet

fn manage(s: &State, th: &Theme, account: &Account, removing: bool) -> El {
    let provider = acc::provider_name(s, &account.integration);
    if removing {
        let body = match account.kind {
            Kind::Oauth => localized!(
                th,
                "Every machine forgets it now. Your {provider} subscription stays yours; sign out of it at {provider} too if you want.",
                "Se eliminará de todos los equipos. Tu suscripción a {provider} se conservará. Si quieres, cierra también la sesión en {provider}."
            ),
            Kind::Key | Kind::Endpoint => localized!(
                th,
                "Every machine forgets it now. FTLL can't revoke the key itself: revoke it at {provider} too.",
                "Se eliminará de todos los equipos. FTLL no puede revocar la clave. Revócala también en {provider}."
            ),
        };
        return col()
            .key("account-remove")
            .role("dialog")
            .label(localized!(th, "Remove {}", "Quitar {}", account.label))
            .w(size::DIALOG)
            .gap(space::X3)
            .child(
                text::para(
                    th,
                    localized!(th, "Remove {}?", "¿Quitar {}?", account.label),
                    text::TITLE,
                )
                .color(th.ink),
            )
            .child(text::para(th, body, text::READ).color(th.ink2))
            .children(
                s.settings
                    .accounts
                    .sheet_error
                    .as_ref()
                    .map(|e| super::view::failure(th, "account-sheet-error", e)),
            )
            .child(
                parts::sheet_actions(th)
                    .child(
                        theme::button_keys(
                            th,
                            "account-remove-cancel",
                            th.tr("Cancel"),
                            Tone::Quiet,
                            Keys::Text("esc"),
                        )
                        .on_press(|s: &mut State| s.ask_remove_account(false)),
                    )
                    .child(
                        parts::Button::new(th.tr("Remove"))
                            .tone(Tone::Secondary)
                            .look(if s.settings.accounts.saving.is_some() {
                                Look::Busy
                            } else {
                                Look::Rest
                            })
                            .build(th)
                            .key("account-remove-yes")
                            .on_press(State::remove_account),
                    ),
            );
    }
    let a = &s.settings.accounts;
    let label = localized!(th, "Account name", "Nombre de la cuenta");
    let name = labelled(
        th,
        &label,
        field(th, &a.rename, "account-rename", &label, th.tr("Name"), false)
            .on_edit(|s: &mut State| &mut s.settings.accounts.rename)
            .on_submit(|s: &mut State, _| s.submit_account_sheet()),
    );
    let fleet = acc::fleet_machines(s);
    let every = a.machines.is_empty();
    let goes = col()
        .w_full()
        .gap(space::X2)
        .child(
            row()
                .key("account-scope")
                .flex_wrap()
                .gap(space::X1)
                .child(
                    pill(th, "account-scope-all".into(), th.tr("Every machine"), every)
                        .on_press(|s: &mut State| s.toggle_account_machine(None)),
                )
                .children(fleet.iter().map(|(id, name)| {
                    let id = id.clone();
                    pill(th, format!("account-scope-{id}"), name, a.machines.contains(&id))
                        .on_press(move |s: &mut State| s.toggle_account_machine(Some(&id)))
                })),
        )
        .child(
            text::para(
                th,
                if every {
                    th.tr("Every machine gets it, those that join later too.")
                } else {
                    th.tr("Only these get it. Machines it leaves forget it.")
                },
                text::UI,
            )
            .color(th.ink3),
        );
    let id = account.id.clone();
    let active = col()
        .w_full()
        .gap(space::X2)
        .child(if account.active {
            text::para(
                th,
                localized!(
                    th,
                    "Agents use it for {provider} everywhere a machine doesn't choose another.",
                    "Los agentes la usarán para {provider} donde no se haya elegido otra."
                ),
                text::UI,
            )
            .key("account-active-note")
            .color(th.ink2)
        } else {
            let id = id.clone();
            row().child(
                theme::button(
                    th,
                    "account-activate-everywhere",
                    th.tr("Make active everywhere"),
                    Tone::Secondary,
                )
                .on_press(move |s: &mut State| s.activate_account(&id, Where::Everywhere)),
            )
        })
        .children((!account.machines.is_empty()).then(|| {
            col()
                .gap(space::X1)
                .child(text::line(th, th.tr("Or on one machine"), text::UI).color(th.ink3))
                .child(
                    row()
                        .key("account-active-on")
                        .flex_wrap()
                        .gap(space::X1)
                        .children(account.machines.iter().map(|m| {
                            let (id, machine) = (id.clone(), m.machine.clone());
                            pill(
                                th,
                                format!("account-active-on-{}", m.machine),
                                &crate::machines::name_of(s, &m.machine),
                                m.active,
                            )
                            .role("radio")
                            .on_press(move |s: &mut State| {
                                s.activate_account(
                                    &id,
                                    Where::Machine {
                                        machine: machine.clone(),
                                    },
                                )
                            })
                        })),
                )
        }));
    let title = localized!(th, "Manage account", "Gestionar cuenta");
    let allowed = localized!(th, "Allowed machines", "Equipos autorizados");
    let save = parts::Button::new(localized!(th, "Save changes", "Guardar cambios"))
        .tone(Tone::Primary)
        .large()
        .keys(Keys::Return)
        .look(if a.saving.is_some() {
            Look::Busy
        } else if a.rename.text.trim().is_empty() {
            Look::Disabled
        } else {
            Look::Rest
        })
        .build(th)
        .key("account-done")
        .on_press(State::submit_account_sheet);
    sheets::panel(th, "account-manage", title, State::close_account_sheet)
        .child(sheets::provider_line(th, &account.integration, &provider))
        .child(name)
        .child(labelled(th, &allowed, goes))
        .child(machine_details(s, th, account))
        .child(active)
        .children(
            a.sheet_error
                .as_ref()
                .map(|e| super::view::failure(th, "account-sheet-error", e)),
        )
        .child(
            sheets::actions()
                .child(
                    theme::button(th, "account-remove-ask", th.tr("Remove account"), Tone::Quiet)
                        .on_press(|s: &mut State| s.ask_remove_account(true)),
                )
                .child(el().grow(1.))
                .child(sheets::cancel(th))
                .child(save),
        )
}

/// The Accounts sheet open now, if one is.
pub fn sheet(s: &State, th: &Theme) -> Option<El> {
    match s.settings.accounts.sheet.as_ref()? {
        Sheet::Choose => Some(sheets::choose(s, th)),
        Sheet::Add => Some(add_body(s, th, false)),
        Sheet::Manage { id, removing, .. } => {
            let account = s.settings.accounts.account(id)?;
            Some(manage(s, th, account, *removing))
        }
    }
}
