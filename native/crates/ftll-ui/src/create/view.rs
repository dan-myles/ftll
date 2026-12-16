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

/// The dialogs, over the window, while one is open or its glass is leaving.
pub fn overlays(s: &State, th: &Theme, window: (f32, f32)) -> Vec<El> {
    let leaving = s.appearance.blur.holder() == Some(super::GLASS);
    if !s.create.dialog() && !leaving {
        return Vec::new();
    }
    let th = glass::admitted(th, s.create.admission);
    let content = new_project(s, &th).or_else(|| super::publish::sheet(s, &th, window));
    vec![widgets::sheet_with(
        &th,
        "create-dialog",
        super::GLASS,
        content,
        State::close_new_publish,
        State::admit_new_publish,
        if s.create.publish.is_some() {
            glass::dialog
        } else {
            glass::sheet
        },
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
