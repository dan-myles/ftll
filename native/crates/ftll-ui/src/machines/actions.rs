use std::{borrow::Cow, collections::HashSet, rc::Rc};

use ftll_design::theme::brand;
use ftll_protocol::link::Role;
use ftll_protocol::machine::{DeviceStatus, Fleet, Machine};
use ftll_protocol::{Command, MachineId, Shelf};
use rune::{Align, El, GrowthSpec, ScrollSpec, Side, TextEdit, col, el, row, text_input};

use super::{Asked, fleet, home, machine, name_of};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{Keys, Tone};
use crate::theme::{Theme, glass, icon, motion, parts, radius, space, text};
use crate::widgets;

pub(super) enum Action {
    Menu(MachineId),
    Rename(MachineId, Box<TextEdit>),
    Remirror(MachineId),
    Threads(MachineId),
}

impl Action {
    pub(super) fn available(&self, fleet: &Fleet) -> bool {
        match self {
            Self::Menu(id) | Self::Threads(id) => fleet.machine(id).is_some(),
            Self::Rename(id, _) => fleet.admin && fleet.machine(id).is_some(),
            Self::Remirror(id) => {
                fleet.admin && fleet.machine(id).is_some_and(|m| m.machine.diverged.is_some())
            }
        }
    }
}

pub(super) fn trigger(th: &Theme, m: &Machine) -> El {
    let id = m.id.clone();
    let name = m.display_name();
    parts::icon_button(
        th,
        &icon::ELLIPSIS,
        &localized!(th, "Actions for {name}", "Acciones de {name}"),
    )
    .key(format!("machine-actions-{id}"))
    .on_press(move |s: &mut State| s.machines.action = Some(Action::Menu(id.clone())))
}

fn item(th: &Theme, key: String, label: String) -> El {
    let p = brand::palette(th);
    motion::hover(
        row()
            .key(key)
            .role("menuitem")
            .label(label.clone())
            .focusable(true)
            .hit()
            .w_full()
            .h(34.)
            .px(11.)
            .gap(12.)
            .center_y()
            .radius(radius::EXCERPT)
            .child(text::line(th, label, brand::geist(14., 450., 21.)).color(p.foreground)),
        p.input,
    )
}

pub(super) fn menu(s: &State, th: &Theme) -> Option<El> {
    let Action::Menu(id) = s.machines.action.as_ref()? else {
        return None;
    };
    let fleet = fleet(s)?;
    let m = &fleet.machine(id)?.machine;
    let p = brand::palette(th);
    let mut rows = col()
        .key("machine-actions-menu")
        .role("menu")
        .w(236.)
        .padding(6.)
        .gap(1.);
    if fleet.admin {
        let id = id.clone();
        rows = rows.child(
            item(
                th,
                format!("rename-{id}"),
                localized!(th, "Rename…", "Cambiar nombre…"),
            )
            .on_press(move |s: &mut State| {
                s.machines.action = Some(Action::Rename(
                    id.clone(),
                    Box::new(TextEdit::new(name_of(s, &id))),
                ));
            }),
        );
    }
    rows = rows.child(
        item(
            th,
            format!("threads-{id}"),
            localized!(th, "Open threads", "Abrir hilos"),
        )
        .on_press({
            let id = id.clone();
            move |s: &mut State| s.machines.action = Some(Action::Threads(id.clone()))
        }),
    );
    if fleet.admin {
        let again = item(
            th,
            format!("remirror-{id}"),
            localized!(th, "Mirror again…", "Volver a sincronizar…"),
        );
        rows = rows.child(if m.diverged.is_some() {
            let id = id.clone();
            again.on_press(move |s: &mut State| s.machines.action = Some(Action::Remirror(id.clone())))
        } else {
            again.disabled(true).opacity(0.55).help(localized!(
                th,
                "Available when the machine’s history goes backwards.",
                "Disponible si el historial del equipo retrocede."
            ))
        });
        if home(s) != Some(id)
            && crate::boat::rented_as(s, id).is_none()
            && let Some(device) = fleet
                .devices
                .iter()
                .find(|d| d.role == Role::Satellite && d.name == m.name && d.status == DeviceStatus::Active)
        {
            let device = device.id.clone();
            rows = rows.child(el().w_full().h(1.).fill(p.border)).child(
                item(
                    th,
                    format!("revoke-{id}"),
                    localized!(th, "Disconnect…", "Desconectar…"),
                )
                .on_press(move |s: &mut State| {
                    s.machines.action = None;
                    s.ask_revoke(device.clone());
                }),
            );
        }
    }
    Some(
        widgets::below_picker(th, glass::menu(&th.solid(true), rows))
            .anchored_fit(
                format!("machine-actions-{id}"),
                Side::Bottom,
                Align::End,
                space::X1,
            )
            .raise()
            .modal(true, State::close_machines_dialog),
    )
}

