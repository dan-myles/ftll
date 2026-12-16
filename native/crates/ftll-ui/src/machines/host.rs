//! Host picker (U6): where a new thread runs, chosen in its composer. Until its first message, a
//! thread that can run on several machines shows a picker: "Any machine" (placement's word,
//! H7 and H9: the commander picks), the default unless the project pins one, then each machine.
//! Picking a machine other than the thread's starts the thread there and lets the empty one go. The new one is made first, so a crash in
//! between leaves an extra empty thread, never none.

use crate::i18n::Translate;
use ftll_protocol::placement::Place;
use ftll_protocol::{Command, MachineId, ProjectId, Reply, RequestId, ThreadId};
use rune::{Align, El, Side, col, row};

use super::{fleet, is_offline, name_of, picker};
use crate::app::State;
use crate::theme::{Status, Theme, glass, icon, motion, parts, size, space, text};

const MENU_WIDTH: f32 = 300.0;

/// The empty thread a move replaces, once the new one exists.
#[derive(Debug, Clone, PartialEq)]
pub struct Moving {
    pub request: RequestId,
    pub from: ThreadId,
}

/// The selected thread's project and the machines that could run it, when it can still move:
/// nothing sent or queued, and more than one machine can run the thread.
pub fn movable(s: &State) -> Option<(ProjectId, Vec<MachineId>)> {
    fleet(s)?;
    let view = s.thread()?;
    if !view.items.is_empty() || !view.queue.is_empty() || s.running() {
        return None;
    }
    let project = view.thread.project.clone();
    let machines = picker::targets(s, &project);
    (machines.len() >= 2).then_some((project, machines))
}

impl State {
    pub fn toggle_host_menu(&mut self) {
        self.machines.host_menu = !self.machines.host_menu && movable(self).is_some();
    }

    /// Places the selected empty thread at `place`, which new threads of its project take from
    /// now: a machine other than its own starts it over there (the empty one goes once the new one
    /// exists); "Any machine" after a pinned one lets the commander pick again.
    pub fn move_new_thread(&mut self, place: Place) {
        self.machines.host_menu = false;
        let Some((project, machines)) = movable(self) else {
            return;
        };
        let Some(from) = self.selected.clone() else {
            return;
        };
        if self.machines.moving.is_some() {
            return;
        }
        let here = super::thread::of_selected(self);
        let was_pinned = pinned(self, &project).is_some();
        let moves = match &place {
            Place::Machine { machine } => {
                if !machines.contains(machine) || is_offline(self, machine) {
                    return;
                }
                here.as_ref() != Some(machine)
            }
            Place::Auto => was_pinned,
        };
        self.machines.places.insert(project.clone(), place.clone());
        if !moves {
            return;
        }
        self.create_thread(project, place);
        if let Some(request) = self.opening() {
            self.machines.moving = Some(Moving { request, from });
        }
    }

    /// The new thread exists: the empty one it replaces goes, unless something was sent in it
    /// meanwhile. A refusal leaves things as they were.
    pub(crate) fn host_moved(&mut self, update: &ftll_client::Update) {
        let Some(moving) = self.machines.moving.clone() else {
            return;
        };
        match update {
            ftll_client::Update::Replied {
                request,
                reply: Reply::Thread { .. },
            } if *request == moving.request => {
                self.machines.moving = None;
                let untouched = self
                    .store
                    .threads
                    .get(&moving.from)
                    .is_none_or(|v| v.items.is_empty() && v.queue.is_empty());
                if untouched {
                    self.send(Command::ThreadDelete { thread: moving.from });
                }
            }
            ftll_client::Update::Failed { request, error, .. } if *request == moving.request => {
                self.machines.moving = None;
                self.notice = Some(localized!(
                    self,
                    "Couldn't start the thread there: {}",
                    "No se pudo iniciar el hilo allí: {}",
                    error.message
                ));
            }
            _ => {}
        }
    }
}

/// The machine the project's new threads are pinned to, if any.
fn pinned(s: &State, project: &ProjectId) -> Option<MachineId> {
    match s.machines.places.get(project)? {
        Place::Machine { machine } => Some(machine.clone()),
        Place::Auto => None,
    }
}

