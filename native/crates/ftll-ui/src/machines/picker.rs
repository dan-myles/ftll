//! Where a new thread runs. A project held on one machine starts its threads there with no
//! question. Held on several, New thread asks first: Any machine (the commander's choice: home when it
//! holds the project, else the least busy machine holding it) or one machine. The choice is
//! remembered per project and offered first next time; Return takes it.

use crate::i18n::Translate;
use ftll_protocol::placement::Place;
use ftll_protocol::{MachineId, ProjectId};
use rune::{Current, El, Key, KeyEvent, Tx, col, el, row};

use super::{fleet, is_offline, name_of};
use crate::app::State;
use crate::theme::parts::{Keys, Tone};
use crate::theme::{self, Status, Theme, icon, motion, parts, radius, size, space, text};

/// The open question: which project, and which choice is highlighted.
#[derive(Debug, Clone, PartialEq)]
pub struct Picker {
    pub project: ProjectId,
    /// Into [`choices`]: 0 is Auto.
    pub at: usize,
    /// N2: draft carried only by a picker opened from a prompt link.
    pub(crate) prompt: Option<String>,
}

/// The machines holding a checkout of `project`, once each, in the order the project lists them.
pub fn machines(s: &State, project: &ProjectId) -> Vec<MachineId> {
    let Some(project) = s.store.shell.projects.iter().find(|p| &p.id == project) else {
        return Vec::new();
    };
    let mut out: Vec<MachineId> = Vec::new();
    for checkout in &project.checkouts {
        if !out.contains(&checkout.machine) {
            out.push(checkout.machine.clone());
        }
    }
    out
}

/// What the picker offers, Auto first.
pub fn choices(s: &State, project: &ProjectId) -> Vec<Place> {
    std::iter::once(Place::Auto)
        .chain(
            machines(s, project)
                .into_iter()
                .map(|machine| Place::Machine { machine }),
        )
        .collect()
}

impl State {
    /// New thread in `project`: asks where it runs when more than one machine could run it, else
    /// starts it at once. True when it asked.
    pub(crate) fn pick_machine(&mut self, project: &ProjectId) -> bool {
        if fleet(self).is_none() || machines(self, project).len() < 2 {
            return false;
        }
        let choices = choices(self, project);
        let remembered = self.machines.places.get(project).cloned().unwrap_or_default();
        let at = choices.iter().position(|c| *c == remembered).unwrap_or(0);
        self.machines.picker = Some(Picker {
            project: project.clone(),
            at,
            prompt: None,
        });
        true
    }

    /// Starts the new thread on the highlighted choice.
    pub fn place_picked(&mut self) {
        let Some(picker) = self.machines.picker.take() else {
            return;
        };
        let choices = choices(self, &picker.project);
        let Some(place) = choices.get(picker.at).cloned() else {
            return;
        };
        if let Place::Machine { machine } = &place
            && is_offline(self, machine)
        {
            self.machines.picker = Some(picker);
            return;
        }
        self.machines.places.insert(picker.project.clone(), place.clone());
        self.create_thread(picker.project, place);
        if let Some(prompt) = picker.prompt {
            self.bind_prompt(prompt);
        }
    }

    /// Highlights choice `at` and starts the thread there.
    pub fn place_at(&mut self, at: usize) {
        if let Some(picker) = &mut self.machines.picker {
            picker.at = at;
        }
        self.place_picked();
    }

    pub fn close_picker(&mut self) {
        self.machines.picker = None;
    }

    fn move_pick(&mut self, by: isize) {
        let Some(project) = self.machines.picker.as_ref().map(|p| p.project.clone()) else {
            return;
        };
        let n = choices(self, &project).len() as isize;
        if let Some(picker) = &mut self.machines.picker {
            picker.at = (picker.at as isize + by).rem_euclid(n.max(1)) as usize;
        }
    }
}

