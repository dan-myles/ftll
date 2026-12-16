//! Publish a checkout through the Construct. Hook review is a separate, explicit decision.

use ftll_design::theme::{
    brand::{self, geist, palette},
    onboarding,
};
use ftll_protocol::git::{HookChoice, PushHooks};
use rune::{El, ScrollSpec, Tx, col, el, row, text_input};

use super::{Owners, Publish, view::error_line};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{
    self, Theme, glass, icon, motion,
    parts::{self, Tone},
    radius, space, text,
};

pub(super) fn sheet(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    let d = s.create.publish.as_ref()?;
    let (key, title, body, action) = if let Some(url) = &d.url {
        (
            "publish-done",
            localized!(th, "Published to GitHub", "Publicado en GitHub"),
            result(th, d, url),
            onboarding::primary(th, th.tr("Open on GitHub").into(), true, true)
                .key("publish-open")
                .on_press_tx(open),
        )
    } else if let Some(hooks) = &d.hooks {
        let title = if hooks.names.len() == 1 {
            localized!(th, "Review the pre-push hook", "Revisa el hook pre-push")
        } else {
            localized!(th, "Review the push hooks", "Revisa los hooks de envío")
        };
        let label = if hooks.names.len() == 1 {
            localized!(th, "Run hook and publish", "Ejecutar hook y publicar")
        } else {
            localized!(th, "Run hooks and publish", "Ejecutar hooks y publicar")
        };
        (
            "publish-hooks",
            title,
            review(s, th, d, hooks),
            onboarding::primary(th, label, d.ready(), true)
                .key("git-hook-allow")
                .on_press(State::approve_publish),
        )
    } else {
        let label = if d.sending.is_some() {
            localized!(th, "Publishing…", "Publicando…")
        } else {
            th.tr("Publish").into()
        };
        (
            "publish",
            th.tr("Publish to GitHub").to_owned(),
            form(s, th, d),
            onboarding::primary(th, label, d.ready(), true)
                .key("publish-go")
                .on_press(State::submit_publish),
        )
    };
    let cancel = if d.url.is_some() {
        "publish-close"
    } else {
        "publish-cancel"
    };
    Some(motion::screen(
        col()
            .key(key)
            .role("dialog")
            .label(title.clone())
            .w((window.0 - 80.).min(552. - 2. * space::X6))
            .padding(space::X1)
            .gap(21.)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(space::X3)
                    .child(
                        text::clipped(th, title, text::IMAGE_TITLE)
                            .color(th.ink)
                            .grow(1.)
                            .shrink(),
                    )
                    .child(
                        parts::icon_button(th, &icon::X, th.tr("Close"))
                            .key("publish-dismiss")
                            .on_press(State::close_new_publish),
                    ),
            )
            .child(
                col()
                    .w_full()
                    .max_h((window.1 - 215.).max(100.))
                    .scroll(ScrollSpec { stick_bottom: false })
                    .child(body),
            )
            .child(
                row()
                    .w_full()
                    .center_y()
                    .justify_end()
                    .gap(9.)
                    .pt(18.)
                    .border_sides(glass::TOP, palette(th).border)
                    .child(
                        theme::button(th, cancel, th.tr("Cancel"), Tone::Quiet)
                            .on_press(State::close_new_publish),
                    )
                    .child(action),
            ),
    ))
}

pub(super) fn open(s: &mut State, tx: &mut Tx) {
    if let Some(url) = s.create.publish.as_ref().and_then(|d| d.url.as_ref()) {
        let _ = tx.open_url(url);
        s.close_new_publish();
    }
}

fn field(th: &Theme) -> El {
    row()
        .w_full()
        .center_y()
        .min_h(44.)
        .px(14.)
        .gap(space::X3)
        .radius(brand::RADIUS_FIELD)
        .fill(th.well)
        .border(1., palette(th).input)
}

fn labelled(th: &Theme, label: String, field: El) -> El {
    col()
        .w_full()
        .gap(space::X2)
        .child(text::line(th, label, geist(14., 500., 21.)).color(th.ink))
        .child(field)
}

