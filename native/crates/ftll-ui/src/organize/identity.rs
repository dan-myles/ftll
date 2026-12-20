//! The project's display name and mark, edited together from its menu or the swarm title.

use crate::i18n::Translate;
use crate::theme::font;
use ftll_design::theme::brand::{self, geist, palette};
use ftll_protocol::sidebar::{ProjectColor, ProjectIcon, project_name};
use ftll_protocol::{Command, ProjectId};
use rune::{El, TextEdit, col, el, row, text_input};

use crate::State;
use crate::theme::{self, Theme, icon, motion, radius, size, space, text};
use crate::widgets::FormSheet;

#[derive(Debug)]
pub struct Editor {
    project: ProjectId,
    name: TextEdit,
    icon: Option<ProjectIcon>,
    color: Option<ProjectColor>,
}

impl State {
    pub(crate) fn project_details(&mut self, project: ProjectId) {
        self.sidebar.menu = None;
        self.organize.details = Some(project);
    }

    pub(super) fn edit_project_details(&mut self) {
        if let Some(project) = self.organize.details.take() {
            self.edit_identity(project);
        }
    }

    pub(crate) fn edit_identity(&mut self, project: ProjectId) {
        self.sidebar.menu = None;
        let Some(p) = self.store.shell.projects.iter().find(|p| p.id == project) else {
            return;
        };
        let mut name = TextEdit::new(&p.name);
        name.set_selection(0, name.text.len());
        name.focused = true;
        self.organize.identity = Some(Editor {
            project,
            name,
            icon: p.sidebar.icon,
            color: None,
        });
    }

    fn save_identity(&mut self) {
        let Some(edit) = &self.organize.identity else {
            return;
        };
        let Ok(name) = project_name(&edit.name.text) else {
            return;
        };
        let command = Command::ProjectIdentity {
            project: edit.project.clone(),
            name: name.to_owned(),
            icon: edit.icon,
            color: edit.color,
        };
        if self.sidebar_send(command).is_some() {
            self.close_organize();
        }
    }
}

pub(crate) fn color(th: &Theme, choice: ProjectColor) -> rune::Color {
    use ProjectColor::*;
    let [mint, blue, coral, gold, mauve, slate] = brand::project_colors(th);
    match choice {
        Mint => mint,
        Blue => blue,
        Coral => coral,
        Gold => gold,
        Mauve => mauve,
        Slate => slate,
    }
}

pub(crate) fn mark(icon: Option<ProjectIcon>, ink: rune::Color) -> El {
    icon::small(icon.map_or(&icon::GIT_BRANCH, glyph), ink)
}

fn glyph(icon: ProjectIcon) -> &'static rune::Icon {
    match icon {
        ProjectIcon::Branch => &icon::GIT_BRANCH,
        ProjectIcon::Web => &icon::GLOBE,
        ProjectIcon::Terminal => &icon::TERMINAL,
        ProjectIcon::Server => &icon::SERVER,
        ProjectIcon::Docs => &icon::FILE_TEXT,
        ProjectIcon::Bot => &icon::BOT,
        ProjectIcon::Tools => &icon::WRENCH,
    }
}

fn detail(th: &Theme, label: &str, value: &str) -> El {
    col()
        .w_full()
        .min_h(58.)
        .justify_center()
        .gap(3.)
        .border_sides(theme::glass::TOP, palette(th).border)
        .child(text::line(th, label, geist(15., 500., 23.)).color(th.ink))
        .child(
            text::para(th, value, font::UI)
                .wrap_anywhere()
                .w_full()
                .color(th.ink2),
        )
}