fn choice(s: &State, th: &Theme, at: usize, place: &Place, on: bool) -> El {
    let (key, name, detail, status, offline) = match place {
        Place::Auto => (
            "place-auto".to_owned(),
            // Host picker (U6): placement's word for the commander's pick (H7, H9).
            th.tr("Any machine").to_owned(),
            match super::home(s) {
                Some(home) => localized!(
                    th,
                    "{} when it has the project, else the least busy machine",
                    "{} si tiene el proyecto. Si no, el equipo menos ocupado",
                    name_of(s, home)
                ),
                None => th.tr("The least busy machine that has the project").to_owned(),
            },
            None,
            false,
        ),
        Place::Machine { machine } => {
            let m = super::machine(s, machine);
            let offline = is_offline(s, machine);
            let runs = m.and_then(|m| m.machine.load).map_or(0, |l| l.running_runs);
            let detail = match (offline, runs) {
                (true, _) => th.tr("Offline").to_owned(),
                (false, 0) => th.tr("Idle").to_owned(),
                (false, 1) => th.tr("1 run going").to_owned(),
                (false, n) => localized!(th, "{n} runs going", "{n} ejecuciones activas"),
            };
            (
                format!("place-{machine}"),
                name_of(s, machine),
                detail,
                Some(if offline { Status::Offline } else { Status::Online }),
                offline,
            )
        }
    };
    let mut r = row()
        .key(key)
        .role("radio")
        .label(name.clone())
        .checked(on)
        .focusable(!offline)
        .hit()
        .w_full()
        .min_h(size::ROW_TWO)
        .px(space::X3)
        .gap(space::X3)
        .center_y()
        .radius(radius::CONTROL);
    if on {
        r = r.fill(th.select).current(Current::True);
    } else if !offline {
        r = motion::hover(r, th.hover);
    }
    if offline {
        r = r.disabled(true);
    } else {
        r = r.on_press(move |s: &mut State| s.place_at(at));
    }
    r.child(
        el().size(size::MARK, size::MARK)
            .children(status.map(|st| parts::mark(th, st))),
    )
    .child(
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .child(text::clipped(th, name, text::UI_STRONG).color(if offline { th.ink3 } else { th.ink }))
            .child(text::clipped(th, detail, text::UI).color(th.ink3)),
    )
    .children(on.then(|| icon::small(&icon::CHECK, th.ink)))
}

/// The question, for the Machines sheet.
pub fn view(s: &State, th: &Theme) -> Option<El> {
    let picker = s.machines.picker.as_ref()?;
    let project = s
        .store
        .shell
        .projects
        .iter()
        .find(|p| p.id == picker.project)
        .map_or_else(|| picker.project.to_string(), |p| p.name.clone());
    let choices = choices(s, &picker.project);
    Some(
        col()
            .key("place-dialog")
            .role("dialog")
            .label(th.tr("Where should it run?"))
            .w(size::DIALOG)
            .gap(space::X3)
            .child(text::para(th, th.tr("Where should it run?"), text::TITLE).color(th.ink))
            .child(
                text::para(
                    th,
                    localized!(
                        th,
                        "A new thread in {project}. Its agent, files and git live on that machine.",
                        "Nuevo hilo en {project}. El agente, los archivos y Git estarán en ese equipo."
                    ),
                    text::READ,
                )
                .color(th.ink2),
            )
            .child(
                col()
                    .key("place-choices")
                    .role("radiogroup")
                    .label(th.tr("Machine"))
                    .w_full()
                    .gap(space::X1)
                    .children(
                        choices
                            .iter()
                            .enumerate()
                            .map(|(i, place)| choice(s, th, i, place, i == picker.at)),
                    ),
            )
            .child(
                parts::sheet_actions(th)
                    .child(
                        theme::button_keys(
                            th,
                            "place-cancel",
                            th.tr("Cancel"),
                            Tone::Quiet,
                            Keys::Text("esc"),
                        )
                        .on_press(State::close_picker),
                    )
                    .child(
                        theme::button_keys(
                            th,
                            "place-go",
                            th.tr("Start thread"),
                            Tone::Primary,
                            Keys::Return,
                        )
                        .on_press(State::place_picked),
                    ),
            ),
    )
}

/// ↑ and ↓ move, Return starts, Escape closes.
pub fn on_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    if s.machines.picker.is_none() {
        return false;
    }
    match key.key {
        Key::Up => s.move_pick(-1),
        Key::Down => s.move_pick(1),
        Key::Enter => s.place_picked(),
        Key::Escape => s.close_picker(),
        _ => return false,
    }
    true
}
