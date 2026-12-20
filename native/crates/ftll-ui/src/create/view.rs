//! New project and Publish, as sheets over the window.

use crate::i18n::Translate;
use crate::theme::font;
use rune::{El, Key, KeyEvent, Tx, col, row, text_input};

use crate::app::State;
use crate::theme::parts;
use crate::theme::{Status, Theme, glass, icon, motion, space, text};
use crate::widgets;
use ftll_design::theme::brand::{self, geist, palette};

pub(super) fn field(th: &Theme) -> El {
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

pub(super) fn labelled(th: &Theme, label: String, field: El) -> El {
    col()
        .w_full()
        .gap(space::X2)
        .child(text::line(th, label, geist(14., 500., 21.)).color(th.ink))
        .child(field)
}

pub(super) fn error_line(th: &Theme, key: &str, error: Option<&String>) -> Option<El> {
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

fn machines(s: &State, th: &Theme, dialog: &super::NewProject) -> El {
    let selected = dialog.machine.as_ref().or_else(|| crate::machines::home(s));
    let name = selected
        .map(|id| crate::machines::name_of(s, id))
        .unwrap_or_else(|| {
            if s.store.fleet.is_none() {
                localized!(th, "Home machine", "Equipo principal")
            } else {
                localized!(th, "Choose a machine", "Elige un equipo")
            }
        });
    let options = s
        .store
        .fleet
        .iter()
        .flat_map(|fleet| &fleet.machines)
        .filter(|m| m.machine.status == ftll_protocol::machine::MachineStatus::Online);
    let can_pick = options.clone().any(|m| Some(&m.machine.id) != selected);
    let button = field(th)
        .key("new-project-machines")
        .label(name.clone())
        .child(
            text::clipped(th, name, geist(14., 400., 22.))
                .key("new-project-machine")
                .grow(1.)
                .shrink()
                .color(th.ink),
        )
        .children(can_pick.then(|| rune::icon(&icon::CHEVRON_DOWN, 14.).color(th.ink2)));
    let mut picker = col()
        .w_full()
        .gap(space::X1)
        .child(if can_pick || dialog.choosing_machine {
            motion::hover(
                button
                    .role("button")
                    .hit()
                    .focusable(true)
                    .expanded(dialog.choosing_machine)
                    .on_press(|s: &mut State| {
                        if let Some(d) = &mut s.create.new {
                            d.choosing_machine = !d.choosing_machine;
                        }
                    }),
                th.hover,
            )
        } else {
            button
        });
    if dialog.choosing_machine {
        for m in options {
            let id = m.machine.id.clone();
            let label = m.machine.display_name().to_owned();
            picker = picker.child(motion::hover(
                row()
                    .key(format!("new-project-machine-{id}"))
                    .role("button")
                    .hit()
                    .focusable(true)
                    .label(label.clone())
                    .w_full()
                    .h(34.)
                    .px(14.)
                    .center_y()
                    .radius(brand::RADIUS_CARD)
                    .child(
                        text::clipped(th, label, text::SCRIPT_MENU)
                            .grow(1.)
                            .shrink()
                            .color(th.ink),
                    )
                    .children((Some(&id) == selected).then(|| icon::small(&icon::CHECK, th.ink)))
                    .on_press(move |s: &mut State| s.new_project_on(Some(id.clone()))),
                th.hover,
            ));
        }
    }
    picker
}

fn new_project(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    let d = s.create.new.as_ref()?;
    let busy = d.sending.is_some();
    let slug = ftll_protocol::repo::project_slug(&d.name.text);
    let parent = d.folder.text.trim();
    let destination = match &slug {
        Some(slug) if parent.is_empty() => format!("~/Developer/{slug}"),
        Some(slug) => format!("{}/{slug}", parent.trim_end_matches('/')),
        None => "~/Developer".into(),
    };
    let name = text_input(&d.name, th.text(geist(14., 400., 22.)))
        .key("new-project-name")
        .label(th.tr("Project name"))
        .placeholder(th.tr("My app"), th.ink3)
        .color(th.ink)
        .single_line()
        .py(11.)
        .grow(1.)
        .shrink()
        .w(0.)
        .on_edit(|s: &mut State| match &mut s.create.new {
            Some(d) => &mut d.name,
            None => &mut s.git.scratch,
        })
        .on_submit(|s: &mut State, _| s.submit_new_project());
    let path_style = font::CODE;
    let folder = text_input(&d.folder, th.text(path_style))
        .key("new-project-folder")
        .label(localized!(th, "Parent folder", "Carpeta superior"))
        .placeholder(destination.clone(), th.ink)
        .color(th.ink)
        .single_line()
        .py(11.)
        .grow(1.)
        .shrink()
        .w(0.)
        .on_edit(|s: &mut State| match &mut s.create.new {
            Some(d) => &mut d.folder,
            None => &mut s.git.scratch,
        })
        .on_submit(|s: &mut State, _| s.submit_new_project());
    let folder = col()
        .w_full()
        .gap(space::X1)
        .child(
            field(th)
                .key("new-project-lands")
                .label(destination.clone())
                .child(folder),
        )
        .children((!parent.is_empty() && slug.is_some()).then(|| {
            text::para(th, destination, text::TURN_DETAIL)
                .key("new-project-destination")
                .wrap_anywhere()
                .color(th.ink2)
        }));
    let git = row()
        .key("new-project-git")
        .w_full()
        .gap(10.)
        .items_start()
        .child(rune::icon(&icon::GIT_BRANCH, 17.).mt(2.).color(th.ink2))
        .child(
            col()
                .grow(1.)
                .shrink()
                .gap(3.)
                .child(
                    text::line(
                        th,
                        localized!(th, "Creates a Git repository", "Crea un repositorio Git"),
                        geist(14., 500., 21.),
                    )
                    .color(th.ink),
                )
                .child(
                    text::para(
                        th,
                        localized!(
                            th,
                            "FTLL uses Git to track changes in every project.",
                            "FTLL usa Git para registrar los cambios de cada proyecto."
                        ),
                        text::TURN_DETAIL,
                    )
                    .color(th.ink2),
                ),
        );
    let offline =
        (!d.available(s)).then(|| localized!(th, "Choose an online machine.", "Elige un equipo en línea."));
    let body = col()
        .w_full()
        .gap(21.)
        .disabled(busy)
        .child(labelled(th, th.tr("Project name").into(), field(th).child(name)))
        .child(labelled(th, th.tr("Machine").into(), machines(s, th, d)))
        .child(labelled(th, th.tr("Folder").into(), folder))
        .child(git)
        .children(error_line(
            th,
            "new-project-error",
            offline.as_ref().or(d.error.as_ref()),
        ));
    let action = if busy {
        th.tr("Creating…").into()
    } else {
        localized!(th, "Create project", "Crear proyecto")
    };
    let ready = !busy && slug.is_some() && !d.choosing_machine && offline.is_none();
    Some(
        widgets::FormSheet {
            key: "new-project",
            title: th.tr("New project").into(),
            body,
            confirm: widgets::FormSheet::primary(th, "new-project-go", action, ready, |s, _| {
                s.submit_new_project()
            }),
            cancel: "new-project-cancel",
        }
        .build(th, window, "new-project-dismiss", State::close_new_publish),
    )
}

/// The dialogs, over the window, while one is open or its glass is leaving.
pub fn overlays(s: &State, th: &Theme, window: (f32, f32)) -> Vec<El> {
    let leaving = s.appearance.blur.holder() == Some(super::GLASS);
    if !s.create.dialog() && !leaving {
        return Vec::new();
    }
    let th = glass::admitted(th, s.create.admission);
    let content = new_project(s, &th, window).or_else(|| super::publish::sheet(s, &th, window));
    vec![widgets::sheet_with(
        &th,
        "create-dialog",
        super::GLASS,
        content,
        dismiss,
        State::admit_new_publish,
        glass::dialog,
    )]
}

fn dismiss(s: &mut State) {
    if let Some(d) = &mut s.create.new
        && d.choosing_machine
    {
        d.choosing_machine = false;
    } else {
        s.close_new_publish();
    }
}

/// Escape closes the open dialog; Return presses its main button.
pub fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.create.dialog() {
        return false;
    }
    match key.key {
        Key::Escape => {
            dismiss(s);
            true
        }
        // A bare Return must never answer a waiting approval behind this sheet.
        Key::Enter
            if s.create
                .publish
                .as_ref()
                .is_some_and(|p| p.hooks.is_some() || p.choosing_owner) =>
        {
            if tx.focused() == Some("git-hook-allow") {
                s.approve_publish();
            }
            true
        }
        Key::Enter if s.create.publish.as_ref().is_some_and(|p| p.url.is_some()) => {
            super::publish::open(s, tx);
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
