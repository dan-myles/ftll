//! New project and Publish, as sheets over the window.

use crate::i18n::Translate;
use ftll_design::theme::brand;
use rune::{El, Key, KeyEvent, Tx, col, row, text_input};

use crate::app::State;
use crate::theme::parts::{self, Keys, Look, Tone};
use crate::theme::{self, Status, Theme, glass, icon, motion, space, text};
use crate::widgets;

// The common glass layer supplies the first 24 points of the sheet's inset.
fn sheet(th: &Theme, key: &'static str, title: &str) -> El {
    col()
        .key(key)
        .role("dialog")
        .label(title.to_owned())
        .w(552. - 2. * space::X6)
        .padding(28. - space::X6)
        .gap(21.)
        .child(text::para(th, title, brand::geist(24., 480., 36.)).color(brand::palette(th).foreground))
}

fn actions(th: &Theme) -> El {
    parts::sheet_actions(th).pt(18.).gap(9.)
}

fn field(th: &Theme, edit: &rune::TextEdit, key: &str, label: &str, placeholder: &str, code: bool) -> El {
    let p = brand::palette(th);
    let style = if code {
        brand::mono(14., 400., 22.)
    } else {
        brand::geist(14., 400., 22.)
    };
    text_input(edit, th.text(style))
        .key(key.to_owned())
        .label(label.to_owned())
        .placeholder(placeholder.to_owned(), p.muted_foreground)
        .color(p.foreground)
        .w_full()
        .min_h(44.)
        .px(14.)
        .py(11.)
        .radius(7.)
        .fill(p.well)
        .border(1., p.input)
        .single_line()
}

fn labelled(th: &Theme, label: &str, child: El) -> El {
    col()
        .w_full()
        .gap(space::X2)
        .child(text::line(th, label, brand::geist(14., 500., 21.)).color(brand::palette(th).foreground))
        .child(child)
}

fn error_line(th: &Theme, key: &str, error: Option<&String>) -> Option<El> {
    // Motion (A1): why it couldn't rises in where the sheet says it.
    error.map(|error| {
        motion::enter(row())
            .key(key.to_owned())
            .w_full()
            .gap(space::X2)
            .center_y()
            .child(parts::mark(th, Status::Failed))
            .child(
                text::para(th, error.clone(), text::UI)
                    .color(th.ink)
                    .grow(1.0)
                    .shrink(),
            )
    })
}

