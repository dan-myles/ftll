//! Project IDs are the stable identity. Folder names are relative to each new thread.
use super::view::action_row;
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{self, Theme, parts::Tone, space, text};
use ftll_protocol::ProjectId;
use ftll_protocol::git::{MAX_REPOSITORIES, Repository, check_layout};
use ftll_protocol::settings::{self, Def, Level, REPOSITORIES};
use rune::{El, TextEdit, col, el, row, text_input};

pub(super) struct Draft {
    owner: ProjectId,
    rev: u64,
    fields: Vec<(ProjectId, TextEdit)>,
    choosing: bool,
    search: TextEdit,
}

impl Draft {
    fn members(&self) -> Vec<Repository> {
        self.fields
            .iter()
            .map(|(project, field)| Repository {
                project: project.clone(),
                folder: field.text.clone(),
            })
            .collect()
    }
    fn add(&mut self, id: ProjectId, name: &str) {
        if self.fields.len() >= MAX_REPOSITORIES || self.fields.iter().any(|(other, _)| *other == id) {
            return;
        }
        let folder: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .take(80)
            .collect();
        self.fields.push((id, TextEdit::new(folder)));
        self.search = TextEdit::default();
        self.choosing = false;
    }
}

fn name(s: &State, id: &ProjectId) -> String {
    s.store
        .shell
        .projects
        .iter()
        .find(|p| &p.id == id)
        .map_or_else(|| id.to_string(), |p| p.name.clone())
}

fn saved(s: &State) -> Vec<Repository> {
    super::resolved(s, REPOSITORIES)
        .and_then(|r| settings::repositories(&r.value).ok())
        .unwrap_or_default()
}

pub(super) fn edit(s: &mut State) {
    let Level::Project { project } = &s.settings.context else {
        return;
    };
    let Some(v) = &s.settings.commander else { return };
    let mut draft = Draft {
        owner: project.clone(),
        rev: v.rev,
        choosing: false,
        search: TextEdit::default(),
        fields: saved(s)
            .into_iter()
            .map(|m| (m.project, TextEdit::new(m.folder)))
            .collect(),
    };
    if draft.fields.is_empty() {
        draft.add(project.clone(), &name(s, project));
    }
    s.settings.repositories = Some(draft);
}

pub(super) fn add(s: &mut State) {
    edit(s);
    if let Some(draft) = &mut s.settings.repositories {
        draft.choosing = draft.fields.len() < MAX_REPOSITORIES;
    }
}

fn save(s: &mut State) {
    let Some(d) = &s.settings.repositories else { return };
    if !matches!(&s.settings.context, Level::Project { project } if *project == d.owner)
        || super::saving(s, REPOSITORIES, &s.settings.context)
    {
        return;
    }
    if s.settings.commander.as_ref().is_none_or(|v| v.rev != d.rev) {
        s.settings.error = Some(s.tr("Settings changed. Cancel and reopen the layout.").into());
        return;
    }
    let members = d.members();
    if check_layout(&d.owner, &members).is_ok() {
        s.set_setting(REPOSITORIES, Some(serde_json::json!(members)));
    }
}

fn input(th: &Theme, field: &TextEdit, key: &str, label: &str) -> El {
    text_input(field, th.text(text::CODE))
        .key(key.to_owned())
        .label(label.to_owned())
        .single_line()
        .color(th.ink)
        .fill(th.well)
        .radius(theme::radius::CONTROL)
        .px(space::X3)
        .py(space::X2)
        .border(1.0, th.line_strong)
        .grow(1.0)
        .shrink()
}

