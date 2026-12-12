//! New project and Publish, as sheets over the window.

use crate::i18n::Translate;
use rune::{El, Key, KeyEvent, Tx, col, row, text_input};

use crate::app::State;
use crate::theme::parts::{self, Keys, Look, Tone};
use crate::theme::{self, Status, Theme, glass, motion, radius, size, space, text};
use crate::widgets;

fn field(th: &Theme, edit: &rune::TextEdit, key: &str, label: &str, placeholder: &str, code: bool) -> El {
    text_input(edit, th.text(if code { text::CODE } else { text::UI }))
        .key(key.to_owned())
        .label(label.to_owned())
        .placeholder(placeholder.to_owned(), th.ink3)
        .color(th.ink)
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .radius(radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line_strong)
        .single_line()
}

fn labelled(th: &Theme, label: &str, child: El) -> El {
    col()
        .w_full()
        .gap(space::X1)
        .child(text::line(th, label, text::UI).color(th.ink2))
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
        th.tr("Name"),
        th.tr("My app"),
        false,
    )
    .on_edit(|s: &mut State| match &mut s.create.new {
        Some(d) => &mut d.name,
        None => &mut s.git.scratch,
    })
    .on_submit(|s: &mut State, _| s.submit_new_project());
    let folder = field(
        th,
        &dialog.folder,
        "new-project-folder",
        th.tr("Folder"),
        "~/Developer",
        true,
    )
    .on_edit(|s: &mut State| match &mut s.create.new {
        Some(d) => &mut d.folder,
        None => &mut s.git.scratch,
    })
    .on_submit(|s: &mut State, _| s.submit_new_project());
    // Where it goes, said as it's typed.
    let slug = ftll_protocol::repo::project_slug(&dialog.name.text);
    let parent = Some(dialog.folder.text.trim())
        .filter(|f| !f.is_empty())
        .unwrap_or("~/Developer");
    let lands = slug.as_ref().map(|slug| {
        text::para(
            th,
            localized!(
                th,
                "{}/{slug}, a git repository on main with a README.",
                "{}/{slug}, un repositorio Git en main con un README.",
                parent.trim_end_matches('/')
            ),
            text::UI,
        )
        .key("new-project-lands")
        .color(th.ink3)
    });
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
    let go = parts::Button::new(th.tr("Create"))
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
        col()
            .key("new-project")
            .role("dialog")
            .label(th.tr("New project"))
            .w(size::DIALOG)
            .gap(space::X4)
            .child(text::para(th, th.tr("New project"), text::TITLE).color(th.ink))
            .child(labelled(th, th.tr("Name"), name))
            .child(labelled(th, th.tr("In"), folder))
            .children(lands)
            .children(chooser)
            .children(error_line(th, "new-project-error", dialog.error.as_ref()))
            .child(parts::sheet_actions(th).children(vec![
                theme::button_keys(th, "new-project-cancel", th.tr("Cancel"), Tone::Quiet, Keys::Text("esc"))
                    .on_press(State::close_new_publish),
                go,
            ])),
    )
}

