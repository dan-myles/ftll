//! The project's display name and mark, edited together from its menu or the swarm title.

use super::sheet::{actions, field, labelled, sheet};
use crate::i18n::Translate;
use ftll_design::theme::brand;
use ftll_protocol::sidebar::{ProjectColor, ProjectIcon, project_name};
use ftll_protocol::{Command, ProjectId};
use rune::{Color, El, TextEdit, col, el, row};

use crate::State;
use crate::theme::parts::{Button, Keys, Look, Tone};
use crate::theme::{self, Theme, icon, motion, radius, size, space, text};

#[derive(Debug)]
pub struct Editor {
    project: ProjectId,
    details: bool,
    name: TextEdit,
    icon: Option<ProjectIcon>,
    color: Option<ProjectColor>,
}

impl State {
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
            details: false,
            name,
            icon: p.sidebar.icon,
            color: p.sidebar.color,
        });
    }

    pub(crate) fn show_identity(&mut self, project: ProjectId) {
        self.edit_identity(project);
        if let Some(edit) = &mut self.organize.identity {
            edit.details = true;
        }
    }

    pub(super) fn start_identity_edit(&mut self) -> bool {
        let Some(edit) = self.organize.identity.as_ref().filter(|e| e.details) else {
            return false;
        };
        let project = edit.project.clone();
        self.organize.identity = None;
        self.edit_identity(project);
        true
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

fn swatch(color: ProjectColor) -> Color {
    use ProjectColor::*;
    brand::PROJECT_COLORS[match color {
        Mint => 0,
        Blue => 1,
        Coral => 2,
        Gold => 3,
        Mauve => 4,
        Gray => 5,
    }]
}

pub(crate) fn mark(icon: ProjectIcon, color: Option<ProjectColor>, th: &Theme) -> El {
    let glyph = match icon {
        ProjectIcon::Branch => &icon::GIT_BRANCH,
        ProjectIcon::Web => &icon::GLOBE,
        ProjectIcon::Terminal => &icon::TERMINAL,
        ProjectIcon::Server => &icon::SERVER,
        ProjectIcon::Docs => &icon::FILE_TEXT,
        ProjectIcon::Bot => &icon::BOT,
        ProjectIcon::Tools => &icon::WRENCH,
    };
    icon::small(glyph, color.map_or(th.ink2, swatch))
}

fn details(s: &State, th: &Theme, edit: &Editor) -> El {
    let p = brand::palette(th);
    let title = localized!(th, "Project identity", "Identidad del proyecto");
    let body = sheet(th, "project-identity-details", &title);
    let Some(project) = s.store.shell.projects.iter().find(|p| p.id == edit.project) else {
        return body.child(actions(th).child(super::view::cancel(th, "identity-cancel")));
    };
    let initial = project
        .name
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string();
    let tile = row()
        .size(42., 42.)
        .center()
        .radius(brand::RADIUS_PROJECT)
        .fill(project.sidebar.color.map_or(p.input, swatch))
        .child(text::line(th, initial, brand::geist(21., 600., 32.)).color(
            if project.sidebar.color.is_some() {
                brand::project_ink()
            } else {
                p.foreground
            },
        ));
    // Only show a clone address safe for sharing. Keep credentials out of the dialog.
    let remote = project
        .remote
        .as_deref()
        .filter(|url| ftll_protocol::repos::RepoKey::remote(url).is_some())
        .or_else(|| project.repo.as_ref().map(|repo| repo.as_str()));
    let header = row().w_full().center_y().gap(13.).child(tile).child(
        col()
            .grow(1.)
            .shrink()
            .min_w(0.)
            .child(text::clipped(th, &project.name, brand::PROJECT_NAME).color(p.foreground))
            .children(
                remote.map(|r| text::clipped(th, r, brand::mono(13., 400., 20.)).color(p.muted_foreground)),
            ),
    );
    let line = |label: &str, value: &str| {
        row()
            .w_full()
            .center_y()
            .gap(13.)
            .h(58.)
            .border_sides(theme::glass::TOP, p.border)
            .child(text::line(th, label, brand::BODY).color(p.muted_foreground))
            .child(el().grow(1.))
            .child(
                text::clipped(th, value, brand::BODY)
                    .color(p.foreground)
                    .shrink()
                    .min_w(0.),
            )
    };
    body.child(header)
        .child(
            col()
                .w_full()
                .child(line(
                    &localized!(th, "Display name", "Nombre visible"),
                    &project.name,
                ))
                .child(line(th.tr("Folder"), &project.path)),
        )
        .child(
            actions(th)
                .child(super::view::cancel(th, "identity-cancel"))
                .child(
                    theme::button_keys(
                        th,
                        "identity-edit",
                        &localized!(th, "Edit identity", "Editar identidad"),
                        Tone::Primary,
                        Keys::Return,
                    )
                    .on_press(|s: &mut State| {
                        s.start_identity_edit();
                    }),
                ),
        )
}

fn colors(th: &Theme, selected: Option<ProjectColor>) -> El {
    use ProjectColor::*;
    let options = [
        (Mint, "mint", localized!(th, "Mint", "Menta")),
        (Blue, "blue", localized!(th, "Blue", "Azul")),
        (Coral, "coral", localized!(th, "Coral", "Coral")),
        (Gold, "gold", localized!(th, "Gold", "Dorado")),
        (Mauve, "mauve", localized!(th, "Mauve", "Malva")),
        (Gray, "gray", localized!(th, "Gray", "Gris")),
    ];
    let label = localized!(th, "Color", "Color");
    let choices = row()
        .role("radiogroup")
        .label(label.clone())
        .focus_group()
        .gap(12.)
        .children(options.into_iter().map(|(color, key, name)| {
            let active = Some(color) == selected;
            row()
                .key(format!("identity-color-{key}"))
                .role("radio")
                .label(name.clone())
                .help(name)
                .focusable(true)
                .focus_on_press()
                .focus_selected(active)
                .tab_always(true)
                .checked(active)
                .hit()
                .size(31., 31.)
                .radius(brand::RADIUS_INPUT)
                .center()
                .fill(swatch(color))
                .children(active.then(|| icon::small(&icon::CHECK, brand::project_ink())))
                .on_press(move |s: &mut State| {
                    if let Some(edit) = &mut s.organize.identity {
                        edit.color = Some(color);
                    }
                })
        }));
    labelled(th, &label, choices)
}

pub(super) fn dialog(s: &State, th: &Theme) -> Option<El> {
    use ProjectIcon::*;
    let edit = s.organize.identity.as_ref()?;
    if edit.details {
        return Some(details(s, th, edit));
    }
    let p = brand::palette(th);
    let label = localized!(th, "Display name", "Nombre visible");
    let field = field(
        th,
        &edit.name,
        "identity-name",
        &label,
        th.tr("Project name"),
        false,
    )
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
            |i| mark(i, None, th),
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
    Some(
        sheet(
            th,
            "project-identity",
            &localized!(th, "Edit project identity", "Editar identidad del proyecto"),
        )
        .child(
            col()
                .w_full()
                .gap(space::X1)
                // Keep the caret and the icon choices still as the name empties.
                .child(
                    row()
                        .w_full()
                        .gap(space::X3)
                        .child(text::line(th, &label, brand::geist(14., 500., 21.)).color(p.foreground))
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
                .gap(space::X1)
                .child(text::line(th, th.tr("Icon"), text::UI_STRONG).color(th.ink))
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
        .child(colors(th, edit.color))
        .child(
            text::para(
                th,
                localized!(
                    th,
                    "Changing the display name leaves the folder and remote unchanged.",
                    "Cambiar el nombre visible no cambia la carpeta ni el remoto."
                ),
                brand::geist(14., 400., 21.),
            )
            .color(p.muted_foreground),
        )
        .child(
            actions(th)
                .child(super::view::cancel(th, "identity-cancel"))
                .child(
                    Button::new(th.tr("Save changes"))
                        .tone(Tone::Primary)
                        .keys(Keys::Return)
                        .look(if error.is_some() {
                            Look::Disabled
                        } else {
                            Look::Rest
                        })
                        .build(th)
                        .key("identity-save")
                        .on_press(State::save_identity),
                ),
        ),
    )
}

pub fn scene(s: &mut State) {
    crate::hub::scenes::page(s);
    s.store.shell.projects[0].sidebar.icon = Some(ProjectIcon::Branch);
    s.sidebar.list = Default::default();
}

pub fn details_scene(s: &mut State) {
    scene(s);
    let project = &mut s.store.shell.projects[0];
    project.name = "FTLL desktop".into();
    project.sidebar.color = Some(ProjectColor::Mint);
    project.remote = Some("git@github.com:dan/ftll.git".into());
    s.show_identity("p-ftll".into());
}

pub fn edit_scene(s: &mut State) {
    details_scene(s);
    s.edit_identity("p-ftll".into());
}