fn new_project(s: &State, th: &Theme) -> Option<El> {
    let dialog = s.create.new.as_ref()?;
    let name = field(
        th,
        &dialog.name,
        "new-project-name",
        th.tr("Project name"),
        th.tr("My app"),
        false,
    )
    .on_edit(|s: &mut State| match &mut s.create.new {
        Some(d) => &mut d.name,
        None => &mut s.git.scratch,
    })
    .on_submit(|s: &mut State, _| s.submit_new_project());
    let slug = ftll_protocol::repo::project_slug(&dialog.name.text);
    let destination = slug
        .as_ref()
        .map_or_else(|| "~/Developer".to_owned(), |slug| format!("~/Developer/{slug}"));
    let folder = field(
        th,
        &dialog.folder,
        "new-project-folder",
        th.tr("Folder"),
        &destination,
        true,
    )
    .on_edit(|s: &mut State| match &mut s.create.new {
        Some(d) => &mut d.folder,
        None => &mut s.git.scratch,
    })
    .on_submit(|s: &mut State, _| s.submit_new_project());
    let p = brand::palette(th);
    let lands = slug.as_ref().and_then(|slug| {
        let parent = dialog.folder.text.trim().trim_end_matches('/');
        (!dialog.folder.text.trim().is_empty()).then(|| {
            text::para(th, format!("{parent}/{slug}"), brand::CODE)
                .key("new-project-path")
                .color(p.muted_foreground)
        })
    });
    let git = row()
        .key("new-project-lands")
        .gap(10.)
        .w_full()
        .child(col().pt(2.).child(icon::icon(&icon::GIT_BRANCH, p.foreground)))
        .child(
            col()
                .grow(1.)
                .shrink()
                .gap(3.)
                .child(
                    text::line(
                        th,
                        localized!(th, "Creates a Git repository", "Crea un repositorio Git"),
                        brand::geist(14., 500., 21.),
                    )
                    .color(p.foreground),
                )
                .child(
                    text::para(
                        th,
                        localized!(
                            th,
                            "FTLL uses Git to track changes in every project.",
                            "FTLL usa Git para registrar los cambios en cada proyecto."
                        ),
                        brand::geist(14., 400., 21.),
                    )
                    .color(p.muted_foreground),
                ),
        );
    // The machine it's made on, when there is a choice.
    let machines: Vec<(Option<ftll_protocol::MachineId>, String)> = s
        .store
        .fleet
        .as_ref()
        .map(|f| {
            f.machines
                .iter()
                .filter(|m| m.machine.status == ftll_protocol::machine::MachineStatus::Online)
                .map(|m| (Some(m.machine.id.clone()), m.machine.name.clone()))
                .collect()
        })
        .unwrap_or_default();
    let home = s.store.fleet.as_ref().and_then(|f| f.home.clone());
    let chooser = (machines.len() > 1).then(|| {
        let on = machines
            .iter()
            .position(|(id, _)| dialog.machine == *id || (dialog.machine.is_none() && *id == home))
            .unwrap_or(0);
        let names: Vec<&str> = machines.iter().map(|(_, name)| name.as_str()).collect();
        let ids: Vec<Option<ftll_protocol::MachineId>> = machines.iter().map(|(id, _)| id.clone()).collect();
        row()
            .key("new-project-machines")
            .w_full()
            .gap(space::X3)
            .center_y()
            .child(text::line(th, th.tr("On"), text::UI).color(th.ink2))
            .child(parts::segmented_with(
                th,
                "new-project-machine",
                &names,
                on,
                move |s: &mut State, i| s.new_project_on(ids[i].clone()),
            ))
    });
    let busy = dialog.sending.is_some();
    let go = parts::Button::new(localized!(th, "Create project", "Crear proyecto"))
        .tone(Tone::Primary)
        .keys(Keys::Return)
        .look(if busy {
            Look::Busy
        } else if slug.is_none() {
            Look::Disabled
        } else {
            Look::Rest
        })
        .build(th)
        .key("new-project-go")
        .on_press(State::submit_new_project);
    Some(
        sheet(th, "new-project", th.tr("New project"))
            .child(labelled(th, th.tr("Project name"), name))
            .child(labelled(
                th,
                th.tr("Folder"),
                col().gap(space::X1).child(folder).children(lands),
            ))
            .children(chooser)
            .child(git)
            .children(error_line(th, "new-project-error", dialog.error.as_ref()))
            .child(actions(th).children(vec![
                theme::button_keys(th, "new-project-cancel", th.tr("Cancel"), Tone::Quiet, Keys::Text("esc"))
                    .on_press(State::close_new_publish),
                go,
            ])),
    )
}

