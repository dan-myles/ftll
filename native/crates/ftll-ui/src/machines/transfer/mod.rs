//! Thread transfer (H9): moving a thread to another machine, and how its move goes.
//!
//! "Move to machine…" (the thread's menu, ⌘K) asks which machine, among the others holding a
//! checkout of its project; offline ones are shown and can't be picked. The commander runs the
//! move; its progress comes in the fleet ([`ftll_protocol::machine::Fleet::moves`]), and a line
//! at the end of the transcript follows it step by step: moving, moved (and whether the agent's
//! session came along or starts from a brief), or why it couldn't and where the thread stayed.
//! Each fleet update is a beat (A1), so the line and the sidebar row's machine change on the
//! design's springs rather than snapping.

use crate::i18n::Translate;
use ftll_protocol::transfer::{self, Carried, Move, Step};
use ftll_protocol::{Command, MachineId, ThreadId};
use rune::{Current, El, Key, KeyEvent, Tx, col, el, row};

use super::{fleet, is_offline, name_of};
use crate::app::State;
use crate::theme::parts::{Keys, Tone};
use crate::theme::{self, Status, Theme, dither, glass, icon, motion, parts, radius, size, space, text};

/// The open question: which thread, and which machine is highlighted.
#[derive(Debug, Clone, PartialEq)]
pub struct Mover {
    pub thread: ThreadId,
    /// Into [`destinations`].
    pub at: usize,
}

/// The machines `thread` could move to: the others holding a checkout of its project, in the
/// project's order.
pub fn destinations(s: &State, thread: &ThreadId) -> Vec<MachineId> {
    let Some(found) = s.store.shell.thread(thread) else {
        return Vec::new();
    };
    let here = found.machine.clone();
    super::picker::machines(s, &found.project)
        .into_iter()
        .filter(|m| Some(m) != here.as_ref())
        .collect()
}

/// `thread`'s latest move, as the commander last said.
pub fn of<'a>(s: &'a State, thread: &ThreadId) -> Option<&'a Move> {
    fleet(s)?.move_of(thread)
}

/// Whether the open thread is moving now: its line's progress steps with the pacer.
pub fn live(s: &State) -> bool {
    s.selected
        .as_ref()
        .and_then(|id| of(s, id))
        .is_some_and(|m| !m.step.is_over())
}

/// What a step does, in words.
fn doing(m: &Move, s: &State) -> String {
    let (from, to) = (name_of(s, &m.from), name_of(s, &m.to));
    match m.step {
        Step::Freezing => localized!(s, "Pausing it on {from}", "Pausando en {from}"),
        Step::Exporting => s.tr("Packing its conversation and work").into(),
        Step::Carrying => localized!(s, "Copying to {to}", "Copiando a {to}"),
        Step::Importing => localized!(s, "Unpacking on {to}", "Desempaquetando en {to}"),
        Step::Switching => localized!(s, "Switching it over to {to}", "Cambiando a {to}"),
        Step::CleaningUp => localized!(s, "Clearing it off {from}", "Limpiando {from}"),
        Step::Done | Step::Failed => String::new(),
    }
}

impl State {
    /// Asks where `thread` moves. Says so instead when no other machine has its project.
    pub fn ask_move(&mut self, thread: ThreadId) {
        if destinations(self, &thread).is_empty() {
            self.transcript.toast = Some(self.tr("No other machine has a checkout of this project.").into());
            return;
        }
        let at = destinations(self, &thread)
            .iter()
            .position(|m| !is_offline(self, m))
            .unwrap_or(0);
        self.machines.mover = Some(Mover { thread, at });
    }

    /// Moves the thread to the highlighted machine. Its turn stops first when it is working.
    pub fn move_picked(&mut self) {
        let Some(mover) = self.machines.mover.take() else {
            return;
        };
        let Some(to) = destinations(self, &mover.thread).get(mover.at).cloned() else {
            return;
        };
        if is_offline(self, &to) {
            self.machines.mover = Some(mover);
            return;
        }
        let interrupt = self
            .store
            .shell
            .thread(&mover.thread)
            .is_some_and(|t| t.status.is_running());
        self.send(Command::Transfer(transfer::Command::Move {
            thread: mover.thread,
            to,
            interrupt,
        }));
    }

    /// Highlights machine `at` and moves the thread there.
    pub fn move_at(&mut self, at: usize) {
        if let Some(mover) = &mut self.machines.mover {
            mover.at = at;
        }
        self.move_picked();
    }

    pub fn close_mover(&mut self) {
        self.machines.mover = None;
    }

