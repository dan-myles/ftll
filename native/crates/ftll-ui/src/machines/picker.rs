//! A new thread can start on any machine that runs threads. The commander supplies a missing
//! checkout from its mirror. A local project stays on the machines that already hold it.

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
    /// A fleet update can reorder the rows while the picker is open.
    pub selected: Place,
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

/// Where a thread of `project` can go: machines with a checkout, then cold ones that can get a
/// copy of its repository. New threads and moves both use it.
pub(super) fn targets(s: &State, project: &ProjectId) -> Vec<MachineId> {
    use ftll_protocol::settings::{self, Level};
    let Some(fleet) = fleet(s) else { return Vec::new() };
    let Some(p) = s.store.shell.projects.iter().find(|p| &p.id == project) else {
        return Vec::new();
    };
    let members = s
        .settings
        .commander
        .as_ref()
        .and_then(|values| {
            values.get(
                settings::REPOSITORIES,
                &Level::Project {
                    project: project.clone(),
                },
            )
        })
        .and_then(|value| settings::repositories(value).ok())
        .unwrap_or_default();
    let can_clone = p.repo.is_some() && p.remote.is_some() && !p.sidebar.scratch;
    let mut targets = Vec::new();
    let mut cold = Vec::new();
    for m in &fleet.machines {
        if m.host
            .as_ref()
            .is_some_and(|h| !h.roles.threads || h.roles.cordon)
        {
            continue;
        }
        let id = &m.machine.id;
        // A multi-repository workspace still needs all its members on the same machine.
        if !members.iter().all(|r| holds(s, &r.project, id)) {
            continue;
        }
        if p.checkouts.iter().any(|c| &c.machine == id) {
            targets.push(id.clone());
        } else if can_clone {
            cold.push(id.clone());
        }
    }
    targets.extend(cold);
    targets
}

pub(crate) fn holds(s: &State, project: &ProjectId, machine: &MachineId) -> bool {
    s.store
        .shell
        .projects
        .iter()
        .find(|p| &p.id == project)
        .is_some_and(|p| p.checkouts.iter().any(|c| &c.machine == machine))
}

/// A requested first checkout, until the shell confirms it or the thread request ends.
pub(crate) fn preparing(s: &State) -> Option<(&MachineId, &str)> {
    let (request, project, machine) = s.machines.preparing.as_ref()?;
    if !s.opens_on(request) || holds(s, project, machine) {
        return None;
    }
    let p = s.store.shell.projects.iter().find(|p| &p.id == project)?;
    Some((machine, p.repo.as_ref()?.short()))
}

/// What the picker offers, Auto first.
pub fn choices(s: &State, project: &ProjectId) -> Vec<Place> {
    std::iter::once(Place::Auto)
        .chain(
            targets(s, project)
                .into_iter()
                .map(|machine| Place::Machine { machine }),
        )
        .collect()
}

fn full(s: &State, machine: &MachineId) -> bool {
    super::machine(s, machine).is_some_and(|m| {
        m.host
            .as_ref()
            .zip(m.machine.load)
            .is_some_and(|(h, l)| h.roles.full(l.running_threads))
    })
}

impl State {
    /// Ask if there is a choice, or if the only machine needs an explicit pick to queue.
    pub(crate) fn pick_machine(&mut self, project: &ProjectId) -> bool {
        let choices = choices(self, project);
        let selected = match choices.as_slice() {
            [Place::Auto, place @ Place::Machine { machine }] if full(self, machine) => place.clone(),
            [Place::Auto] | [Place::Auto, _] => return false,
            _ => self
                .machines
                .places
                .get(project)
                .filter(|c| choices.contains(c))
                .cloned()
                .unwrap_or_default(),
        };
        self.machines.picker = Some(Picker {
            project: project.clone(),
            selected,
            prompt: None,
        });
        true
    }

    /// Starts the new thread on the highlighted choice.
    pub fn place_picked(&mut self) {
        let Some(picker) = self.machines.picker.take() else {
            return;
        };
        let place = picker.selected.clone();
        if let Place::Machine { machine } = &place
            && (is_offline(self, machine) || !targets(self, &picker.project).contains(machine))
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

    pub fn close_picker(&mut self) {
        self.machines.picker = None;
    }

    fn move_pick(&mut self, by: isize) {
        let Some(project) = self.machines.picker.as_ref().map(|p| p.project.clone()) else {
            return;
        };
        let choices = choices(self, &project);
        if let Some(picker) = &mut self.machines.picker {
            let at = choices.iter().position(|p| p == &picker.selected).unwrap_or(0);
            let next = (at as isize + by).rem_euclid(choices.len() as isize) as usize;
            picker.selected = choices[next].clone();
        }
    }
}

fn choice(s: &State, th: &Theme, picker: &Picker, place: &Place) -> El {
    let on = picker.selected == *place;
    let (key, name, detail, status, offline) = match place {
        Place::Auto => (
            "place-auto".to_owned(),
            // Host picker (U6): placement's word for the commander's pick (H7, H9).
            th.tr("Any machine").to_owned(),
            match super::home(s) {
                Some(home) => localized!(
                    th,
                    "{} when it has the project and room, else the least busy available machine",
                    "{} si tiene el proyecto y espacio. Si no, el equipo disponible menos ocupado",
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
                (false, _) if full(s, machine) => {
                    localized!(
                        th,
                        "Full · Wait for a free slot",
                        "Sin espacio · Esperar un espacio libre"
                    )
                }
                (false, _) if !holds(s, &picker.project, machine) => {
                    localized!(th, "Clones the repo first", "Primero clona el repositorio")
                }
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
        let selected = place.clone();
        r = r.on_press(move |s: &mut State| {
            if let Some(picker) = &mut s.machines.picker {
                picker.selected = selected.clone();
                s.place_picked();
            }
        });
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
                    .max_h(6.0 * (size::ROW_TWO + space::X1))
                    .scroll(rune::ScrollSpec { stick_bottom: false })
                    .w_full()
                    .gap(space::X1)
                    .children(choices.iter().map(|place| choice(s, th, picker, place))),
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