fn hook_review(s: &State, th: &Theme, dialog: &super::Publish, hooks: &ftll_protocol::git::PushHooks) -> El {
    use ftll_protocol::git::HookChoice;
    let p = brand::palette(th);
    let busy = dialog.sending.is_some();
    let title = localized!(th, "Review the pre-push hook", "Revisar el hook de pre-push");
    let target = &hooks.destination;
    let branch = target
        .strip_prefix("origin/")
        .map_or_else(|| target.clone(), |b| format!("{b}   →   {target}"));
    let detail = if dialog.remember_hooks {
        th.tr(HookChoice::Always.label()).to_owned()
    } else {
        localized!(
            th,
            "Allow the hook for this push only.",
            "Permitir el hook solo en este envío."
        )
    };
    let confirm = if dialog.remember_hooks {
        localized!(th, "Always allow and publish", "Permitir siempre y publicar")
    } else {
        localized!(th, "Run hook and publish", "Ejecutar y publicar")
    };
    // A second Return from the publish form must never approve a script.
    let allow = parts::Button::new(confirm)
        .tone(Tone::Primary)
        .look(if busy { Look::Busy } else { Look::Rest })
        .build(th)
        .key("git-hook-allow")
        .on_press(|s: &mut State| {
            let remember = s.create.publish.as_ref().is_some_and(|d| d.remember_hooks);
            s.publish_with_hooks(Some(if remember {
                HookChoice::Always
            } else {
                HookChoice::Once
            }));
        });
    let options = dialog.hook_options.then(|| {
        col()
            .w_full()
            .gap(space::X2)
            .child(
                row()
                    .w_full()
                    .gap(space::X2)
                    .center_y()
                    .child(
                        parts::switch(th, "git-hook-always", dialog.remember_hooks)
                            .label(th.tr(HookChoice::Always.label()))
                            .checked(dialog.remember_hooks)
                            .on_press(|s: &mut State| {
                                if let Some(d) = s.create.publish.as_mut().filter(|d| d.sending.is_none()) {
                                    d.remember_hooks = !d.remember_hooks;
                                }
                            }),
                    )
                    .child(
                        text::para(th, th.tr(HookChoice::Always.label()), text::UI)
                            .color(p.foreground)
                            .shrink(),
                    ),
            )
            .child(
                theme::button(th, "git-hook-skip", th.tr(HookChoice::Skip.label()), Tone::Quiet)
                    .on_press(|s: &mut State| s.publish_with_hooks(Some(HookChoice::Skip))),
            )
    });
    sheet(th, "publish", &title)
        .child(
            text::para(
                th,
                localized!(
                    th,
                    "This repository runs a script before it pushes to GitHub.",
                    "Este repositorio ejecuta un script antes de enviar cambios a GitHub."
                ),
                brand::geist(14., 400., 21.),
            )
            .color(p.foreground),
        )
        .child(
            col()
                .w_full()
                .gap(3.)
                .px(16.)
                .py(14.)
                .radius(7.)
                .fill(p.well)
                .border(1., p.border)
                .child(crate::git::actions_view::hook_list(s, th, hooks))
                .child(text::clipped(th, branch, brand::CODE).color(p.muted_foreground)),
        )
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(
                    text::para(th, detail, brand::geist(14., 400., 21.))
                        .color(p.muted_foreground)
                        .grow(1.)
                        .shrink(),
                )
                .child(
                    theme::button(th, "publish-hook-options", th.tr("Options"), Tone::Quiet).on_press(
                        |s: &mut State| {
                            if let Some(d) = s.create.publish.as_mut().filter(|d| d.sending.is_none()) {
                                d.hook_options = !d.hook_options;
                            }
                        },
                    ),
                ),
        )
        .children(options)
        .child(
            actions(th)
                .child(
                    theme::button(th, "git-sheet-cancel", th.tr("Cancel"), Tone::Quiet)
                        .on_press(State::close_new_publish),
                )
                .child(allow),
        )
}

fn open_published(s: &mut State, tx: &mut Tx) {
    if let Some(url) = s.create.publish.as_ref().and_then(|d| d.url.as_ref()) {
        if tx.open_url(url).is_ok() {
            s.close_new_publish();
        } else {
            s.notice = Some(localized!(s, "Couldn’t open {url}", "No se pudo abrir {url}"));
        }
    }
}