pub(super) fn details(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    let id = s.organize.details.as_ref()?;
    let project = s.store.shell.projects.iter().find(|p| p.id == *id);
    let title = localized!(th, "Project identity", "Identidad del proyecto");
    let body = if let Some(project) = project {
        let p = palette(th);
        let monogram = project
            .name
            .chars()
            .next()
            .unwrap_or_default()
            .to_uppercase()
            .to_string();
        let mark = match project.sidebar.icon {
            Some(icon) => rune::icon(glyph(icon), icon::RAIL).color(p.background),
            None => text::line(th, monogram, geist(21., 600., 32.)).color(p.background),
        };
        // origin can include credentials. Show a shareable address or only its repository key.
        let remote = match project.remote.as_deref() {
            Some(url)
                if ftll_protocol::repos::RepoKey::remote(url).is_some()
                    && !url.contains(['?', '#'])
                    && !url.trim_start_matches("git@").contains('@') =>
            {
                url.to_owned()
            }
            Some(url) => {
                ftll_protocol::repos::RepoKey::parse(url.split(['?', '#']).next().unwrap_or_default())
                    .map_or_else(
                        || localized!(th, "Remote address hidden", "Dirección remota oculta"),
                        |repo| repo.to_string(),
                    )
            }
            None => localized!(th, "Local repository", "Repositorio local"),
        };
        let heading = row()
            .w_full()
            .center_y()
            .gap(12.)
            .child(
                el().size(42., 42.)
                    .radius(brand::RADIUS_PROJECT)
                    .fill(color(th, project.sidebar.color))
                    .center()
                    .child(mark),
            )
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .shrink()
                    .child(
                        text::clipped(th, &project.name, brand::PROJECT_NAME)
                            .w_full()
                            .color(th.ink),
                    )
                    .child(
                        text::para(th, remote, font::CAPTION)
                            .key("identity-remote")
                            .wrap_anywhere()
                            .w_full()
                            .color(th.ink2),
                    ),
            );
        let mut facts = col().w_full().child(detail(
            th,
            &localized!(th, "Display name", "Nombre visible"),
            &project.name,
        ));
        let checkout = |folder: &str, machine: &str| {
            [
                detail(th, th.tr("Folder"), folder),
                detail(th, th.tr("Machine"), machine),
            ]
        };
        if project.checkouts.is_empty() {
            let machine = match &s.store.connection {
                ftll_client::Connection::Connected { machine } => crate::machines::name_of(s, machine),
                _ => localized!(th, "Unknown", "Desconocido"),
            };
            facts = facts.children(checkout(&project.path, &machine));
        }
        for c in &project.checkouts {
            facts = facts.children(checkout(&c.path, &crate::machines::name_of(s, &c.machine)));
        }
        col().w_full().gap(21.).child(heading).child(facts)
    } else {
        text::para(
            th,
            localized!(
                th,
                "This project is no longer available.",
                "Este proyecto ya no está disponible."
            ),
            text::UI,
        )
    };
    Some(
        crate::widgets::FormSheet {
            key: "project-details",
            title,
            body,
            confirm: ftll_design::theme::onboarding::primary(
                th,
                localized!(th, "Edit identity", "Editar identidad"),
                project.is_some(),
                true,
            )
            .key("identity-edit")
            .on_press(State::edit_project_details),
            cancel: "identity-close",
        }
        .build(th, window, "identity-dismiss", State::close_organize),
    )
}

