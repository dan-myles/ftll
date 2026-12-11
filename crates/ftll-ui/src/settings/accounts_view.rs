//! The Accounts page and its sheets (`docs/BYOK.md` §4.4). A card per provider, a row per
//! account: its name, what kind it is, the active marker, how each machine's copy stands, and
//! what the user can do with it. The add sheet's body is also onboarding's "Connect an account"
//! step ([`add_body`] with `inline`).

use ftll_protocol::credential::{Account, Applied, Kind, Scope, State as Standing, Where};
use ftll_protocol::provider::Provider;
use rune::{El, TextEdit, col, el, row, text_input};

use super::accounts::{self as acc, Path, Sheet};
use crate::app::State;
use crate::theme::parts::{self, Keys, Look, Tone};
use crate::theme::{self, Status, Theme, glass, motion, radius, size, space, text};

/// The most providers the picker lists at once.
const LISTED: usize = 6;

// The page

pub fn page(s: &State, th: &Theme) -> Vec<El> {
    let a = &s.settings.accounts;
    let mut out = Vec::new();
    if let Some(error) = &a.error {
        out.push(super::view::failure(th, "accounts-error", error));
    }
    out.push(
        row()
            .key("accounts-actions")
            .gap(space::X2)
            .center_y()
            .child(
                theme::button(th, "account-add", "Add account", Tone::Secondary)
                    .on_press(|s: &mut State| s.add_account(Path::SignIn, None)),
            )
            .child(
                theme::button(th, "account-import", "Import from a machine", Tone::Quiet)
                    .on_press(|s: &mut State| s.add_account(Path::Import, None)),
            ),
    );
    let Some(list) = &a.list else {
        let words = if a.loading.is_some() {
            "Asking the commander"
        } else {
            "The commander hasn't answered"
        };
        out.push(super::view::card(
            th,
            "Accounts",
            vec![super::view::action_row(
                th,
                words,
                "Accounts show once it answers.",
                el(),
            )],
        ));
        return out;
    };
    if list.is_empty() {
        out.push(super::view::card(
            th,
            "Accounts",
            vec![super::view::action_row(
                th,
                "No accounts yet",
                "Sign in with a subscription, paste a key or connect an endpoint. Every machine gets it.",
                el(),
            )],
        ));
        return out;
    }
    let mut providers: Vec<(String, String)> = Vec::new();
    for account in list {
        if !providers.iter().any(|(id, _)| *id == account.integration) {
            providers.push((
                account.integration.clone(),
                acc::provider_name(s, &account.integration),
            ));
        }
    }
    providers.sort_by_key(|(_, name)| name.to_lowercase());
    for (id, name) in providers {
        let rows = list
            .iter()
            .filter(|a| a.integration == id)
            .map(|a| account_row(s, th, a))
            .collect();
        out.push(super::view::card(th, &name, rows).key(format!("accounts-{id}")));
    }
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
fn standing(account: &Account) -> (Option<Status>, Option<String>) {
    match &account.state {
        Standing::Ok => (None, None),
        Standing::Expiring => (
            None,
            Some("Its login expires soon; a machine will refresh it.".into()),
        ),
        Standing::NeedsSignIn { reason } => (
            Some(Status::Waiting),
            Some(if reason.is_empty() {
                "Needs signing in again.".into()
            } else {
                acc::sentence(reason)
            }),
        ),
        Standing::Rejected { reason } => (
            Some(Status::Failed),
            Some(format!("The provider refused it: {}", acc::clause(reason))),
        ),
    }
}

fn account_row(s: &State, th: &Theme, a: &Account) -> El {
    let id = a.id.clone();
    let (mark, said) = standing(a);
    let mut meta = vec![acc::kind_words(a.kind).to_owned()];
    if let Some(endpoint) = &a.endpoint {
        meta.push(endpoint.base_url.clone());
    }
    if let (Some(now), Some(used)) = (s.sidebar.clock, a.last_used_at) {
        meta.push(format!("used {} ago", crate::machines::ago(now, used)));
    }
    let title =
        row()
            .gap(space::X2)
            .center_y()
            .child(text::line(th, &a.label, text::UI_STRONG).color(th.ink))
            .children(a.active.then(|| {
                parts::chip(th, "Active", false, Look::Rest).key(format!("account-active-{}", a.id))
            }));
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
                name.push_str(", active here");
            }
            row()
                .key(format!("account-on-{}-{}", a.id, m.machine))
                .label(format!("{name}: {}", applied_words(&m.applied)))
                .gap(space::X1)
                .center_y()
                .child(parts::mark(th, status))
                .child(text::line(th, name, text::UI).color(th.ink2))
        }));
    let failures = a.machines.iter().filter_map(|m| match &m.applied {
        Applied::Failed { reason } => Some(
            text::para(
                th,
                format!(
                    "{} couldn't take it: {}",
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
    let again = matches!(a.state, Standing::NeedsSignIn { .. }).then(|| {
        let id = id.clone();
        theme::button(
            th,
            &format!("account-again-{}", a.id),
            "Sign in again",
            Tone::Secondary,
        )
        .on_press(move |s: &mut State| s.start_account_sign_in(Some(id.clone())))
    });
    let activate = (!a.active).then(|| {
        let id = id.clone();
        theme::button(
            th,
            &format!("account-activate-{}", a.id),
            "Make active",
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
            theme::button(th, &format!("account-manage-{}", a.id), "Manage", Tone::Quiet)
                .on_press(move |s: &mut State| s.manage_account(&id)),
        );
    // The name line carries the actions; what is said of it runs the card's width below.
    let head = row()
        .w_full()
        .min_h(size::CONTROL)
        .gap(space::X3)
        .center_y()
        .child(
            el().w(size::MARK)
                .center()
                .children(mark.map(|m| parts::mark(th, m))),
        )
        .child(title.grow(1.0).shrink().min_w(0.0))
        .child(actions);
    let details = col()
        .w_full()
        .pl(size::MARK + space::X3)
        .gap(space::X1)
        .child(
            text::clipped(th, meta.join(" · "), text::UI)
                .key(format!("account-meta-{}", a.id))
                .color(th.ink3)
                .w_full(),
        )
        .children(said.map(|w| {
            text::para(th, w, text::UI)
                .key(format!("account-state-{}", a.id))
                .color(th.ink2)
        }))
        .children((!a.machines.is_empty()).then_some(machines))
        .children(failures);
    col()
        .key(format!("account-{}", a.id))
        .w_full()
        .px(space::X5)
        .py(space::X3)
        .gap(space::X1)
        .child(head)
        .child(details)
}

fn applied_words(applied: &Applied) -> String {
    match applied {
        Applied::Applied => "has it".into(),
        Applied::Pending => "on its way".into(),
        Applied::Failed { reason } => format!("failed, {reason}"),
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
        .child(text::label(th, name).color(th.ink3))
        .child(input)
}

/// The key, as dots: never drawn, copied, kept in undo, read out or printed.
fn key_field(th: &Theme, edit: &TextEdit, placeholder: &str) -> El {
    labelled(
        th,
        "Key",
        field(th, edit, "account-key", "Key", placeholder, true)
            .secure()
            .on_edit(|s: &mut State| &mut s.settings.accounts.key)
            .on_submit(|s: &mut State, _| s.submit_account_sheet()),
    )
}

/// A row to choose, with the check on the chosen one.
fn choice(th: &Theme, key: String, chosen: bool, title: &str, detail: Option<String>) -> El {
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
    let a = &s.settings.accounts;
    if let Some(id) = &a.provider {
        return labelled(
            th,
            "Provider",
            row()
                .key("account-provider")
                .w_full()
                .min_h(size::CONTROL)
                .gap(space::X3)
                .center_y()
                .child(
                    text::line(th, acc::provider_name(s, id), text::READ_STRONG)
                        .color(th.ink)
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    theme::button(th, "account-provider-change", "Change", Tone::Quiet)
                        .on_press(|s: &mut State| s.pick_account_provider(None)),
                ),
        );
    }
    let all = candidates(s, path);
    if s.settings.providers.catalog.is_none() {
        let words = if s.settings.providers.loading.is_some() {
            "Asking OpenCode for its providers"
        } else {
            "OpenCode hasn't listed its providers"
        };
        return labelled(th, "Provider", parts::state(th, Status::Running, words));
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
            choice(th, format!("account-provider-{}", p.id), false, &p.name, detail)
                .on_press(move |s: &mut State| s.pick_account_provider(Some(&id)))
        }))
        .children((total > LISTED).then(|| {
            text::line(th, format!("{} more; type to find one", total - LISTED), text::UI)
                .color(th.ink3)
                .px(space::X3)
                .py(space::X1)
        }))
        .children((total == 0).then(|| {
            text::line(th, "No provider matches", text::UI)
                .color(th.ink3)
                .px(space::X3)
                .py(space::X1)
        }));
    labelled(
        th,
        "Provider",
        col().w_full().gap(space::X2).child(
            field(
                th,
                &a.filter,
                "account-filter",
                "Find a provider",
                "Find a provider",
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
            "How",
            col()
                .key("account-methods")
                .role("radiogroup")
                .w_full()
                .gap(2.0)
                .children(methods.iter().map(|m| {
                    let id = m.id.clone().unwrap_or_default();
                    let on = chosen.is_some_and(|c| c.id == m.id);
                    choice(th, format!("account-method-{id}"), on, &m.label, None)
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
        "Name (optional)",
        field(th, &a.label, "account-label", "Name", "Work, Personal", false)
            .on_edit(|s: &mut State| &mut s.settings.accounts.label)
            .on_submit(|s: &mut State, _| s.submit_account_sheet()),
    ))
    .child(
        text::para(
            th,
            format!(
                "{} runs the sign-in in a browser. The login then goes to every machine.",
                home_words(s)
            ),
            text::UI,
        )
        .color(th.ink3),
    )
}

/// "OpenCode on studio", the machine that runs a sign-in.
fn home_words(s: &State) -> String {
    match crate::machines::home(s) {
        Some(home) => format!("OpenCode on {}", crate::machines::name_of(s, home)),
        None => "OpenCode on the commander's machine".into(),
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
                "Name (optional)",
                field(th, &a.label, "account-label", "Name", &format!("{name} key"), false)
                    .on_edit(|s: &mut State| &mut s.settings.accounts.label)
                    .on_submit(|s: &mut State, _| s.submit_account_sheet()),
            ))
            .child(key_field(th, &a.key, &format!("Paste the {name} key")))
            .child(
                text::para(
                    th,
                    format!(
                        "A machine checks it with {name} before the commander keeps it. FTLL never shows it again."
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
            "Name",
            field(
                th,
                &a.endpoint_name,
                "endpoint-name",
                "Name",
                "Company gateway",
                false,
            )
            .on_edit(|s: &mut State| &mut s.settings.accounts.endpoint_name),
        ))
        .child(labelled(
            th,
            "Base URL",
            field(
                th,
                &a.endpoint_url,
                "endpoint-url",
                "Base URL",
                "https://gateway.example.com/v1",
                true,
            )
            .on_edit(|s: &mut State| &mut s.settings.accounts.endpoint_url),
        ))
        .child(key_field(th, &a.key, "Paste the endpoint's key"))
        .child(labelled(
            th,
            "Models (optional)",
            field(
                th,
                &a.endpoint_models,
                "endpoint-models",
                "Models",
                "Leave empty to ask the endpoint",
                true,
            )
            .on_edit(|s: &mut State| &mut s.settings.accounts.endpoint_models)
            .on_submit(|s: &mut State, _| s.submit_account_sheet()),
        ))
        .child(
            text::para(
                th,
                if name.is_empty() {
                    "Any OpenAI-compatible server: a gateway, a router or one on your network.".to_owned()
                } else {
                    format!("Agents name its models {id}/model.")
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
        .child(text::label(th, "From").color(th.ink3))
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
                "Logins already in a machine's OpenCode come over as accounts every machine gets.",
                text::UI,
            )
            .color(th.ink3),
        );
    };
    let name = crate::machines::name_of(s, machine);
    body = match &a.local {
        None if a.local_ask.is_some() => {
            body.child(parts::state(th, Status::Running, &format!("Asking {name}")))
        }
        None => body,
        Some(local) if local.is_empty() => body.child(
            text::para(
                th,
                format!("{name} has no logins of its own to bring over."),
                text::UI,
            )
            .color(th.ink2),
        ),
        Some(local) => body.child(
            col()
                .key("import-list")
                .w_full()
                .gap(2.0)
                .children(local.iter().map(|c| {
                    let picked = a.picked.contains(&c.id);
                    let mut detail = format!(
                        "{}, {}",
                        acc::provider_name(s, &c.integration),
                        acc::kind_words(c.kind)
                    );
                    if c.active {
                        detail.push_str(", active there");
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
                        .label(c.label.clone())
                        .checked(picked)
                        .w_full()
                        .px(space::X3)
                        .py(space::X2)
                        .gap(space::X3)
                        .radius(radius::CONTROL)
                        .child(box_)
                        .child(
                            col()
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .child(text::line(th, &c.label, text::UI_STRONG).color(th.ink))
                                .child(
                                    text::para(th, c.unsupported.clone().unwrap_or(detail), text::UI)
                                        .color(th.ink3),
                                ),
                        );
                    if c.unsupported.is_some() {
                        r
                    } else {
                        let id = c.id.clone();
                        motion::hover(r.hit(), th.hover).on_press(move |s: &mut State| s.toggle_import(&id))
                    }
                })),
        ),
    };
    body
}

/// The filled action's words for the path, and whether it can act now.
fn primary(s: &State) -> (String, bool) {
    let a = &s.settings.accounts;
    match a.path {
        Path::SignIn => ("Sign in".into(), a.provider.is_some()),
        Path::Key => (
            "Add key".into(),
            a.provider.is_some() && !a.key.text.trim().is_empty(),
        ),
        Path::Endpoint => (
            "Add endpoint".into(),
            !a.endpoint_name.text.trim().is_empty() && !a.key.text.trim().is_empty(),
        ),
        Path::Import => match a.picked.len() {
            0 => ("Import".into(), false),
            1 => ("Import 1 login".into(), true),
            n => (format!("Import {n} logins"), true),
        },
    }
}

/// The add sheet's body: the paths, the chosen one's form, its failure and its action. In a
/// sheet it has a title and Cancel; `inline` (onboarding) it sits in the step, whose foot has
/// the step's own filled action.
pub fn add_body(s: &State, th: &Theme, inline: bool) -> El {
    let a = &s.settings.accounts;
    let labels: Vec<&str> = Path::ALL.iter().map(|p| p.label()).collect();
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
    let act = if inline { act } else { act.keys(Keys::Return) };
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
    let mut actions = row().w_full().pt(space::X2).gap(space::X2).center_y().child(act);
    if !inline {
        actions = actions.child(
            theme::button_keys(th, "account-cancel", "Cancel", Tone::Quiet, Keys::Text("esc"))
                .on_press(State::close_account_sheet),
        );
    }
    let mut body = col()
        .key(if inline { "account-inline" } else { "account-sheet" })
        .role(if inline { "group" } else { "dialog" })
        .label("Add an account")
        .w(if inline { 0.0 } else { size::DIALOG })
        .gap(space::X4);
    if inline {
        body = body.w_full();
    } else {
        body = body
            .child(text::line(th, "Add an account", text::TITLE).color(th.ink))
            .child(
                text::para(
                    th,
                    "The commander keeps it and gives it to every machine you add.",
                    text::UI,
                )
                .color(th.ink3),
            );
    }
    body.child(row().child(parts::segmented_with(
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
            Kind::Oauth => format!(
                "Every machine forgets it now. Your {provider} subscription stays yours; sign out of it at {provider} too if you want."
            ),
            Kind::Key | Kind::Endpoint => format!(
                "Every machine forgets it now. FTLL can't revoke the key itself: revoke it at {provider} too."
            ),
        };
        return col()
            .key("account-remove")
            .role("dialog")
            .label(format!("Remove {}", account.label))
            .w(size::DIALOG)
            .gap(space::X3)
            .child(text::para(th, format!("Remove {}?", account.label), text::TITLE).color(th.ink))
            .child(text::para(th, body, text::READ).color(th.ink2))
            .children(
                s.settings
                    .accounts
                    .sheet_error
                    .as_ref()
                    .map(|e| super::view::failure(th, "account-sheet-error", e)),
            )
            .child(
                row()
                    .w_full()
                    .pt(space::X3)
                    .gap(space::X2)
                    .justify_end()
                    .child(
                        theme::button_keys(
                            th,
                            "account-remove-cancel",
                            "Cancel",
                            Tone::Quiet,
                            Keys::Text("esc"),
                        )
                        .on_press(|s: &mut State| s.ask_remove_account(false)),
                    )
                    .child(
                        parts::Button::new("Remove")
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
    let renamed = a.rename.text.trim() != account.label && !a.rename.text.trim().is_empty();
    let name = row()
        .w_full()
        .gap(space::X2)
        .center_y()
        .child(
            field(th, &a.rename, "account-rename", "Name", "Name", false)
                .grow(1.0)
                .shrink()
                .w(0.0)
                .on_edit(|s: &mut State| &mut s.settings.accounts.rename)
                .on_submit(|s: &mut State, _| s.rename_account()),
        )
        .children(renamed.then(|| {
            theme::button(th, "account-rename-save", "Rename", Tone::Secondary)
                .on_press(State::rename_account)
        }));
    let fleet = acc::fleet_machines(s);
    let every = a.machines.is_empty();
    let scope_now: Vec<_> = match &account.scope {
        Scope::All => Vec::new(),
        Scope::Machines { machines } => machines.clone(),
    };
    let mut edited: Vec<_> = a.machines.iter().cloned().collect();
    edited.sort();
    let mut was = scope_now.clone();
    was.sort();
    let goes = col()
        .w_full()
        .gap(space::X2)
        .child(
            row()
                .key("account-scope")
                .flex_wrap()
                .gap(space::X1)
                .child(
                    pill(th, "account-scope-all".into(), "Every machine", every)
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
                    "Every machine gets it, those that join later too."
                } else {
                    "Only these get it. Machines it leaves forget it."
                },
                text::UI,
            )
            .color(th.ink3),
        )
        .children((edited != was).then(|| {
            row().child(
                theme::button(th, "account-scope-save", "Save machines", Tone::Secondary)
                    .on_press(State::save_account_machines),
            )
        }));
    let id = account.id.clone();
    let active = col()
        .w_full()
        .gap(space::X2)
        .child(if account.active {
            text::para(
                th,
                format!("Agents use it for {provider} everywhere a machine doesn't choose another."),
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
                    "Make active everywhere",
                    Tone::Secondary,
                )
                .on_press(move |s: &mut State| s.activate_account(&id, Where::Everywhere)),
            )
        })
        .children((!account.machines.is_empty()).then(|| {
            col()
                .gap(space::X1)
                .child(text::line(th, "Or on one machine", text::UI).color(th.ink3))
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
    let section = |name: &str, content: El| {
        col()
            .w_full()
            .gap(space::X2)
            .pt(space::X4)
            .border_sides(glass::TOP, th.line)
            .child(text::label(th, name).color(th.ink3))
            .child(content)
    };
    col()
        .key("account-manage")
        .role("dialog")
        .label(account.label.clone())
        .w(size::DIALOG)
        .gap(space::X4)
        .child(
            col()
                .gap(space::X1)
                .child(text::line(th, &account.label, text::TITLE).color(th.ink))
                .child(
                    text::line(
                        th,
                        format!("{provider}, {}", acc::kind_noun(account.kind)),
                        text::UI,
                    )
                    .color(th.ink3),
                ),
        )
        .child(section("Name", name))
        .child(section("Goes to", goes))
        .child(section("Active", active))
        .children(
            a.sheet_error
                .as_ref()
                .map(|e| super::view::failure(th, "account-sheet-error", e)),
        )
        .child(
            row()
                .w_full()
                .pt(space::X2)
                .gap(space::X2)
                .center_y()
                .child(
                    theme::button(th, "account-remove-ask", "Remove account", Tone::Quiet)
                        .on_press(|s: &mut State| s.ask_remove_account(true)),
                )
                .child(el().grow(1.0))
                .child(
                    theme::button_keys(th, "account-done", "Done", Tone::Primary, Keys::Return)
                        .on_press(State::close_account_sheet),
                ),
        )
}

/// The Accounts sheet open now, if one is.
pub fn sheet(s: &State, th: &Theme) -> Option<El> {
    match s.settings.accounts.sheet.as_ref()? {
        Sheet::Add => Some(add_body(s, th, false)),
        Sheet::Manage { id, removing } => {
            let account = s.settings.accounts.account(id)?;
            Some(manage(s, th, account, *removing))
        }
    }
}