fn publish(s: &State, th: &Theme) -> Option<El> {
    let dialog = s.create.publish.as_ref()?;
    if let Some(hooks) = &dialog.hooks {
        return Some(motion::screen(hook_review(s, th, dialog, hooks)));
    }
    let p = brand::palette(th);
    let project = s.store.shell.projects.iter().find(|p| p.id == dialog.project);
    let branch = project.and_then(|project| {
        s.store
            .git
            .values()
            .filter(|g| !g.worktree && g.workspace == project.path)
            .max_by_key(|g| g.at)
            .and_then(|g| g.branch.as_deref())
    });
    if let Some(url) = &dialog.url {
        let name = url
            .trim_end_matches('/')
            .strip_prefix("https://github.com/")
            .unwrap_or(url);
        let status = if project.is_some_and(|p| p.remote.is_some()) {
            th.tr("Published")
        } else if dialog.private {
            th.tr("Private repository")
        } else {
            th.tr("Public repository")
        };
        let detail = branch.map_or_else(|| status.to_owned(), |branch| format!("{status} · {branch}"));
        return Some(motion::screen(
            sheet(
                th,
                "publish-done",
                &localized!(th, "Published to GitHub", "Publicado en GitHub"),
            )
            .child(
                row()
                    .w_full()
                    .gap(14.)
                    .center_y()
                    .py(18.)
                    .border_sides(glass::HORIZONTAL, p.border)
                    .child(parts::mark_in(Status::Done, p.live))
                    .child(
                        col()
                            .grow(1.)
                            .shrink()
                            .min_w(0.)
                            .gap(3.)
                            .child(text::clipped(th, name, brand::geist(15., 510., 23.)).color(p.foreground))
                            .child(
                                text::clipped(th, detail, brand::geist(14., 400., 21.))
                                    .key("publish-detail")
                                    .color(p.muted_foreground),
                            ),
                    ),
            )
            .child(
                text::para(th, url, brand::CODE)
                    .key("publish-url")
                    .color(p.foreground),
            )
            .child(
                actions(th)
                    .child(
                        theme::button(th, "publish-close", th.tr("Cancel"), Tone::Quiet)
                            .on_press(State::close_new_publish),
                    )
                    .child(
                        parts::Button::new(th.tr("Open on GitHub"))
                            .tone(Tone::Primary)
                            .keys(Keys::Return)
                            .build(th)
                            .key("publish-open")
                            .on_press_tx(open_published),
                    ),
            ),
        ));
    }
    let owner = match &dialog.owners {
        super::Owners::Known { login, .. } => login.as_deref(),
        _ => None,
    };
    let full = dialog.full_name().map(|name| match owner {
        Some(login) if !name.contains('/') => format!("{login}/{name}"),
        _ => name,
    });
    let machine = project.and_then(|project| match project.checkouts.as_slice() {
        [checkout] => Some(crate::machines::name_of(s, &checkout.machine)),
        _ => None,
    });
    let destination = full
        .filter(|_| matches!(dialog.owners, super::Owners::Known { .. }))
        .map(|name| {
            let branch = branch.unwrap_or_else(|| th.tr("the current branch"));
            let description = match machine {
                Some(machine) => localized!(
                    th,
                    "Create {name} on GitHub and push {branch} from {machine}.",
                    "Crear {name} en GitHub y enviar {branch} desde {machine}."
                ),
                None => localized!(
                    th,
                    "Create {name} on GitHub and push {branch}.",
                    "Crear {name} en GitHub y enviar {branch}."
                ),
            };
            text::para(th, description, brand::geist(14., 400., 21.))
                .key("publish-destination")
                .color(p.muted_foreground)
        });
    let name = field(
        th,
        &dialog.name,
        "publish-name",
        th.tr("Repository name"),
        "name or owner/name",
        false,
    )
    .on_edit(|s: &mut State| match &mut s.create.publish {
        Some(d) if d.sending.is_none() => &mut d.name,
        _ => &mut s.git.scratch,
    })
    .on_submit(|s: &mut State, _| s.submit_publish());
    let visibility = row()
        .key("publish-visibility")
        .w_full()
        .gap(space::X3)
        .center_y()
        .label(th.tr("Visibility"))
        .child(parts::segmented_with(
            th,
            "publish-private",
            &[th.tr("Private"), th.tr("Public")],
            usize::from(!dialog.private),
            |s: &mut State, i| s.set_publish_private(i == 0),
        ));
    let under = under(th, dialog);
    let busy = dialog.sending.is_some();
    let go = parts::Button::new(th.tr("Publish"))
        .tone(Tone::Primary)
        .keys(Keys::Return)
        .look(if busy {
            Look::Busy
        } else if dialog.ready() {
            Look::Rest
        } else {
            Look::Disabled
        })
        .build(th)
        .key("publish-go")
        .on_press(State::submit_publish);
    Some(motion::screen(
        sheet(th, "publish", th.tr("Publish to GitHub"))
            .child(labelled(th, th.tr("Repository name"), name))
            .child(under)
            .child(visibility)
            .children(destination)
            .children(error_line(th, "publish-error", dialog.error.as_ref()))
            .child(actions(th).children(vec![
                theme::button_keys(th, "publish-cancel", th.tr("Cancel"), Tone::Quiet, Keys::Text("esc"))
                    .on_press(State::close_new_publish),
                go,
            ])),
    ))
}

