//! The Accounts dialogs. The method picker comes before any provider request.
use super::*;
use crate::settings::providers::{self, Flow, Step};
use crate::theme::icon;
use rune::Tx;

pub(super) fn panel(th: &Theme, key: &'static str, title: String, close: fn(&mut State)) -> El {
    col()
        .key(key)
        .role("dialog")
        .label(title.clone())
        // The shared sheet already supplies 24 pt of the 28 pt inset.
        .w(500.)
        .padding(4.)
        .gap(21.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.)
                .child(
                    text::para(th, title, text::IMAGE_TITLE)
                        .color(th.ink)
                        .grow(1.)
                        .min_w(0.),
                )
                .child(
                    parts::icon_button(th, &icon::X, th.tr("Close"))
                        .key(format!("{key}-dismiss"))
                        .on_press(close),
                ),
        )
}

pub(super) fn actions() -> El {
    row().w_full().flex_wrap().gap(12.).center_y().justify_end()
}

fn primary_button(th: &Theme, key: &'static str, title: String) -> El {
    parts::Button::new(title)
        .tone(Tone::Primary)
        .large()
        .keys(Keys::Return)
        .build(th)
        .key(key)
}

pub(super) fn cancel(th: &Theme) -> El {
    parts::Button::new(th.tr("Cancel"))
        .tone(Tone::Quiet)
        .large()
        .build(th)
        .key("account-cancel")
        .on_press(State::close_account_sheet)
}

pub(super) fn choose(s: &State, th: &Theme) -> El {
    let items = [
        (
            Path::SignIn,
            &icon::GLOBE,
            localized!(
                th,
                "Sign in with a subscription",
                "Iniciar sesión con una suscripción"
            ),
            localized!(th, "Continue in a browser", "Continuar en el navegador"),
        ),
        (
            Path::Key,
            &icon::SHIELD,
            localized!(th, "Paste an API key", "Pegar una clave de API"),
            localized!(
                th,
                "Store a key in your construct’s vault",
                "Guardar una clave en la bóveda del constructo"
            ),
        ),
        (
            Path::Endpoint,
            &icon::SERVER,
            localized!(th, "Add an endpoint", "Añadir un endpoint"),
            localized!(
                th,
                "Connect a company gateway",
                "Conectar una pasarela de empresa"
            ),
        ),
        (
            Path::Import,
            &icon::DOWNLOAD,
            localized!(th, "Import accounts", "Importar cuentas"),
            localized!(
                th,
                "Find local OpenCode logins",
                "Buscar sesiones locales de OpenCode"
            ),
        ),
    ];
    let choices = col()
        .w_full()
        .role("radiogroup")
        .gap(12.)
        .children(items.into_iter().map(|(path, glyph, title, detail)| {
            let on = path == s.settings.accounts.path;
            let item = row()
                .key(format!("account-path-{}", path.label()))
                .w_full()
                .gap(12.)
                .px(12.)
                .py(10.)
                .center_y()
                .radius(brand::RADIUS_CARD)
                .role("radio")
                .checked(on)
                .label(format!("{title}. {detail}"))
                .focusable(true)
                .hit()
                .child(rune::icon(glyph, icon::QUERY).color(if on { th.ink } else { th.ink2 }))
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .gap(1.)
                        .child(text::para(th, title, brand::geist(15., 480., 23.)).color(th.ink))
                        .child(text::para(th, detail, brand::geist(13., 400., 20.)).color(th.ink2)),
                );
            let item = if on {
                item.fill(brand::palette(th).input)
            } else {
                motion::hover(item, th.hover)
            };
            item.on_press(move |s: &mut State| s.settings.accounts.path = path)
        }));
    panel(
        th,
        "account-choose",
        th.tr("Add an account").into(),
        State::close_account_sheet,
    )
    .child(choices)
    .child(
        actions().child(cancel(th)).child(
            primary_button(th, "account-continue", th.tr("Continue").into())
                .on_press(State::submit_account_sheet),
        ),
    )
}