fn editor(s: &State, th: &Theme, d: &Draft) -> El {
    let mut form = col().w_full().gap(space::X2).py(space::X3);
    for (i, (id, field)) in d.fields.iter().enumerate() {
        let project = name(s, id);
        let label = localized!(th, "Folder for {project}", "Carpeta de {project}");
        let line = row()
            .w_full()
            .center_y()
            .gap(space::X3)
            .child(
                text::clipped(th, project, text::UI_STRONG)
                    .w(140.0 * th.text_scale)
                    .color(th.ink),
            )
            .child(
                input(th, field, &format!("repo-folder-{id}"), &label)
                    .placeholder("apps/site", th.ink3)
                    .on_edit(move |s: &mut State| &mut s.settings.repositories.as_mut().unwrap().fields[i].1)
                    .on_submit(|s: &mut State, _| save(s)),
            )
            .child(row().w(112.0 * th.text_scale).center_y().child(if i == 0 {
                text::line(th, th.tr("This project"), text::UI).color(th.ink3)
            } else {
                theme::button(th, &format!("repo-remove-{id}"), th.tr("Remove"), Tone::Quiet).on_press(
                    move |s: &mut State| {
                        if let Some(d) = s.settings.repositories.as_mut()
                            && i < d.fields.len()
                        {
                            d.fields.remove(i);
                        }
                    },
                )
            }));
        form = form.child(line);
    }
    let full = d.fields.len() >= MAX_REPOSITORIES;
    let add = theme::parts::Button::new(th.tr("Add repository"))
        .tone(Tone::Quiet)
        .look(if full {
            theme::parts::Look::Disabled
        } else {
            theme::parts::Look::Rest
        })
        .build(th)
        .key("repo-add")
        .disabled(full)
        .on_press(|s: &mut State| {
            if let Some(d) = s.settings.repositories.as_mut()
                && d.fields.len() < MAX_REPOSITORIES
            {
                d.choosing = !d.choosing;
                d.search = TextEdit::default();
            }
        });
    form = form.child(row().center_y().gap(space::X2).child(add).children(full.then(|| {
        text::line(th, th.tr("A layout holds up to eight repositories."), text::UI)
            .key("repo-limit")
            .color(th.ink3)
    })));
    if d.choosing && !full {
        let available = |id: &ProjectId| !d.fields.iter().any(|(member, _)| member == id);
        let query = d.search.text.trim().to_lowercase();
        let choices = s
            .store
            .shell
            .projects
            .iter()
            .filter(|p| available(&p.id) && (query.is_empty() || p.name.to_lowercase().contains(&query)))
            .take(7)
            .collect::<Vec<_>>();
        if choices.len() > 6 || !query.is_empty() {
            form = form.child(
                theme::glass::well(th, row().w_full().center_y(), theme::radius::CONTROL)
                    .child(
                        text_input(&d.search, th.text(text::UI))
                            .key("repo-search")
                            .label(th.tr("Find a project"))
                            .placeholder(th.tr("Find a project"), th.ink3)
                            .color(th.ink)
                            .single_line()
                            .px(space::X3)
                            .py(space::X2)
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .on_edit_opt(|s: &mut State| {
                                s.settings.repositories.as_mut().map(|d| &mut d.search)
                            }),
                    )
                    .children(crate::search::clear_button(th, "repo-search", &d.search, |s| {
                        if let Some(d) = &mut s.settings.repositories {
                            d.search = TextEdit::default();
                        }
                    })),
            );
        }
        if !choices.is_empty() {
            let mut options = row().w_full().center_y().gap(space::X2).flex_wrap();
            for p in choices.into_iter().take(6) {
                let (id, title) = (p.id.clone(), p.name.clone());
                options = options.child(
                    theme::button(th, &format!("repo-add-{id}"), &title, Tone::Secondary).on_press(
                        move |s: &mut State| {
                            if let Some(d) = s.settings.repositories.as_mut() {
                                d.add(id.clone(), &title);
                            }
                        },
                    ),
                );
            }
            form = form.child(options);
        } else {
            form = form.child(
                text::para(
                    th,
                    if query.is_empty() {
                        th.tr("Add another project on the same machine first.")
                    } else {
                        th.tr("No matching projects")
                    },
                    text::UI,
                )
                .color(th.ink2),
            );
        }
    }
    let error = check_layout(&d.owner, &d.members()).err();
    let mut actions = row().w_full().center_y().gap(space::X2).pt(space::X1);
    if let Some(why) = error {
        actions = actions.child(
            text::para(th, th.tr(why), text::UI)
                .key("repo-error")
                .color(th.ink2)
                .shrink(),
        );
    }
    form.child(
        actions
            .child(el().grow(1.0))
            .child(
                theme::button(th, "repo-cancel", th.tr("Cancel"), Tone::Quiet)
                    .on_press(|s: &mut State| s.settings.repositories = None),
            )
            .child(
                theme::button(th, "repo-save", th.tr("Save layout"), Tone::Primary)
                    .disabled(error.is_some())
                    .on_press(save),
            ),
    )
}

pub(super) fn view(s: &State, th: &Theme, def: &'static Def) -> El {
    if !matches!(s.settings.context, Level::Project { .. }) {
        let open = if s.settings.query.text.trim().is_empty() {
            el()
        } else {
            theme::button(th, "repo-open", th.tr("Worktrees"), Tone::Secondary)
                .on_press(|s: &mut State| s.settings_page(settings::Page::Worktrees))
        };
        return action_row(
            th,
            th.tr(def.title),
            th.tr("Choose a project above to group repositories in new threads."),
            open,
        );
    }
    let members = saved(s);
    let busy = super::saving(s, REPOSITORIES, &s.settings.context);
    let editing = s.settings.repositories.is_some();
    let mut buttons = row().center_y().gap(space::X2);
    if busy {
        buttons = buttons.child(text::line(th, th.tr("Saving"), text::UI).color(th.ink2));
    } else if !editing {
        if !members.is_empty() {
            buttons = buttons.child(
                theme::button(th, "repo-reset", th.tr("Reset"), Tone::Quiet)
                    .on_press(|s: &mut State| s.reset_setting(REPOSITORIES)),
            );
        }
        let title = if members.is_empty() {
            th.tr("Set up layout")
        } else {
            th.tr("Edit layout")
        };
        buttons = buttons.child(
            theme::button(th, "repo-edit", title, Tone::Secondary)
                .disabled(s.settings.commander.is_none())
                .on_press(edit),
        );
    }
    let mut body = col()
        .w_full()
        .child(action_row(th, th.tr(def.title), th.tr(def.about), buttons));
    if let Some(d) = &s.settings.repositories
        && !busy
    {
        return body.child(editor(s, th, d));
    }
    if !members.is_empty() {
        let mut rows = col().w_full().gap(space::X2).pb(space::X3).px(space::X1);
        for member in members {
            rows = rows.child(
                row()
                    .gap(space::X3)
                    .center_y()
                    .child(
                        text::clipped(th, name(s, &member.project), text::UI_STRONG)
                            .w(140.0 * th.text_scale)
                            .color(th.ink),
                    )
                    .child(
                        text::clipped(th, member.folder, text::CODE)
                            .color(th.ink2)
                            .shrink(),
                    ),
            );
        }
        body = body.child(rows);
    }
    body
}
