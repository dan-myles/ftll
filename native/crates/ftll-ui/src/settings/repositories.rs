//! Project IDs are the stable identity. Folder names are relative to each new thread.
use super::view::action_row;
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{
    self, Theme, glass, icon, motion,
    parts::{self, Button, Keys, Tone},
    space, text,
};
use ftll_design::theme::brand;
use ftll_protocol::ProjectId;
use ftll_protocol::git::{MAX_REPOSITORIES, Repository, check_layout};
use ftll_protocol::settings::{self, Def, Level, REPOSITORIES};
use rune::{El, TextEdit, col, el, row, text_input};

pub(super) struct Draft {
    owner: ProjectId,
    rev: u64,
    fields: Vec<(ProjectId, TextEdit)>,
    choosing: bool,
    editing: Option<ProjectId>,
    workspace: bool,
    limit: bool,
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
        self.editing = Some(id.clone());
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
        editing: None,
        workspace: true,
        limit: false,
        search: TextEdit::default(),
        fields: saved(s)
            .into_iter()
            .map(|m| (m.project, TextEdit::new(m.folder)))
            .collect(),
    };
    if draft.fields.is_empty() {
        draft.add(project.clone(), &name(s, project));
        draft.editing = None;
    }
    s.settings.repositories = Some(draft);
}

pub(super) fn add(s: &mut State) {
    edit(s);
    choose(s);
}

pub(crate) fn choose(s: &mut State) {
    if let Some(draft) = &mut s.settings.repositories {
        if draft.fields.len() >= MAX_REPOSITORIES {
            draft.limit = true;
        } else {
            draft.choosing = !draft.choosing;
            draft.search = TextEdit::default();
        }
    }
}

pub(super) fn limited(s: &State) -> bool {
    s.settings.repositories.as_ref().is_some_and(|d| d.limit)
}

pub(crate) fn dismiss(s: &mut State) {
    if let Some(d) = &mut s.settings.repositories {
        d.limit = false;
    }
}

pub(super) fn review(s: &mut State) {
    dismiss(s);
    if let Some(d) = &mut s.settings.repositories {
        d.editing = d.fields.get(1).map(|(id, _)| id.clone());
    }
}