pub(super) fn add(s: &State, th: &Theme, form: El, submit: El) -> El {
    let a = &s.settings.accounts;
    let title = match a.path {
        Path::SignIn => match a.provider.as_deref() {
            Some(id) => {
                let name = acc::subscription_name(id, acc::provider_name(s, id));
                localized!(th, "Sign in to use {name}", "Inicia sesión para usar {name}")
            }
            None => localized!(
                th,
                "Sign in with a subscription",
                "Iniciar sesión con una suscripción"
            ),
        },
        Path::Key => localized!(th, "Add an API key", "Añadir una clave de API"),
        Path::Endpoint => localized!(th, "Add an endpoint", "Añadir un endpoint"),
        Path::Import => localized!(th, "Import local accounts", "Importar cuentas locales"),
    };
    let picking = matches!(a.path, Path::SignIn | Path::Key) && a.provider.is_none();
    panel(th, "account-sheet", title, State::close_account_sheet)
        .child(form)
        .children(
            a.sheet_error
                .as_ref()
                .map(|e| crate::settings::view::failure(th, "account-sheet-error", e)),
        )
        .child(actions().child(cancel(th)).children((!picking).then_some(submit)))
}

pub(super) fn provider_line(th: &Theme, id: &str, name: &str) -> El {
    row()
        .w_full()
        .gap(12.)
        .center_y()
        .children(provider::mark(th, id, 36.))
        .child(
            text::para(th, name, brand::geist(16., 500., 22.))
                .color(th.ink)
                .grow(1.)
                .min_w(0.)
                .wrap_anywhere(),
        )
}

fn description(th: &Theme, words: String) -> El {
    text::para(th, words, brand::geist(15., 400., 23.))
        .color(th.ink2)
        .wrap_anywhere()
}

fn signal(th: &Theme, words: String) -> El {
    row()
        .w_full()
        .gap(12.)
        .center_y()
        .child(parts::lamp(th, parts::Lamp::Signal, 7.))
        .child(description(th, words).grow(1.).min_w(0.))
}