pub(super) fn confirm(s: &mut State) -> bool {
    let Some(action) = s.machines.action.as_ref() else {
        return false;
    };
    if !fleet(s).is_some_and(|f| action.available(f)) {
        s.machines.action = None;
        return true;
    }
    match action {
        Action::Rename(id, edit) => {
            let name = edit.text.trim();
            if machine::label_of(name).is_err() {
                return true;
            }
            if name != name_of(s, id) {
                s.ask(
                    Command::Machine(machine::Command::Rename {
                        machine: id.clone(),
                        name: name.to_owned(),
                    }),
                    Asked::Rename(id.clone()),
                );
            }
        }
        Action::Remirror(id) => {
            s.ask(
                Command::Machine(machine::Command::Remirror { machine: id.clone() }),
                Asked::Remirror(id.clone()),
            );
        }
        _ => return false,
    }
    s.machines.action = None;
    true
}

fn panel(th: &Theme, key: &str, title: String) -> El {
    col()
        .key(key)
        .w(526.)
        .padding(4.)
        .gap(21.)
        .role("dialog")
        .label(title.clone())
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.)
                .child(
                    text::para(th, title, text::IMAGE_TITLE)
                        .grow(1.)
                        .shrink()
                        .color(brand::palette(th).foreground),
                )
                .child(
                    parts::icon_button(th, &icon::X, th.tr("Close"))
                        .key("machine-action-close")
                        .on_press(State::close_machines_dialog),
                ),
        )
}

fn buttons(th: &Theme, cancel: String, accept: String, label: &str) -> El {
    parts::sheet_actions(th)
        .pt(18.)
        .gap(9.)
        .child(
            parts::Button::new(th.tr("Cancel"))
                .large()
                .tone(Tone::Quiet)
                .build(th)
                .key(cancel)
                .on_press(State::close_machines_dialog),
        )
        .child(
            parts::Button::new(label)
                .large()
                .tone(Tone::Primary)
                .keys(Keys::Return)
                .build(th)
                .key(accept)
                .on_press(|s: &mut State| {
                    confirm(s);
                }),
        )
}

pub(super) fn sheet(s: &State, th: &Theme) -> Option<El> {
    let p = brand::palette(th);
    let note = brand::geist(14., 400., 21.);
    Some(match s.machines.action.as_ref()? {
        Action::Menu(_) => return None,
        Action::Threads(id) => threads(s, th, id),
        Action::Rename(id, edit) => {
            let m = &machine(s, id)?.machine;
            let name = m.display_name();
            let host = &m.name;
            let label = localized!(th, "Display name", "Nombre visible");
            panel(
                th,
                "rename-dialog",
                localized!(th, "Rename {name}", "Cambiar nombre de {name}"),
            )
            .child(
                col()
                    .w_full()
                    .gap(8.)
                    .child(text::line(th, label.clone(), brand::geist(14., 500., 21.)).color(p.foreground))
                    .child(
                        text_input(edit, th.text(brand::geist(14., 400., 22.)))
                            .key(format!("rename-field-{id}"))
                            .label(label)
                            .single_line()
                            .w_full()
                            .min_h(44.)
                            .px(14.)
                            .py(11.)
                            .radius(brand::RADIUS_FIELD)
                            .fill(p.well)
                            .border(1., p.input)
                            .color(p.foreground)
                            .on_edit(|s: &mut State| {
                                let Some(Action::Rename(_, edit)) = &mut s.machines.action else {
                                    unreachable!()
                                };
                                edit
                            })
                            .on_submit(|s: &mut State, _| {
                                confirm(s);
                            }),
                    )
                    .children(
                        machine::label_of(&edit.text)
                            .err()
                            .map(|err| text::para(th, err, note).key("rename-error").color(th.fail)),
                    ),
            )
            .child(
                text::para(
                    th,
                    localized!(
                        th,
                        "The machine’s hostname stays {host}.",
                        "El nombre de host sigue siendo {host}."
                    ),
                    note,
                )
                .key("rename-host")
                .color(p.muted_foreground),
            )
            .child(buttons(
                th,
                format!("rename-cancel-{id}"),
                format!("rename-save-{id}"),
                th.tr("Rename"),
            ))
        }
        Action::Remirror(id) => {
            let m = &machine(s, id)?.machine;
            let name = m.display_name();
            panel(th, "remirror-dialog", localized!(th, "Mirror {name} again?", "¿Volver a sincronizar {name}?"))
                .child(text::para(th, localized!(th,
                    "Replace your construct’s cached copy with the current state of {name}. Files on {name} stay in place.",
                    "Reemplaza la copia en caché del constructo con el estado actual de {name}. Los archivos de {name} siguen en su sitio."),
                    brand::BODY.lh(23.)).color(p.foreground))
                .child(text::para(th, localized!(th,
                    "Your construct keeps the old history on disk. Threads disappear from the list until they sync again.",
                    "El constructo conserva el historial anterior en disco. Los hilos desaparecen de la lista hasta que vuelvan a sincronizarse."),
                    note).color(p.muted_foreground))
                .child(buttons(th, "remirror-cancel".into(), "remirror-yes".into(), th.tr("Mirror again")))
        }
    })
}