/// The thread's placement as a picker in the composer, while it can still move.
pub fn chip(s: &State, th: &Theme) -> Option<El> {
    let (project, _) = movable(s)?;
    let here = super::thread::of_selected(s);
    let on = here
        .as_ref()
        .map_or_else(|| th.tr("a machine").to_owned(), |m| name_of(s, m));
    let name = match pinned(s, &project) {
        Some(machine) => name_of(s, &machine),
        None => th.tr("Any machine").to_owned(),
    };
    Some(
        parts::picker(th, &name)
            .key("host-chip")
            .label(localized!(
                th,
                "Runs on {on}, placed on {name}",
                "Se ejecuta en {on}, asignado a {name}"
            ))
            .help(th.tr("Where this thread runs").to_owned())
            .focusable(true)
            .on_press(|s: &mut State| s.toggle_host_menu()),
    )
}

/// The machines that could run the new thread, its own checked.
pub fn menu(s: &State, th: &Theme) -> Option<El> {
    if !s.machines.host_menu {
        return None;
    }
    let (project, machines) = movable(s)?;
    let here = super::thread::of_selected(s);
    let pin = pinned(s, &project);
    let mut menu = glass::submenu(
        th,
        col()
            .key("host-menu")
            .role("menu")
            .w(MENU_WIDTH)
            .max_h(8.0 * size::ROW)
            .scroll(rune::ScrollSpec { stick_bottom: false })
            .py(space::X1)
            .anchored("host-chip", Side::Top, Align::Start, space::X1)
            .modal(true, |s: &mut State| s.machines.host_menu = false),
    );
    // "Any machine" first: the commander's pick, and where it put this one.
    let any = pin.is_none();
    let now_on = here.as_ref().map_or_else(String::new, |m| {
        localized!(th, "now {}", "ahora {}", name_of(s, m))
    });
    let item = row()
        .key("host-any")
        .role("menuitemradio")
        .label(th.tr("Any machine"))
        .checked(any)
        .focusable(true)
        .w_full()
        .h(size::ROW)
        .px(space::X3)
        .gap(space::X2)
        .center_y()
        .child(rune::el().size(icon::SMALL, icon::SMALL))
        .child(text::line(th, th.tr("Any machine"), text::UI).color(th.ink))
        .child(text::caption(th, now_on).shrink())
        .child(row().grow(1.0))
        .children(any.then(|| icon::small(&icon::CHECK, th.ink)));
    menu = menu.child(if any {
        glass::lit(th, item)
    } else {
        motion::hover(item, th.hover).on_press(|s: &mut State| s.move_new_thread(Place::Auto))
    });
    for machine in machines {
        let chosen = pin.as_ref() == Some(&machine);
        let offline = is_offline(s, &machine);
        let name = name_of(s, &machine);
        let cold = !offline && !picker::holds(s, &project, &machine);
        let item = row()
            .key(format!("host-{machine}"))
            .role("menuitemradio")
            .label(if offline {
                format!("{name}, offline")
            } else {
                name.clone()
            })
            .checked(chosen)
            .focusable(!offline)
            .w_full()
            .h(size::ROW)
            .px(space::X3)
            .gap(space::X2)
            .center_y()
            // The offline mark in the icon's box, so every name starts on one line.
            .child(
                rune::el()
                    .size(icon::SMALL, icon::SMALL)
                    .center()
                    .child(if offline {
                        parts::mark(th, Status::Offline)
                    } else {
                        icon::small(&icon::SERVER, th.ink3)
                    }),
            )
            .child(
                text::clipped(th, name, text::UI)
                    .shrink()
                    .color(if offline { th.ink3 } else { th.ink }),
            )
            .child(row().grow(1.0))
            .children(chosen.then(|| icon::small(&icon::CHECK, th.ink)))
            .children(cold.then(|| text::caption(th, localized!(th, "Clones first", "Clona primero"))))
            .children(offline.then(|| text::caption(th, th.tr("Offline"))));
        menu = menu.child(match (chosen, offline) {
            (true, _) => glass::lit(th, item),
            (false, true) => item,
            (false, false) => {
                let to = machine.clone();
                motion::hover(item, th.hover)
                    .on_press(move |s: &mut State| s.move_new_thread(Place::Machine { machine: to.clone() }))
            }
        });
    }
    Some(menu)
}