fn form(s: &State, th: &Theme, d: &Publish) -> El {
    let label = localized!(th, "Repository name", "Nombre del repositorio");
    let style = geist(14., 400., 22.);
    let name = if d.sending.is_some() {
        text::clipped(th, d.name.text.clone(), style)
            .color(th.ink)
            .shrink()
    } else {
        text_input(&d.name, th.text(style))
            .key("publish-name")
            .label(label.clone())
            .placeholder("name or owner/name", th.ink3)
            .color(th.ink)
            .grow(1.)
            .shrink()
            .w(0.)
            .py(11.)
            .single_line()
            .on_edit(|s: &mut State| match &mut s.create.publish {
                Some(d) => &mut d.name,
                None => &mut s.git.scratch,
            })
            .on_submit(|s: &mut State, _| s.submit_publish())
    };
    let style = geist(13., 500., 18.);
    let choices = [(true, th.tr("Private")), (false, th.tr("Public"))];
    let width = choices
        .iter()
        .map(|(_, label)| rune::text::measure(label, &[], th.text(style), None).0 + 2. * space::X3)
        .fold(98., f32::max);
    let mut visibility = row()
        .key("publish-visibility")
        .role("radiogroup")
        .label(th.tr("Visibility"))
        .padding(3.)
        .radius(brand::RADIUS_FIELD)
        .fill(th.well)
        .border(1., palette(th).input);
    visibility = visibility.child(
        el().key("publish-selection")
            .absolute(if d.private { 3. } else { 3. + width }, 3.)
            .size(width, 28.)
            .radius(radius::CHECKBOX)
            .fill(palette(th).input)
            .motion(motion::SNAP),
    );
    for (private, label) in choices {
        let selected = private == d.private;
        let button = row()
            .key(format!("publish-private-{label}"))
            .role("radio")
            .label(label)
            .checked(selected)
            .focusable(true)
            .disabled(d.sending.is_some())
            .w(width)
            .h(28.)
            .px(space::X3)
            .center()
            .radius(radius::CHECKBOX)
            .child(text::line(th, label, style).color(if selected { th.ink } else { th.ink2 }))
            .on_press(move |s: &mut State| s.set_publish_private(private));
        visibility = visibility.child(if selected {
            button
        } else {
            motion::hover(button, th.hover)
        });
    }
    col()
        .w_full()
        .gap(21.)
        .child(labelled(th, label, field(th).child(name)))
        .child(labelled(
            th,
            localized!(th, "Owner", "Propietario"),
            owners(th, d),
        ))
        .child(row().w_full().child(visibility))
        .children(matches!(d.owners, Owners::Known { .. }).then(|| {
            text::para(th, summary(s, th, d), text::ACTIVITY)
                .wrap_anywhere()
                .key("publish-summary")
                .color(th.ink2)
        }))
        .children(error_line(th, "publish-error", d.error.as_ref()))
}

fn owners(th: &Theme, d: &Publish) -> El {
    let (login, orgs) = match &d.owners {
        Owners::Unavailable(why) => {
            return motion::screen(parts::failure(th, why.clone()).key("publish-under-missing"));
        }
        Owners::Asking(_) => {
            return motion::screen(
                field(th).key("publish-under-asking").child(
                    text::line(
                        th,
                        localized!(th, "Checking GitHub sign-in…", "Comprobando la cuenta de GitHub…"),
                        text::ACTIVITY,
                    )
                    .color(th.ink2),
                ),
            );
        }
        Owners::Known { login, orgs } => (login, orgs),
    };
    let owner = d.owner_name().unwrap_or_default();
    let mut chooser = col().w_full().gap(space::X1).child(motion::hover(
        field(th)
            .key("publish-owner-toggle")
            .hit()
            .role("button")
            .label(owner.to_owned())
            .focusable(true)
            .disabled(d.sending.is_some())
            .child(
                text::clipped(th, owner.to_owned(), geist(14., 400., 22.))
                    .key(format!("publish-owner-{owner}"))
                    .color(th.ink)
                    .grow(1.)
                    .shrink(),
            )
            .child(icon::small(&icon::CHEVRON_DOWN, th.ink2))
            .on_press(|s: &mut State| {
                if let Some(d) = &mut s.create.publish
                    && d.sending.is_none()
                {
                    d.choosing_owner = !d.choosing_owner;
                }
            }),
        th.hover,
    ));
    if d.choosing_owner {
        let mut list = col()
            .key("publish-owner-options")
            .fill(th.well)
            .radius(brand::RADIUS_FIELD)
            .w_full()
            .on_escape(|s: &mut State, _| {
                if let Some(d) = &mut s.create.publish {
                    d.choosing_owner = false;
                }
            })
            .max_h(160.)
            .scroll(ScrollSpec { stick_bottom: false });
        for account in login.iter().chain(orgs) {
            let pick = (Some(account) != login.as_ref()).then(|| account.clone());
            let key = if account == owner {
                "publish-selected-owner".into()
            } else {
                format!("publish-owner-{account}")
            };
            let item = row()
                .key(key)
                .role("button")
                .label(account.clone())
                .a11y_selected(account == owner)
                .focusable(true)
                .hit()
                .w_full()
                .h(32.)
                .px(14.)
                .center_y()
                .radius(brand::RADIUS_CARD)
                .child(
                    text::clipped(th, account.clone(), text::ACTIVITY)
                        .grow(1.)
                        .shrink()
                        .color(th.ink),
                )
                .children((account == owner).then(|| icon::small(&icon::CHECK, th.ink)))
                .on_press(move |s: &mut State| s.set_publish_owner(pick.clone()));
            list = list.child(motion::hover(item, th.hover));
        }
        chooser = chooser.child(motion::appear(list));
    }
    motion::screen(chooser.key("publish-under"))
}

// Identical paths on two machines do not establish which one the Construct routed to.
fn source_machine<'a>(s: &'a State, d: &Publish) -> Option<&'a str> {
    let project = s.store.shell.projects.iter().find(|p| p.id == d.project)?;
    let mut matches = project.checkouts.iter().filter(|c| c.path == project.path);
    let checkout = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    Some(
        crate::machines::machine(s, &checkout.machine)?
            .machine
            .display_name(),
    )
}

