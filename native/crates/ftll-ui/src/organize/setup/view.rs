use super::super::sheet::{actions, field, labelled};
use super::Setup;
use crate::State;
use crate::i18n::Translate;
use crate::theme::{
    self, Theme, glass, icon,
    parts::{self, Keys, Tone},
    text,
};
use ftll_design::theme::brand;
use rune::{El, TextEdit, col, row};

fn branch(s: &State, th: &Theme, d: &Setup) -> El {
    let p = brand::palette(th);
    let current = localized!(s, "Current branch", "Rama actual");
    let selected = d.base.text.trim();
    let name = if selected.is_empty() { &current } else { selected };
    row()
        .key("setup-branches")
        .w(200.)
        .shrink()
        .min_w(0.)
        .h(37.)
        .center_y()
        .gap(12.)
        .px(12.)
        .border(1., p.input)
        .radius(brand::RADIUS_INPUT)
        .label(name.to_owned())
        .role("button")
        .expanded(d.choosing)
        .focusable(true)
        .hit()
        .disabled(d.saving)
        .child(
            text::clipped(th, name, brand::geist(14., 400., 21.))
                .grow(1.)
                .shrink()
                .min_w(0.)
                .color(p.foreground),
        )
        .child(icon::small(&icon::CHEVRON_DOWN, p.muted_foreground))
        .on_press(State::setup_branches)
}

fn branches(th: &Theme, d: &Setup) -> El {
    let label = localized!(th, "Base branch", "Rama base");
    let current = localized!(th, "Current branch", "Rama actual");
    let input = field(th, &d.base, "setup-base", &label, &current, true)
        .on_edit(|s: &mut State| match &mut s.organize.setup {
            Some(d) => &mut d.base,
            None => &mut s.git.scratch,
        })
        .on_submit(|s: &mut State, _| {
            if let Some(d) = &mut s.organize.setup {
                d.choosing = false;
            }
        });
    let choices = std::iter::once("")
        .chain(d.refs.iter().map(String::as_str))
        .enumerate()
        .map(|(index, name)| {
            let title = if name.is_empty() { &current } else { name };
            let value = name.to_owned();
            theme::button(th, &format!("setup-ref-{index}"), title, Tone::Quiet).on_press(
                move |s: &mut State| {
                    if let Some(d) = &mut s.organize.setup {
                        d.base = TextEdit::new(&value);
                        d.choosing = false;
                    }
                },
            )
        });
    col().w_full().gap(8.).child(input).child(
        col()
            .w_full()
            .max_h(152.)
            .scroll(Default::default())
            .children(choices),
    )
}

fn form(s: &State, th: &Theme, d: &Setup) -> El {
    let p = brand::palette(th);
    let setup = localized!(s, "Setup script", "Script de preparación");
    let run = localized!(s, "Run script", "Script de ejecución");
    let script = |label: &str, key: &str, edit: &TextEdit, select: fn(&mut Setup) -> &mut TextEdit| {
        labelled(
            th,
            label,
            field(th, edit, key, label, "", true)
                .disabled(d.saving)
                .on_edit(move |s: &mut State| match &mut s.organize.setup {
                    Some(d) => select(d),
                    None => &mut s.git.scratch,
                })
                .on_submit(|s: &mut State, _| s.save_project_setup()),
        )
    };
    let option = |label: &str, description: &str, control: El| {
        row()
            .w_full()
            .min_h(68.)
            .center_y()
            .gap(13.)
            .border_sides(glass::TOP, p.border)
            .child(
                col()
                    .grow(1.)
                    .shrink()
                    .min_w(0.)
                    .gap(3.)
                    .child(text::para(th, label, brand::geist(15., 500., 23.)).color(p.foreground))
                    .child(text::para(th, description, text::UI).color(p.muted_foreground)),
            )
            .child(control)
    };
    let use_worktree = localized!(th, "Use a worktree", "Usar un árbol de trabajo");
    let toggle = parts::switch(th, "setup-worktree", d.worktree)
        .checked(d.worktree)
        .label(use_worktree.clone())
        .disabled(d.saving)
        .on_press(|s: &mut State| {
            if let Some(d) = &mut s.organize.setup {
                d.worktree = !d.worktree;
            }
        });
    let heading = |title: &str| text::line(th, title, brand::geist(16., 550., 24.)).color(p.foreground);
    col()
        .w_full()
        .gap(27.)
        .child(
            col()
                .w_full()
                .gap(13.)
                .child(heading(&localized!(
                    s,
                    "Run when a worktree opens",
                    "Al abrir un árbol de trabajo"
                )))
                .child(script(&setup, "setup-command", &d.setup, |d| &mut d.setup))
                .child(script(&run, "setup-run", &d.run, |d| &mut d.run)),
        )
        .child(
            col()
                .w_full()
                .gap(13.)
                .child(heading(&localized!(th, "Source control", "Control de versiones")))
                .child(
                    col()
                        .w_full()
                        .child(option(
                            &localized!(th, "Base branch", "Rama base"),
                            &localized!(
                                th,
                                "New worktrees start here.",
                                "Los nuevos árboles de trabajo empiezan aquí."
                            ),
                            branch(s, th, d),
                        ))
                        .children(d.choosing.then(|| branches(th, d)))
                        .child(option(
                            &use_worktree,
                            &localized!(
                                th,
                                "Keep changes separate from the main checkout.",
                                "Separa los cambios de la copia principal."
                            ),
                            toggle,
                        )),
                ),
        )
}