pub(super) fn limit_sheet(th: &Theme) -> El {
    let detail = localized!(
        th,
        "Remove a repository from this project before adding another. Its files will stay on disk.",
        "Quita un repositorio de este proyecto antes de añadir otro. Sus archivos seguirán en el disco."
    );
    let actions = parts::sheet_actions(th)
        .pt(18.)
        .gap(9.)
        .flex_wrap()
        .child(
            Button::new(th.tr("Cancel"))
                .tone(Tone::Quiet)
                .large()
                .build_paper(th)
                .key("repo-limit-cancel")
                .on_press(dismiss),
        )
        .child(
            Button::new(localized!(th, "Review layout", "Revisar distribución"))
                .tone(Tone::Primary)
                .large()
                .keys(Keys::Return)
                .build_paper(th)
                .key("repo-review")
                .on_press(review),
        );
    super::view::panel(
        th,
        "repo-limit",
        localized!(
            th,
            "Repository limit reached",
            "Se alcanzó el límite de repositorios"
        ),
        dismiss,
    )
    .child(text::para(th, detail, brand::geist(15., 400., 23.)).color(th.ink))
    .child(actions)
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
    if !d.workspace {
        s.reset_setting(REPOSITORIES);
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

fn member(s: &State, th: &Theme, d: &Draft, id: &ProjectId, field: &TextEdit) -> El {
    let project = name(s, id);
    let path = s
        .store
        .shell
        .projects
        .iter()
        .find(|p| &p.id == id)
        .map_or_else(|| field.text.clone(), |p| p.path.clone());
    let editing = d.editing.as_ref() == Some(id);
    let edit = id.clone();
    let line = row()
        .w_full()
        .min_h(68.)
        .gap(13.)
        .center_y()
        .border_sides(glass::TOP, th.line)
        .child(rune::icon(&icon::FOLDER, 16.).color(th.ink2))
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(3.)
                .child(text::clipped(th, project.clone(), brand::geist(15., 500., 23.)).color(th.ink))
                .child(text::clipped(th, path, brand::geist(13., 400., 20.)).color(th.ink2)),
        )
        .child(
            Button::new(th.tr("Edit"))
                .tone(Tone::Secondary)
                .build_paper(th)
                .key(format!("repo-edit-{id}"))
                .checked(editing)
                .on_press(move |s: &mut State| {
                    if let Some(d) = &mut s.settings.repositories {
                        d.editing = (d.editing.as_ref() != Some(&edit)).then(|| edit.clone());
                    }
                }),
        );
    let item = col().w_full().key(format!("repo-row-{id}")).child(line);
    if !editing {
        return item;
    }
    let label = localized!(th, "Folder for {project}", "Carpeta de {project}");
    let target = id.clone();
    let mut edit = row()
        .key(format!("repo-editing-{id}"))
        .w_full()
        .center_y()
        .gap(12.)
        .pb(12.)
        .child(text::line(th, th.tr("Folder"), text::UI).color(th.ink2))
        .child(
            input(th, field, &format!("repo-folder-{id}"), &label)
                .on_edit_opt(move |s: &mut State| {
                    s.settings
                        .repositories
                        .as_mut()?
                        .fields
                        .iter_mut()
                        .find(|(p, _)| p == &target)
                        .map(|(_, f)| f)
                })
                .on_submit(|s: &mut State, _| save(s)),
        );
    if *id != d.owner {
        let remove = id.clone();
        edit = edit.child(
            theme::button(th, &format!("repo-remove-{id}"), th.tr("Remove"), Tone::Quiet).on_press(
                move |s: &mut State| {
                    if let Some(d) = &mut s.settings.repositories
                        && d.owner != remove
                    {
                        d.fields.retain(|(id, _)| *id != remove);
                        d.editing = None;
                    }
                },
            ),
        );
    }
    item.child(motion::unfold(edit))
}

fn chooser(s: &State, th: &Theme, d: &Draft) -> El {
    let mut form = col().key("repo-chooser").w_full().gap(8.).pb(12.);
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
                        .on_edit_opt(|s: &mut State| s.settings.repositories.as_mut().map(|d| &mut d.search)),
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

    motion::unfold(form)
}

pub(super) fn editor(s: &State, th: &Theme, d: &Draft) -> Vec<El> {
    let heading = row()
        .w_full()
        .gap(12.)
        .center_y()
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(6.)
                .child(
                    text::para(
                        th,
                        localized!(th, "Project layout", "Distribución del proyecto"),
                        brand::PAGE_TITLE,
                    )
                    .color(th.ink),
                )
                .child(
                    text::para(
                        th,
                        localized!(
                            th,
                            "Choose the repositories that open together.",
                            "Elige los repositorios que se abren juntos."
                        ),
                        brand::geist(15., 400., 23.),
                    )
                    .color(th.ink2),
                ),
        )
        .child(
            Button::new(th.tr("Add repository"))
                .tone(Tone::Primary)
                .build_paper(th)
                .key("repo-add")
                .on_press(choose),
        );
    let form = col()
        .w_full()
        .children(d.choosing.then(|| chooser(s, th, d)))
        .children(d.fields.iter().map(|(id, field)| member(s, th, d, id, field)));
    let description = if d.workspace {
        localized!(
            th,
            "Use separate worktrees for these repositories.",
            "Usa árboles de trabajo separados para estos repositorios."
        )
    } else {
        localized!(
            th,
            "Saving clears this layout for new threads. Files stay on disk.",
            "Al guardar se quita esta distribución para los hilos nuevos. Los archivos se conservan."
        )
    };
    let workspace = localized!(th, "Workspace", "Espacio de trabajo");
    let switch = row()
        .key("repo-workspace-row")
        .w_full()
        .min_h(70.)
        .gap(13.)
        .center_y()
        .border_sides(glass::TOP, th.line)
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(3.)
                .child(text::line(th, workspace.clone(), brand::geist(15., 500., 23.)).color(th.ink))
                .child(motion::words(
                    th,
                    text::para(th, description, brand::geist(13., 400., 20.))
                        .key(format!("repo-workspace-{}", d.workspace))
                        .color(th.ink2),
                )),
        )
        .child(
            parts::switch(th, "repo-workspace", d.workspace)
                .label(workspace)
                .on_press(|s: &mut State| {
                    if let Some(d) = &mut s.settings.repositories {
                        d.workspace = !d.workspace;
                    }
                }),
        );
    let error = if d.workspace {
        check_layout(&d.owner, &d.members()).err()
    } else {
        None
    };
    let busy = super::saving(s, REPOSITORIES, &s.settings.context);
    let mut actions = row().w_full().center_y().gap(space::X2).pt(space::X1);
    if let Some(why) = error {
        actions = actions.child(
            text::para(th, th.tr(why), text::UI)
                .key("repo-error")
                .color(th.ink2)
                .shrink(),
        );
    }
    let mut out = vec![heading];
    if let Some(error) = &s.settings.error {
        out.push(super::view::failure(th, "settings-error", error));
    }
    out.extend([
        form,
        switch,
        actions
            .child(el().grow(1.0))
            .child(
                theme::button(th, "repo-cancel", th.tr("Cancel"), Tone::Quiet)
                    .on_press(|s: &mut State| s.settings.repositories = None),
            )
            .child(
                theme::button(th, "repo-save", th.tr("Save layout"), Tone::Primary)
                    .disabled(error.is_some() || busy)
                    .on_press(save),
            ),
    ]);
    out
}

pub(super) fn view(s: &State, th: &Theme, def: &'static Def) -> El {
    if !matches!(s.settings.context, Level::Project { .. }) {
        return action_row(
            th,
            th.tr(def.title),
            th.tr("Choose a project above to group repositories in new threads."),
            el(),
        );
    }
    let members = saved(s);
    let busy = super::saving(s, REPOSITORIES, &s.settings.context);
    let mut buttons = row().center_y().gap(space::X2);
    if busy {
        buttons = buttons.child(text::line(th, th.tr("Saving"), text::UI).color(th.ink2));
    } else {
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