    fn step_mover(&mut self, by: isize) {
        let Some(thread) = self.machines.mover.as_ref().map(|m| m.thread.clone()) else {
            return;
        };
        let n = destinations(self, &thread).len() as isize;
        if let Some(mover) = &mut self.machines.mover {
            mover.at = (mover.at as isize + by).rem_euclid(n.max(1)) as usize;
        }
    }

    /// Stops showing the line of move `id`.
    pub fn dismiss_move(&mut self, id: String) {
        self.machines.dismissed.insert(id);
    }

    /// Tries a failed move again, to the same machine.
    pub fn retry_move(&mut self, thread: ThreadId, to: MachineId) {
        let interrupt = self
            .store
            .shell
            .thread(&thread)
            .is_some_and(|t| t.status.is_running());
        self.send(Command::Transfer(transfer::Command::Move {
            thread,
            to,
            interrupt,
        }));
    }
}

fn choice(s: &State, th: &Theme, at: usize, machine: &MachineId, on: bool) -> El {
    let m = super::machine(s, machine);
    let offline = is_offline(s, machine);
    let runs = m.and_then(|m| m.machine.load).map_or(0, |l| l.running_runs);
    let detail = match (offline, runs) {
        (true, _) => th.tr("Offline").to_owned(),
        (false, 0) => th.tr("Idle").to_owned(),
        (false, 1) => th.tr("1 run going").to_owned(),
        (false, n) => localized!(th, "{n} runs going", "{n} ejecuciones activas"),
    };
    let name = name_of(s, machine);
    let mut r = row()
        .key(format!("move-to-{machine}"))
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
        r = r.on_press(move |s: &mut State| s.move_at(at));
    }
    r.child(el().size(size::MARK, size::MARK).child(parts::mark(
        th,
        if offline { Status::Offline } else { Status::Online },
    )))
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
    let mover = s.machines.mover.as_ref()?;
    let thread = s.store.shell.thread(&mover.thread)?;
    let here = thread.machine.as_ref().map(|m| name_of(s, m));
    let working = thread.status.is_running();
    let choices = destinations(s, &mover.thread);
    let what = match &here {
        Some(here) => localized!(
            th,
            "“{}” leaves {here} with its conversation, its branch and its uncommitted changes. It takes no new work until it lands.",
            "«{}» saldrá de {here} con la conversación, la rama y los cambios sin confirmar. No aceptará trabajo durante el traslado.",
            thread.title
        ),
        None => localized!(
            th,
            "“{}” goes with its conversation, its branch and its uncommitted changes. It takes no new work until it lands.",
            "«{}» se moverá con la conversación, la rama y los cambios sin confirmar. No aceptará trabajo durante el traslado.",
            thread.title
        ),
    };
    let mut body = col()
        .key("move-dialog")
        .role("dialog")
        .label(th.tr("Move to which machine?"))
        .w(size::DIALOG)
        .gap(space::X3)
        .child(text::para(th, th.tr("Move to which machine?"), text::TITLE).color(th.ink))
        .child(text::para(th, what, text::READ).color(th.ink2));
    if working {
        body = body.child(
            text::para(
                th,
                th.tr("It's working now. Moving stops its turn first."),
                text::UI,
            )
            .color(th.ink3),
        );
    }
    Some(
        body.child(
            col()
                .key("move-choices")
                .role("radiogroup")
                .label(th.tr("Machine"))
                .w_full()
                .gap(space::X1)
                .children(
                    choices
                        .iter()
                        .enumerate()
                        .map(|(i, machine)| choice(s, th, i, machine, i == mover.at)),
                ),
        )
        .child(
            parts::sheet_actions(th)
                .child(
                    theme::button_keys(th, "move-cancel", th.tr("Cancel"), Tone::Quiet, Keys::Text("esc"))
                        .on_press(State::close_mover),
                )
                .child(
                    theme::button_keys(
                        th,
                        "move-go",
                        if working {
                            th.tr("Stop and move")
                        } else {
                            th.tr("Move")
                        },
                        Tone::Primary,
                        Keys::Return,
                    )
                    .on_press(State::move_picked),
                ),
        ),
    )
}

/// ↑ and ↓ move the highlight, Return moves the thread, Escape closes.
pub fn on_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    if s.machines.mover.is_none() {
        return false;
    }
    match key.key {
        Key::Up => s.step_mover(-1),
        Key::Down => s.step_mover(1),
        Key::Enter => s.move_picked(),
        Key::Escape => s.close_mover(),
        _ => return false,
    }
    true
}