pub(crate) fn page(s: &State, th: &Theme, d: &Setup) -> El {
    let p = brand::palette(th);
    let Some(project) = s.store.shell.projects.iter().find(|p| p.id == d.project) else {
        return col();
    };
    let title = localized!(s, "Set up {}", "Configurar {}", project.name);
    let mut matching = project.checkouts.iter().filter(|c| c.path == project.path);
    let location = match (matching.next(), matching.next()) {
        (Some(checkout), None) => format!(
            "{} / {}",
            crate::machines::name_of(s, &checkout.machine),
            project.path
        ),
        _ => project.path.clone(),
    };
    let mut content = col().w_full().max_w(836.).gap(27.).child(
        col()
            .w_full()
            .gap(6.)
            .child(text::clipped(th, &title, brand::geist(32., 450., 40.)).color(p.foreground))
            .child(text::clipped(th, location, brand::geist(15., 400., 23.)).color(p.muted_foreground)),
    );
    if d.loaded() {
        content = content.child(form(s, th, d));
    } else if d.waiting() {
        content = content.child(
            text::line(th, th.tr("Loading"), text::UI)
                .key("setup-loading")
                .color(p.muted_foreground),
        );
    }
    if let Some(message) = &d.error {
        let message = match (d.scripts_saved, d.defaults_saved) {
            (true, false) => localized!(
                s,
                "Scripts saved. {message}",
                "Se guardaron los scripts. {message}"
            ),
            (false, true) => localized!(
                s,
                "Worktree settings saved. {message}",
                "Se guardó la configuración del árbol. {message}"
            ),
            _ => message.clone(),
        };
        let id = project.id.clone();
        content = content.child(
            row()
                .w_full()
                .center_y()
                .gap(12.)
                .child(
                    text::para(th, message, text::UI)
                        .key("setup-error")
                        .color(p.destructive)
                        .grow(1.)
                        .shrink(),
                )
                .child(
                    theme::button(
                        th,
                        "setup-reload",
                        &localized!(th, "Reload setup", "Recargar configuración"),
                        Tone::Secondary,
                    )
                    .disabled(d.waiting())
                    .on_press(move |s: &mut State| s.open_project_setup(id.clone())),
                ),
        );
    }
    let save = if d.saving {
        th.tr("Saving").to_owned()
    } else {
        localized!(s, "Save setup", "Guardar configuración")
    };
    content = content.child(
        actions(th)
            .child(
                theme::button(
                    th,
                    "setup-skip",
                    &localized!(s, "Skip for now", "Omitir por ahora"),
                    Tone::Quiet,
                )
                .disabled(d.saving)
                .on_press(|s: &mut State| s.organize.setup = None),
            )
            .child(
                theme::button_keys(th, "setup-save", &save, Tone::Primary, Keys::Return)
                    .disabled(d.waiting() || !d.loaded())
                    .on_press(State::save_project_setup),
            ),
    );
    col()
        .key("project-setup")
        .role("main")
        .label(title)
        .w_full()
        .grow(1.)
        .h(0.)
        .shrink()
        .scroll(Default::default())
        .items_center()
        .px(24.)
        .py(50.)
        .child(content)
}