pub(crate) fn sign_in(s: &State, th: &Theme, flow: &Flow) -> El {
    let title = match &flow.step {
        Step::Starting => localized!(th, "Starting sign-in", "Iniciando sesión"),
        Step::Waiting(login) if login.paste => localized!(
            th,
            "Paste the sign-in response",
            "Pega la respuesta de inicio de sesión"
        ),
        Step::Waiting(_) => localized!(th, "Finish in your browser", "Termina en el navegador"),
        Step::Done => localized!(th, "Account connected", "Cuenta conectada"),
        Step::Failed(_) => localized!(th, "Sign-in failed", "Error al iniciar sesión"),
        Step::Expired => localized!(th, "Sign-in expired", "El inicio de sesión ha caducado"),
    };
    let body = panel(th, "sign-in", title, State::close_sign_in).child(provider_line(
        th,
        &flow.provider,
        &flow.name,
    ));
    let close =
        |label: &str| theme::button(th, "sign-in-close", label, Tone::Quiet).on_press(State::close_sign_in);
    let provider = &flow.name;
    match &flow.step {
        Step::Starting => body
            .child(signal(
                th,
                localized!(
                    th,
                    "Requesting sign-in details…",
                    "Solicitando datos de inicio de sesión…"
                ),
            ))
            .child(
                actions().child(
                    primary_button(
                        th,
                        "sign-in-close",
                        localized!(th, "Cancel sign-in", "Cancelar inicio de sesión"),
                    )
                    .on_press(State::close_sign_in),
                ),
            ),
        Step::Waiting(login) => {
            let local = providers::is_local(s, flow);
            let mut body = body;
            if let Some(code) = &login.code {
                let code = code.clone();
                body=body.child(description(th,localized!(th,"Enter the code in the {provider} sign-in window. Return to FTLL when you’re done.","Escribe el código en la ventana de {provider}. Vuelve a FTLL cuando termines.")))
                    .child(row().w_full().center_y().gap(12.).px(16.).py(14.).fill(th.well).radius(brand::RADIUS_CARD)
                        .child(text::para(th,code.clone(),brand::mono(20.,500.,28.)).key("sign-in-code").color(th.ink).grow(1.).min_w(0.).wrap_anywhere())
                        .child(theme::button(th,"sign-in-copy",&localized!(th,"Copy code","Copiar código"),Tone::Secondary)
                            .on_press_tx(move |_:&mut State,tx:&mut Tx|tx.copy(code.clone()))));
            } else if !login.instructions.is_empty() {
                body = body.child(description(th, login.instructions.clone()));
            }
            if !login.url.is_empty() && (!local || flow.open_failed) {
                let url = login.url.clone();
                body = body.child(
                    row()
                        .w_full()
                        .gap(12.)
                        .center_y()
                        .child(
                            text::para(th, &url, text::CODE)
                                .key("sign-in-url")
                                .color(th.ink2)
                                .min_w(0.)
                                .grow(1.)
                                .wrap_anywhere(),
                        )
                        .child(
                            theme::button(
                                th,
                                "sign-in-copy-link",
                                &localized!(th, "Copy link", "Copiar enlace"),
                                Tone::Secondary,
                            )
                            .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(url.clone())),
                        ),
                );
            }
            if flow.open_failed {
                body = body.child(crate::settings::view::failure(
                    th,
                    "sign-in-open-failed",
                    th.tr("The browser didn't open. Copy the address instead."),
                ));
            }
            let mut buttons = actions().child(close(th.tr("Cancel")));
            if local && !login.url.is_empty() {
                let label = localized!(th, "Reopen browser", "Volver a abrir el navegador");
                let open = if login.paste {
                    theme::button(th, "sign-in-open", &label, Tone::Secondary)
                } else {
                    primary_button(th, "sign-in-open", label)
                };
                buttons = buttons.child(open.on_press_tx(State::open_sign_in_page));
            }
            if login.paste {
                let label = localized!(th, "Response", "Respuesta");
                let hint = localized!(
                    th,
                    "Paste the response from the browser",
                    "Pega la respuesta del navegador"
                );
                body = body
                    .child(labelled(
                        th,
                        &label,
                        field(th, &flow.code, "sign-in-paste", &label, &hint, true)
                            .secure()
                            .on_edit_opt(|s: &mut State| {
                                Some(&mut s.settings.providers.sign_in.as_mut()?.code)
                            })
                            .on_submit(|s: &mut State, _| s.submit_sign_in_code()),
                    ))
                    .child(description(
                        th,
                        localized!(
                            th,
                            "This response is used once to finish signing in.",
                            "Esta respuesta se usa una sola vez para completar el inicio de sesión."
                        ),
                    ));
                buttons = buttons.child(
                    parts::Button::new(localized!(th, "Finish sign-in", "Completar inicio de sesión"))
                        .tone(Tone::Primary)
                        .large()
                        .keys(Keys::Return)
                        .look(if flow.request.is_some() {
                            Look::Busy
                        } else if flow.code.text.trim().is_empty() {
                            Look::Disabled
                        } else {
                            Look::Rest
                        })
                        .build(th)
                        .key("sign-in-finish")
                        .on_press(State::submit_sign_in_code),
                );
            } else {
                body = body.child(signal(
                    th,
                    localized!(th, "Waiting for {provider}…", "Esperando a {provider}…"),
                ));
            }
            body.child(buttons)
        }
        Step::Done => {
            let mut title = acc::subscription_name(&flow.provider, flow.name.clone());
            let mut restricted = false;
            if let Some(ftll_protocol::credential::Command::SignIn { account, label, .. }) = &flow.start {
                if let Some(login) = account.as_ref().and_then(|id| s.settings.accounts.account(id)) {
                    title = acc::login_label(s, login);
                    restricted = login.scope != ftll_protocol::credential::Scope::All;
                } else if let Some(label) = label {
                    title = format!("{title} · {label}");
                }
            }
            let detail = if restricted {
                localized!(
                    th,
                    "Available on the machines you allow.",
                    "Disponible en los equipos que permitas."
                )
            } else {
                localized!(th, "Available across your fleet.", "Disponible en toda la flota.")
            };
            body.child(
                row()
                    .key("sign-in-done")
                    .w_full()
                    .center_y()
                    .gap(12.)
                    .child(parts::lamp(th, parts::Lamp::Live, 7.))
                    .child(
                        col()
                            .grow(1.)
                            .min_w(0.)
                            .gap(3.)
                            .child(
                                text::para(th, title, brand::geist(16., 500., 22.))
                                    .color(th.ink)
                                    .wrap_anywhere(),
                            )
                            .child(description(th, detail)),
                    ),
            )
            .child(actions().child(
                primary_button(th, "sign-in-close", th.tr("Done").into()).on_press(State::close_sign_in),
            ))
        }
        Step::Expired | Step::Failed(_) => {
            let body = if let Step::Failed(why) = &flow.step {
                body.child(crate::settings::view::failure(th, "sign-in-failed", why))
            } else {
                body.child(signal(
                    th,
                    localized!(
                        th,
                        "The browser didn’t finish in time.",
                        "El navegador no terminó a tiempo."
                    ),
                ))
                .child(description(
                    th,
                    localized!(
                        th,
                        "Start a new sign-in to get a fresh code.",
                        "Inicia sesión otra vez para obtener un código nuevo."
                    ),
                ))
            };
            body.child(
                actions()
                    .child(close(th.tr("Cancel")))
                    .children(flow.start.is_some().then(|| {
                        primary_button(th, "sign-in-again", th.tr("Try again").into())
                            .on_press(State::retry_sign_in)
                    })),
            )
        }
    }
}