/// The line at the end of the open thread's transcript while it moves, and once it moved or
/// couldn't, until dismissed.
pub fn line(s: &State, th: &Theme) -> Option<El> {
    let id = s.selected.as_ref()?;
    let m = of(s, id)?;
    if s.machines.dismissed.contains(&m.id) {
        return None;
    }
    let (from, to) = (name_of(s, &m.from), name_of(s, &m.to));
    let total = Step::ALL.len();
    let content = match m.step {
        Step::Done => {
            let carried = match m.carried {
                Some(Carried::Session) => th.tr("Its agent's session came along whole.").to_owned(),
                Some(Carried::Brief) => match &m.note {
                    Some(note) => localized!(
                        th,
                        "Its agent here starts from a brief of this conversation: {note}.",
                        "El agente empezará con un resumen de esta conversación: {note}."
                    ),
                    None => th
                        .tr("Its agent here starts from a brief of this conversation.")
                        .to_owned(),
                },
                None => String::new(),
            };
            let dismiss = m.id.clone();
            row()
                .key("move-line")
                .role("status")
                .label(localized!(
                    th,
                    "Moved here from {from}",
                    "Se trasladó aquí desde {from}"
                ))
                .w_full()
                .padding(space::X3)
                .gap(space::X3)
                .center_y()
                .child(parts::mark(th, Status::Done))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .child(
                            text::para(
                                th,
                                localized!(th, "Moved here from {from}.", "Se trasladó aquí desde {from}."),
                                text::UI_STRONG,
                            )
                            .color(th.ink),
                        )
                        .children(
                            (!carried.is_empty()).then(|| text::para(th, carried, text::UI).color(th.ink2)),
                        ),
                )
                .child(
                    theme::button(th, "move-dismiss", th.tr("Dismiss"), Tone::Quiet)
                        .on_press(move |s: &mut State| s.dismiss_move(dismiss.clone())),
                )
        }
        Step::Failed => {
            let error = m.error.clone().unwrap_or_default();
            let (dismiss, thread, again) = (m.id.clone(), m.thread.clone(), m.to.clone());
            row()
                .key("move-line")
                .role("status")
                .label(localized!(th, "Couldn't move to {to}", "No se pudo mover a {to}"))
                .w_full()
                .padding(space::X3)
                .gap(space::X3)
                .center_y()
                .child(parts::mark(th, Status::Failed))
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .child(
                            text::para(
                                th,
                                localized!(th, "Couldn't move to {to}.", "No se pudo mover a {to}."),
                                text::UI_STRONG,
                            )
                            .color(th.ink),
                        )
                        .child(
                            text::para(
                                th,
                                localized!(
                                    th,
                                    "{error} It stays on {from}, and works as before.",
                                    "{error} Sigue en {from} y funciona como antes."
                                ),
                                text::UI,
                            )
                            .color(th.ink2),
                        ),
                )
                .child(
                    theme::button(th, "move-dismiss", th.tr("Dismiss"), Tone::Quiet)
                        .on_press(move |s: &mut State| s.dismiss_move(dismiss.clone())),
                )
                .child(
                    theme::button(th, "move-retry", th.tr("Try again"), Tone::Secondary)
                        .on_press(move |s: &mut State| s.retry_move(thread.clone(), again.clone())),
                )
        }
        step => {
            let number = step.number();
            let value = (number - 1) as f32 / total as f32;
            col()
                .key("move-line")
                .role("status")
                .label(localized!(th, "Moving to {to}", "Moviendo a {to}"))
                .w_full()
                .padding(space::X3)
                .gap(space::X2)
                .child(
                    row()
                        .w_full()
                        .gap(space::X3)
                        .center_y()
                        .child(parts::mark(th, Status::Running))
                        .child(
                            text::line(
                                th,
                                localized!(th, "Moving to {to}", "Moviendo a {to}"),
                                text::UI_STRONG,
                            )
                            .color(th.ink),
                        ),
                )
                .child(parts::progress_block(
                    th,
                    dither::id::PROGRESS,
                    value,
                    !th.reduced_motion,
                    s.appearance.pacer.tick(),
                    &doing(m, s),
                    &localized!(th, "{number} of {total}", "{number} de {total}"),
                ))
        }
    };
    // Motion (A1): the card rises in when a move starts. Moving, moved and couldn't are its forms:
    // each its own screen (the new one rises in, the old one goes at once), so "Moving to studio"
    // never cross-fades into "Moved here from this-mac". The progress steps inside as the
    // commander reports them.
    let form = match m.step {
        Step::Done => "moved",
        Step::Failed => "failed",
        _ => "moving",
    };
    Some(
        motion::enter(col())
            .key(format!("move-card-{form}"))
            .w_full()
            .max_w(size::MEASURE)
            .transition_motion(motion::ENTER, rune::Anim::INSTANT)
            .motion_intent(rune::MotionIntent::CUT)
            .child(glass::card(th, content).w_full()),
    )
}

pub mod scenes;
#[cfg(test)]
mod tests;