/// Whose account the repository lands under, said before Publish: the sign-in, or a choice of
/// it and its organizations; while asked, that it's being checked; without `gh`, why not.
fn under(th: &Theme, dialog: &super::Publish) -> El {
    use super::Owners;
    let words = |key: &str, words: String, color| {
        text::para(th, words, text::UI)
            .key(key.to_owned())
            .color(color)
            .grow(1.0)
            .shrink()
    };
    let mut more = None;
    let value = match &dialog.owners {
        // Motion (A1): without `gh` there is nowhere to publish, said in its own line.
        Owners::Unavailable(why) => {
            return motion::screen(parts::failure(th, why.clone()).key("publish-under-missing"));
        }
        Owners::Asking(_) => words(
            "publish-under-asking",
            th.tr("Checking this machine's GitHub sign-in…").into(),
            th.ink3,
        ),
        Owners::Known { login, orgs } if orgs.is_empty() => words(
            "publish-under-login",
            login
                .clone()
                .unwrap_or_else(|| th.tr("this machine's GitHub account").into()),
            th.ink,
        ),
        Owners::Known { login, orgs } => {
            let mut names: Vec<String> = vec![login.clone().unwrap_or_else(|| th.tr("You").into())];
            names.extend(orgs.iter().take(super::OWNER_CHOICES).cloned());
            let on = dialog
                .owner
                .as_ref()
                .and_then(|owner| names.iter().skip(1).position(|n| n == owner).map(|i| i + 1))
                .unwrap_or(0);
            let picks: Vec<Option<String>> = std::iter::once(None)
                .chain(orgs.iter().take(super::OWNER_CHOICES).cloned().map(Some))
                .collect();
            let labels: Vec<&str> = names.iter().map(String::as_str).collect();
            more = (orgs.len() > super::OWNER_CHOICES).then(|| {
                motion::appear(
                    text::para(th, "Type owner/name for another organization.", text::UI)
                        .key("publish-under-more")
                        .color(th.ink3),
                )
            });
            parts::segmented_with(th, "publish-owner", &labels, on, move |s: &mut State, i| {
                s.set_publish_owner(picks[i].clone())
            })
        }
    };
    // Keep the owner label in place while the machine answers.
    col()
        .key("publish-under")
        .w_full()
        .gap(space::X2)
        .child(
            row()
                .key("publish-under-line")
                .w_full()
                .gap(space::X3)
                .center_y()
                .child(text::line(th, th.tr("Owner"), text::UI).color(th.ink2))
                .child(motion::screen(value)),
        )
        .children(more)
}

/// The dialogs, over the window, while one is open or its glass is leaving.
pub fn overlays(s: &State, th: &Theme) -> Vec<El> {
    let leaving = s.appearance.blur.holder() == Some(super::GLASS);
    if !s.create.dialog() && !leaving {
        return Vec::new();
    }
    let th = glass::admitted(th, s.create.admission);
    let content = new_project(s, &th).or_else(|| publish(s, &th));
    vec![widgets::sheet(
        &th,
        "create-dialog",
        super::GLASS,
        content,
        State::close_new_publish,
        State::admit_new_publish,
    )]
}

/// Escape closes the open dialog; Return presses its main button.
pub fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.create.dialog() {
        return false;
    }
    match key.key {
        Key::Escape => {
            s.close_new_publish();
            true
        }
        // Return is the dialog's main button wherever focus is (a segment, a button).
        Key::Enter if s.create.publish.as_ref().is_some_and(|p| p.url.is_some()) => {
            open_published(s, tx);
            true
        }
        Key::Enter if s.create.publish.is_some() => {
            s.submit_publish();
            true
        }
        Key::Enter => {
            s.submit_new_project();
            true
        }
        _ => false,
    }
}