fn summary(s: &State, th: &Theme, d: &Publish) -> String {
    let Some(name) = d.full_name() else {
        return localized!(
            th,
            "Choose a valid repository name.",
            "Elige un nombre de repositorio válido."
        );
    };
    match (d.push_branch.as_deref(), source_machine(s, d)) {
        (Some(branch), Some(machine)) => localized!(
            th,
            "Create {name} on GitHub and push {branch} from {machine}.",
            "Crear {name} en GitHub y subir {branch} desde {machine}."
        ),
        (Some(branch), None) => localized!(
            th,
            "Create {name} on GitHub and push {branch}.",
            "Crear {name} en GitHub y subir {branch}."
        ),
        _ => localized!(th, "Create {name} on GitHub.", "Crear {name} en GitHub."),
    }
}

fn review(s: &State, th: &Theme, d: &Publish, hooks: &PushHooks) -> El {
    let route = hooks.destination.strip_prefix("origin/").map_or_else(
        || hooks.destination.clone(),
        |branch| format!("{branch}   →   {}", hooks.destination),
    );
    let description = if hooks.names.len() == 1 {
        localized!(
            th,
            "This repository runs a script before it pushes to GitHub.",
            "Este repositorio ejecuta un script antes de subir cambios a GitHub."
        )
    } else {
        localized!(
            th,
            "This repository runs scripts before it pushes to GitHub.",
            "Este repositorio ejecuta scripts antes de subir cambios a GitHub."
        )
    };
    let mut body = col()
        .w_full()
        .gap(21.)
        .child(text::para(th, description, text::REPLY).color(th.ink))
        .child(
            col()
                .w_full()
                .gap(3.)
                .py(14.)
                .px(16.)
                .radius(brand::RADIUS_FIELD)
                .fill(th.well)
                .border(1., palette(th).border)
                .child(crate::git::actions_view::hook_list(s, th, hooks, brand::CODE))
                .child(
                    text::para(th, route, brand::CODE)
                        .wrap_anywhere()
                        .key("publish-route")
                        .color(th.ink2),
                ),
        );
    if s.git
        .actions
        .hook_preview
        .as_ref()
        .is_some_and(|(digest, _, _)| *digest == hooks.digest)
        || d.remember_hooks
    {
        let always = th.tr(HookChoice::Always.label());
        body = body.child(motion::appear(
            row()
                .key("publish-hook-options")
                .w_full()
                .center_y()
                .gap(space::X2)
                .child(
                    parts::switch(th, "git-hook-always", d.remember_hooks)
                        .label(always)
                        .checked(d.remember_hooks)
                        .on_press(|s: &mut State| {
                            if let Some(d) = &mut s.create.publish
                                && d.sending.is_none()
                            {
                                d.remember_hooks = !d.remember_hooks;
                            }
                        }),
                )
                .child(
                    text::para(th, always, text::ACTIVITY)
                        .grow(1.)
                        .shrink()
                        .color(th.ink2),
                )
                .child(
                    theme::button(th, "git-hook-skip", th.tr(HookChoice::Skip.label()), Tone::Quiet)
                        .on_press(|s: &mut State| s.publish_with_hooks(Some(HookChoice::Skip))),
                ),
        ));
    } else {
        let hint = if hooks.names.len() == 1 {
            localized!(
                th,
                "Allow the hook for this push only.",
                "Permitir el hook solo para este envío."
            )
        } else {
            localized!(
                th,
                "Allow the hooks for this push only.",
                "Permitir los hooks solo para este envío."
            )
        };
        body = body.child(text::para(th, hint, text::ACTIVITY).color(th.ink2));
    }
    body
}

fn result(th: &Theme, d: &Publish, url: &str) -> El {
    let name = url.strip_prefix("https://github.com/").unwrap_or(url);
    let mut detail = if d.private {
        localized!(th, "Private repository", "Repositorio privado")
    } else {
        localized!(th, "Public repository", "Repositorio público")
    };
    if let Some(branch) = d.push_branch.as_deref() {
        detail.push_str(&format!(" · {branch}"));
    }
    let copy = url.to_owned();
    col()
        .w_full()
        .gap(21.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(14.)
                .py(18.)
                .border_sides([1., 0., 1., 0.], palette(th).border)
                .child(parts::lamp(th, parts::Lamp::Live, 7.))
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .gap(3.)
                        .child(
                            text::para(th, name.to_owned(), text::SCRIPT_TITLE)
                                .wrap_anywhere()
                                .color(th.ink),
                        )
                        .child(
                            text::para(th, detail, text::ACTIVITY)
                                .wrap_anywhere()
                                .key("publish-detail")
                                .color(th.ink2),
                        ),
                )
                .child(
                    parts::icon_button(th, &icon::COPY, th.tr("Copy URL"))
                        .key("publish-copy")
                        .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(copy.clone())),
                ),
        )
        .child(
            text::para(th, url.to_owned(), text::TURN_META)
                .wrap_anywhere()
                .key("publish-url")
                .color(th.ink2),
        )
}