fn publish(s: &State, th: &Theme) -> Option<El> {
    let dialog = s.create.publish.as_ref()?;
    if let Some(hooks) = &dialog.hooks {
        return Some(motion::screen(
            col()
                .key("publish")
                .role("dialog")
                .label(th.tr("Publish to GitHub"))
                .w(size::DIALOG)
                .gap(space::X4)
                .child(text::para(th, th.tr("Run Git hooks when publishing?"), text::TITLE).color(th.ink))
                .child(crate::git::actions_view::hook_prompt(
                    s,
                    th,
                    hooks,
                    dialog.sending.is_some(),
                    (dialog.remember_hooks, |s| {
                        if let Some(dialog) = &mut s.create.publish {
                            dialog.remember_hooks = !dialog.remember_hooks;
                        }
                    }),
                    (None, State::close_new_publish),
                    |s, choice| s.publish_with_hooks(Some(choice)),
                )),
        ));
    }
    let project = s
        .store
        .shell
        .projects
        .iter()
        .find(|p| p.id == dialog.project)
        .map_or_else(|| th.tr("this project").to_owned(), |p| p.name.clone());
    if let Some(url) = &dialog.url {
        let open = url.clone();
        // Motion (A1): the result is a screen: it fades in and the form goes at once.
        return Some(motion::screen(
            col()
                .key("publish-done")
                .role("dialog")
                .label(th.tr("Published"))
                .w(size::DIALOG)
                .gap(space::X3)
                .child(text::para(th, localized!(th, "{project} is on GitHub", "{project} está en GitHub"), text::TITLE).color(th.ink))
                .child(
                    row()
                        .w_full()
                        .gap(space::X2)
                        .center_y()
                        .child(parts::mark(th, Status::Done))
                        .child(
                            text::para(th, url.clone(), text::CODE)
                                .key("publish-url")
                                .color(th.ink)
                                .grow(1.0)
                                .shrink(),
                        ),
                )
                .child(
                    text::para(
                        th,
                        th.tr("Its branch is pushed and tracks origin, so Push and pull requests work from here."),
                        text::READ,
                    )
                    .color(th.ink2),
                )
                .child(parts::sheet_actions(th).children(vec![
                    theme::button(th, "publish-open", th.tr("Open on GitHub"), Tone::Quiet).on_press_tx(
                        move |s: &mut State, tx: &mut Tx| {
                            let _ = tx.open_url(&open);
                            s.close_new_publish();
                        },
                    ),
                    parts::Button::new(th.tr("Done"))
                        .tone(Tone::Secondary)
                        .keys(Keys::Return)
                        .build(th)
                        .key("publish-close")
                        .on_press(State::close_new_publish),
                ])),
        ));
    }
    let name = field(
        th,
        &dialog.name,
        "publish-name",
        th.tr("Repository"),
        "name or owner/name",
        true,
    )
    .on_edit(|s: &mut State| match &mut s.create.publish {
        Some(d) => &mut d.name,
        None => &mut s.git.scratch,
    })
    .on_submit(|s: &mut State, _| s.submit_publish());
    let visibility = row()
        .key("publish-visibility")
        .w_full()
        .gap(space::X3)
        .center_y()
        .child(text::line(th, th.tr("Visibility"), text::UI).color(th.ink2))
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
        col()
            .key("publish")
            .role("dialog")
            .label(th.tr("Publish to GitHub"))
            .w(size::DIALOG)
            .gap(space::X4)
            .child(text::para(th, localized!(th, "Publish {project} to GitHub", "Publicar {project} en GitHub"), text::TITLE).color(th.ink))
            .child(
                text::para(
                    th,
                    th.tr("Makes the repository with this machine's GitHub sign-in (gh), adds it as origin and pushes the branch."),
                    text::READ,
                )
                .color(th.ink2),
            )
            .child(labelled(th, th.tr("Repository"), name))
            .child(under)
            .child(visibility)
            .children(error_line(th, "publish-error", dialog.error.as_ref()))
            .child(parts::sheet_actions(th).children(vec![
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
            return motion::screen(
                row()
                    .key("publish-under-missing")
                    .w_full()
                    .gap(space::X2)
                    .center_y()
                    .child(parts::mark(th, Status::Failed))
                    .child(
                        text::para(th, why.clone(), text::UI)
                            .color(th.ink)
                            .grow(1.0)
                            .shrink(),
                    ),
            );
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
    // Motion (A1): "Under" stays where it is; what follows it is a screen of its own, so
    // "Checking…" gives way to the choice without the two showing through each other.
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
                .child(text::line(th, th.tr("Under"), text::UI).color(th.ink2))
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
pub fn on_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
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
            s.close_new_publish();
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