fn threads(s: &State, th: &Theme, id: &MachineId) -> El {
    let name = name_of(s, id);
    let dialog = panel(
        th,
        "machine-threads",
        localized!(th, "Threads on {name}", "Hilos de {name}"),
    );
    let shell = &s.store.shell;
    let hidden: HashSet<_> = shell
        .projects
        .iter()
        .filter(|p| p.sidebar.archived || p.sidebar.scratch)
        .map(|p| &p.id)
        .collect();
    let rows: Vec<_> = shell
        .threads
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            (t.machine.as_ref() == Some(id)
                && t.sidebar.shelf != Shelf::Archived
                && !s.sidebar.hidden.contains(&t.id)
                && !hidden.contains(&t.project))
            .then_some(i)
        })
        .collect();
    if rows.is_empty() {
        return dialog.child(
            text::para(
                th,
                localized!(
                    th,
                    "No open threads on {name}.",
                    "No hay hilos abiertos en {name}."
                ),
                brand::BODY,
            )
            .key("machine-threads-empty")
            .color(th.ink2),
        );
    }
    let rows = Rc::new(rows);
    let keys = Rc::clone(&rows);
    let th = *th;
    let visible = rows.len().min(6);
    let list = col()
        .key("machine-threads-list")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            rows.len(),
            THREAD_HEIGHT,
            move |s: &State, i| Cow::Owned(format!("machine-thread-{}", s.store.shell.threads[keys[i]].id)),
            move |s: &State, i| thread_row(s, &th, &s.store.shell.threads[rows[i]]),
        );
    dialog.child(
        col()
            .key("machine-threads-scroll")
            .w_full()
            .h(visible as f32 * THREAD_HEIGHT)
            .scroll(ScrollSpec { stick_bottom: false })
            .child(list),
    )
}

const THREAD_HEIGHT: f32 = 54.;

fn thread_row(s: &State, th: &Theme, t: &ftll_protocol::Thread) -> El {
    let id = t.id.clone();
    motion::hover(
        col()
            .key(format!("machine-thread-{id}"))
            .role("button")
            .label(t.title.clone())
            .hit()
            .focusable(true)
            .w_full()
            .h(THREAD_HEIGHT)
            .px(11.)
            .justify_center()
            .radius(radius::EXCERPT)
            .child(
                text::clipped(th, t.title.clone(), brand::BODY)
                    .w_full()
                    .color(th.ink),
            )
            .child(
                text::clipped(th, crate::hub::project_name(s, &t.project), text::FIGURE)
                    .w_full()
                    .color(th.ink2),
            ),
        th.hover,
    )
    .on_press(move |s: &mut State| {
        s.machines.action = None;
        s.show_thread_pane();
        s.open_thread(id.clone());
    })
}