pub(super) fn dialog(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    use ProjectIcon::*;
    let edit = s.organize.identity.as_ref()?;
    let current = edit
        .color
        .or_else(|| {
            s.store
                .shell
                .projects
                .iter()
                .find(|p| p.id == edit.project)
                .map(|p| p.sidebar.color)
        })
        .unwrap_or_default();
    let name = localized!(th, "Display name", "Nombre visible");
    let field = text_input(&edit.name, th.text(geist(14., 400., 22.)))
        .key("identity-name")
        .autofocus()
        .label(name.clone())
        .placeholder(th.tr("Project name"), th.ink3)
        .color(th.ink)
        .w_full()
        .min_h(44.)
        .px(14.)
        .radius(brand::RADIUS_FIELD)
        .fill(palette(th).well)
        .border(1., palette(th).input)
        .single_line()
        .on_edit(|s: &mut State| match &mut s.organize.identity {
            Some(edit) => &mut edit.name,
            None => &mut s.git.scratch,
        })
        .on_submit(|s: &mut State, _| s.save_identity());
    let icons = [
        ("None", None),
        ("Branch", Some(Branch)),
        ("Web", Some(Web)),
        ("Terminal", Some(Terminal)),
        ("Server", Some(Server)),
        ("Document", Some(Docs)),
        ("Agent", Some(Bot)),
        ("Tools", Some(Tools)),
    ]
    .into_iter()
    .map(|(label, choice)| {
        let key = format!("identity-{}", label.to_lowercase());
        let label = th.tr(label);
        let selected = edit.icon == choice;
        let glyph = choice.map_or_else(
            || text::line(th, label, text::UI).color(th.ink2),
            |i| mark(Some(i), color(th, current)),
        );
        let item = row()
            .key(key)
            .role("radio")
            .label(label)
            .help(label)
            .checked(selected)
            .focusable(true)
            .focus_on_press()
            .focus_selected(selected)
            .tab_always(true)
            .hit()
            .h(size::CONTROL)
            .min_w(size::CONTROL)
            .px(space::X2)
            .center()
            .radius(radius::CONTROL)
            .child(glyph)
            .on_press(move |s: &mut State| {
                if let Some(edit) = &mut s.organize.identity {
                    edit.icon = choice;
                }
            });
        if selected {
            item.child(
                el().key("identity-lit")
                    .absolute(0., 0.)
                    .w_full()
                    .h_full()
                    .radius(radius::CONTROL)
                    .fill(th.select)
                    .paint_order(-1)
                    .matched("identity-lit")
                    .matched_in_place()
                    .matched_motion(motion::SNAP),
            )
        } else {
            motion::hover(item, th.hover)
        }
    });
    let error = project_name(&edit.name.text).err().map(|e| th.tr(e));
    use ProjectColor::*;
    let swatches = [
        ("mint", Mint, localized!(th, "Mint", "Menta")),
        ("blue", Blue, localized!(th, "Blue", "Azul")),
        ("coral", Coral, localized!(th, "Coral", "Coral")),
        ("gold", Gold, localized!(th, "Gold", "Oro")),
        ("mauve", Mauve, localized!(th, "Mauve", "Malva")),
        ("slate", Slate, localized!(th, "Slate", "Pizarra")),
    ]
    .into_iter()
    .map(|(key, choice, label)| {
        let selected = current == choice;
        motion::press(
            row()
                .key(format!("identity-color-{key}"))
                .role("radio")
                .label(label.clone())
                .help(label)
                .checked(selected)
                .focusable(true)
                .focus_on_press()
                .focus_selected(selected)
                .tab_always(true)
                .hit()
                .center()
                .size(31., 31.)
                .radius(brand::RADIUS_FIELD)
                .fill(color(th, choice))
                .children(selected.then(|| {
                    icon::small(&icon::CHECK, palette(th).background)
                        .key("color-check")
                        .matched("identity-color")
                        .matched_in_place()
                        .matched_motion(motion::SNAP)
                }))
                .on_press(move |s: &mut State| {
                    if let Some(edit) = &mut s.organize.identity {
                        edit.color = Some(choice);
                    }
                }),
        )
    });
    let colors = localized!(th, "Color", "Color");
    let body = col()
        .w_full()
        .gap(21.)
        .child(
            col()
                .w_full()
                .gap(8.)
                .child(
                    row()
                        .w_full()
                        .gap(space::X3)
                        .child(text::line(th, name, geist(14., 500., 21.)).color(th.ink))
                        .children(error.map(|e| {
                            motion::screen(
                                text::para(th, e, text::UI)
                                    .key("identity-error")
                                    .shrink()
                                    .color(th.fail),
                            )
                        })),
                )
                .child(field),
        )
        .child(
            col()
                .w_full()
                .gap(8.)
                .child(text::line(th, th.tr("Icon"), brand::SECTION).color(th.ink))
                .child(
                    row()
                        .role("radiogroup")
                        .label(th.tr("Icon"))
                        .focus_group()
                        .gap(space::X1)
                        .wrap()
                        .children(icons),
                ),
        )
        .child(text::line(th, &colors, brand::SECTION).color(th.ink))
        .child(
            row()
                .role("radiogroup")
                .label(colors)
                .focus_group()
                .gap(12.)
                .wrap()
                .children(swatches),
        )
        .child(
            text::para(
                th,
                localized!(
                    th,
                    "Changing the display name leaves the folder and remote unchanged.",
                    "Cambiar el nombre visible no cambia la carpeta ni el remoto."
                ),
                geist(14., 400., 21.),
            )
            .w_full()
            .color(th.ink2),
        );
    Some(
        FormSheet {
            key: "project-identity",
            title: localized!(th, "Edit project identity", "Editar identidad del proyecto"),
            body,
            confirm: FormSheet::primary(
                th,
                "identity-save",
                localized!(th, "Save changes", "Guardar cambios"),
                error.is_none(),
                |s, _| s.save_identity(),
            ),
            cancel: "identity-cancel",
        }
        .build(th, window, "identity-edit-dismiss", State::close_organize),
    )
}

pub fn scene(s: &mut State) {
    crate::hub::scenes::page(s);
    s.store.shell.projects[0].sidebar.icon = Some(ProjectIcon::Branch);
    s.sidebar.list = Default::default();
}

pub fn edit_scene(s: &mut State) {
    scene(s);
    s.edit_identity("p-ftll".into());
}
