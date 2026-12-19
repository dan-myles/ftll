//! Move a thread between machines and follow its progress above the composer.
//!
//! "Move to machine…" (the thread's menu, ⌘K) asks which machine, among the others a new thread
//! of its project could go to: those holding a checkout and, for a repository, those the
//! commander can copy it to first; offline ones are shown and can't be picked. The commander runs the
//! move; its progress comes in the fleet ([`ftll_protocol::machine::Fleet::moves`]), and a line
//! at the end of the transcript follows it step by step: moving, moved (and whether the agent's
//! session came along or starts from a brief), or why it couldn't and where the thread stayed.
//! Each fleet update is a beat (A1), so the line and the sidebar row's machine change on the
//! design's springs rather than snapping.

use crate::i18n::Translate;
use ftll_design::theme::brand;
use ftll_protocol::transfer::{self, Carried, Move, Step};
use ftll_protocol::{Command, MachineId, ThreadId, flows::Peer, machine::MachineStatus};
use rune::{Current, El, Key, KeyEvent, Tx, col, el, row};

use super::{fleet, name_of};
use crate::app::State;
use crate::theme::parts::{Keys, Look, Tone};
use crate::theme::{Theme, glass, icon, motion, parts, size, text};

/// The open question: which thread, and which machine is highlighted.
#[derive(Debug, Clone, PartialEq)]
pub struct Mover {
    pub thread: ThreadId,
    /// Checkouts can reorder while the sheet is open.
    pub selected: MachineId,
}

/// The machines `thread` could move to: the others holding a checkout of its project, in the
/// project's order, then those the fleet says can take a copy of its repository.
pub fn destinations(s: &State, thread: &ThreadId) -> Vec<MachineId> {
    let Some(found) = s.store.shell.thread(thread) else {
        return Vec::new();
    };
    let here = found.machine.clone();
    let mut out = super::picker::machines(s, &found.project);
    for cold in super::picker::targets(s, &found.project) {
        if !out.contains(&cold) {
            out.push(cold);
        }
    }
    out.retain(|m| Some(m) != here.as_ref());
    out
}

/// `thread`'s latest move, as the commander last said.
pub fn of<'a>(s: &'a State, thread: &ThreadId) -> Option<&'a Move> {
    fleet(s)?.move_of(thread)
}

/// Whether the open thread is moving now. Only a fleet report advances the strip.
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

fn online(s: &State, id: &MachineId) -> bool {
    super::machine(s, id).is_some_and(|m| m.machine.status == MachineStatus::Online)
}

fn can_move(s: &State, thread: &ThreadId, to: &MachineId) -> bool {
    s.store
        .shell
        .thread(thread)
        .and_then(|t| t.machine.as_ref())
        .is_some_and(|from| online(s, from))
        && online(s, to)
        && destinations(s, thread).contains(to)
        && of(s, thread).is_none_or(|m| m.step.is_over())
}

impl State {
    pub fn ask_move(&mut self, thread: ThreadId) {
        let choices = destinations(self, &thread);
        let Some(selected) = choices
            .iter()
            .find(|m| online(self, m))
            .or_else(|| choices.first())
        else {
            self.transcript.toast = Some(self.tr("No other machine has a checkout of this project.").into());
            return;
        };
        self.machines.mover = Some(Mover {
            thread,
            selected: selected.clone(),
        });
    }

    /// A refresh can remove a checkout or take either end offline while the sheet is open.
    pub fn move_picked(&mut self) {
        let Some(mover) = &self.machines.mover else {
            return;
        };
        if !can_move(self, &mover.thread, &mover.selected) {
            return;
        }
        let interrupt = self
            .store
            .shell
            .thread(&mover.thread)
            .is_some_and(|t| t.status.is_running());
        let command = transfer::Command::Move {
            thread: mover.thread.clone(),
            to: mover.selected.clone(),
            interrupt,
        };
        self.close_mover();
        self.send(Command::Transfer(command));
    }

    pub fn close_mover(&mut self) {
        self.machines.mover = None;
    }

    fn step_mover(&mut self, by: isize) {
        let Some(mover) = &self.machines.mover else {
            return;
        };
        let choices: Vec<_> = destinations(self, &mover.thread)
            .into_iter()
            .filter(|id| online(self, id))
            .collect();
        if choices.is_empty() {
            return;
        }
        let n = choices.len() as isize;
        let next = choices
            .iter()
            .position(|m| m == &mover.selected)
            .map_or(if by > 0 { 0 } else { n - 1 }, |i| {
                (i as isize + by).rem_euclid(n)
            });
        if let Some(mover) = &mut self.machines.mover {
            mover.selected = choices[next as usize].clone();
        }
    }

    pub fn dismiss_move(&mut self, id: String) {
        self.machines.dismissed.insert(id);
    }

    /// A new turn might have started after the failed move. Confirm before stopping it.
    pub fn retry_move(&mut self, thread: ThreadId, to: MachineId) {
        if !can_move(self, &thread, &to) {
            return;
        }
        if self
            .store
            .shell
            .thread(&thread)
            .is_some_and(|t| t.status.is_running())
        {
            self.machines.mover = Some(Mover { thread, selected: to });
        } else {
            self.send(Command::Transfer(transfer::Command::Move {
                thread,
                to,
                interrupt: false,
            }));
        }
    }
}

fn choice(s: &State, th: &Theme, id: &MachineId, current: bool, selected: bool) -> El {
    let machine = super::machine(s, id).map(|entry| &entry.machine);
    let available = online(s, id);
    let enabled = !current && available;
    let selected = enabled && selected;
    let detail = if current {
        localized!(th, "Current", "Actual")
    } else if !available {
        th.tr("Offline").to_owned()
    } else {
        match machine
            .and_then(|m| m.load.as_ref())
            .map(|load| load.running_runs)
        {
            Some(1) => localized!(th, "1 run going", "1 en curso"),
            Some(n) if n > 1 => localized!(th, "{n} runs going", "{n} en curso"),
            _ => th.tr("Online").to_owned(),
        }
    };
    let name = name_of(s, id);
    let status = if enabled { brand::palette(th).sage } else { th.ink3 };
    let glyph = if machine.is_some_and(|m| m.os == "macos") {
        &icon::LAPTOP
    } else {
        &icon::SERVER
    };
    let mut r = row()
        .key(format!("move-to-{id}"))
        .role("radio")
        .label(format!("{name} · {detail}"))
        .checked(selected)
        .focusable(enabled)
        .w_full()
        .px(12.)
        .h(40.)
        .gap(10.)
        .center_y()
        .radius(brand::RADIUS_FIELD)
        .child(icon::icon(glyph, if available { th.ink2 } else { th.ink3 }))
        .child(
            text::clipped(th, name, brand::geist(14., 500., 22.))
                .color(if available { th.ink } else { th.ink3 })
                .grow(1.)
                .shrink()
                .min_w(0.),
        )
        .child(el().size(6., 6.).radius(3.).fill(status))
        .child(
            text::line(th, detail, brand::geist(13., 400., 20.))
                .min_w(82.)
                .color(status),
        )
        .child(
            el().size(16., 16.)
                .children(selected.then(|| icon::icon(&icon::CHECK, th.ink))),
        );
    if !enabled {
        return r.disabled(true);
    }
    let link = s
        .store
        .flows
        .as_ref()
        .and_then(|flows| flows.link(&Peer::Machine(id.clone())));
    let route = link
        .and_then(|l| l.route)
        .or_else(|| machine.and_then(|m| m.route));
    let chip = crate::connection::route_chip(th, route, link.and_then(|l| l.rtt_ms));
    r = if selected {
        r.fill(th.select).current(Current::True)
    } else {
        motion::hover(r, th.hover)
    };
    let id = id.clone();
    r.help(chip).hit().on_press(move |s: &mut State| {
        if let Some(mover) = &mut s.machines.mover {
            mover.selected = id.clone();
        }
    })
}

fn branch(s: &State, th: &Theme, thread: &ThreadId) -> Option<El> {
    let status = s.store.git.get(thread)?;
    let name = status.branch.as_deref()?;
    let p = brand::palette(th);
    let synced = status.upstream.is_some() && status.ahead == 0 && status.behind == 0;
    Some(
        row()
            .w_full()
            .px(10.)
            .center_y()
            .gap(8.)
            .h(32.)
            .child(icon::small(&icon::GIT_BRANCH, p.copper))
            .child(
                text::clipped(th, name, brand::CODE)
                    .color(th.ink)
                    .grow(1.)
                    .shrink()
                    .min_w(0.),
            )
            .children(synced.then(|| {
                row()
                    .center_y()
                    .gap(7.)
                    .child(icon::small(&icon::CHECK, p.sage))
                    .child(text::line(th, th.tr("Up to date"), brand::geist(13., 450., 20.)).color(p.sage))
            })),
    )
}

pub fn view(s: &State, th: &Theme) -> Option<El> {
    let mover = s.machines.mover.as_ref()?;
    let thread = s.store.shell.thread(&mover.thread)?;
    let choices = destinations(s, &mover.thread);
    let working = thread.status.is_running();
    let ready = can_move(s, &mover.thread, &mover.selected);
    let target = name_of(s, &mover.selected);
    let label = if working {
        th.tr("Stop and move").to_owned()
    } else if ready && target.chars().count() <= 22 {
        localized!(th, "Move to {target}", "Mover a {target}")
    } else {
        th.tr("Move").to_owned()
    };
    let mut go = parts::Button::new(label).keys(Keys::Return).tone(Tone::Primary);
    if !ready {
        go = go.look(Look::Disabled);
    }
    let title = localized!(
        th,
        "Move thread to another machine",
        "Mover el hilo a otro equipo"
    );
    let note = thread.machine.as_ref().map(|id| {
        let here = name_of(s, id);
        if !online(s, id) {
            localized!(th, "You can move this thread when {here} is back online.", "Podrás mover este hilo cuando {here} vuelva a conectarse.")
        } else if choices.is_empty() {
            th.tr("No other machine has a checkout of this project.").to_owned()
        } else if of(s, &mover.thread).is_some_and(|m| !m.step.is_over()) {
            localized!(th, "This thread is already moving.", "El hilo ya se está moviendo.")
        } else if !ready {
            th.tr("Offline. Moves need both machines online.").to_owned()
        } else {
            localized!(th, "The conversation and work will move from {here} to {target}. You can send new work once the move finishes.", "La conversación y el trabajo se moverán de {here} a {target}. Podrás enviar más trabajo cuando termine el traslado.")
        }
    });
    Some(
        col()
            .key("move-dialog")
            .role("dialog")
            .label(title.clone())
            .w(394.)
            .pt(12.)
            .gap(8.)
            .child(
                row()
                    .center_y()
                    .w_full()
                    .pl(18.)
                    .pr(12.)
                    .gap(8.)
                    .child(
                        text::para(th, title, brand::geist(15., 550., 22.))
                            .color(th.ink)
                            .grow(1.)
                            .shrink(),
                    )
                    .child(
                        parts::icon_button(th, &icon::X, th.tr("Close"))
                            .key("move-close")
                            .on_press(State::close_mover),
                    ),
            )
            .children(branch(s, th, &mover.thread).map(|line| line.px(18.)))
            .child(
                col()
                    .key("move-choices")
                    .role("radiogroup")
                    .label(th.tr("Machine"))
                    .w_full()
                    .max_h(200.)
                    .px(9.)
                    .scroll(rune::ScrollSpec { stick_bottom: false })
                    .children(thread.machine.as_ref().map(|id| choice(s, th, id, true, false)))
                    .children(
                        choices
                            .iter()
                            .map(|id| choice(s, th, id, false, *id == mover.selected)),
                    ),
            )
            .children(note.map(|line| {
                text::para(th, line, brand::geist(13., 400., 20.))
                    .wrap_anywhere()
                    .px(18.)
                    .py(4.)
                    .color(th.ink2)
            }))
            .children(working.then(|| {
                text::para(
                    th,
                    th.tr("It's working now. Moving stops its turn first."),
                    text::UI,
                )
                .px(18.)
                .color(th.ink)
            }))
            .child(
                row()
                    .w_full()
                    .px(15.)
                    .py(12.)
                    .center_y()
                    .gap(10.)
                    .border_sides(glass::TOP, th.line)
                    .child(el().grow(1.))
                    .child(
                        parts::Button::new(th.tr("Cancel"))
                            .keys(Keys::Text("esc"))
                            .tone(Tone::Quiet)
                            .build_paper(th)
                            .key("move-cancel")
                            .on_press(State::close_mover),
                    )
                    .child(go.build_paper(th).key("move-go").on_press(State::move_picked)),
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

/// A settled transfer and an offline host share the same space above the composer.
pub(super) fn notice(th: &Theme, key: &str, lamp: parts::Lamp, title: String, detail: String) -> El {
    let p = brand::palette(th);
    row()
        .key(key)
        .role("status")
        .label(title.clone())
        .w_full()
        .max_w(size::MEASURE)
        .center_y()
        .gap(14.)
        .py(18.)
        .border_sides([1., 0., 1., 0.], p.border)
        .child(parts::lamp(th, lamp, 7.))
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(3.)
                .child(text::para(th, title, brand::geist(15., 510., 23.)).color(p.foreground))
                .children(
                    (!detail.is_empty())
                        .then(|| text::para(th, detail, text::ACTIVITY).color(p.muted_foreground)),
                ),
        )
}

fn progress(s: &State, th: &Theme, m: &Move, to: &str) -> El {
    let p = brand::palette(th);
    let title = localized!(th, "Moving the session to {to}…", "Moviendo la sesión a {to}…");
    let step = m.step.number();
    let total = Step::ALL.len();
    let what = doing(m, s);
    let detail = localized!(th, "{what} · {step} of {total}", "{what} · {step} de {total}");
    // Each segment stays put between fleet updates, even during a long copy.
    const SEGMENTS: usize = 40;
    let done = SEGMENTS * (step - 1) / total;
    col()
        .key("move-line")
        .role("status")
        .label(title.clone())
        .help(detail.clone())
        .w_full()
        .gap(14.)
        .child(
            row()
                .center_y()
                .gap(8.)
                .child(parts::lamp(th, parts::Lamp::Live, 7.))
                .child(
                    text::para(th, title, brand::geist(13., 400., 20.))
                        .color(p.muted_foreground)
                        .shrink(),
                ),
        )
        .child(
            row()
                .key("move-progress")
                .role("progressbar")
                .label(detail)
                .gap(3.)
                .w_full()
                .children((0..SEGMENTS).map(|i| {
                    let ink = if i < done { p.live } else { p.input };
                    el().h(12.).grow(1.).fill(ink)
                })),
        )
}

/// One line follows a move from the first freeze through cleanup or rollback.
pub fn line(s: &State, th: &Theme) -> Option<El> {
    let id = s.selected.as_ref()?;
    let m = of(s, id)?;
    if s.machines.dismissed.contains(&m.id) {
        return None;
    }
    let (from, to) = (name_of(s, &m.from), name_of(s, &m.to));
    let dismiss = || {
        let id = m.id.clone();
        parts::icon_button(th, &icon::X, th.tr("Dismiss"))
            .key("move-dismiss")
            .on_press(move |s: &mut State| s.dismiss_move(id.clone()))
    };
    let (form, content) = match m.step {
        Step::Done => {
            let carried = match m.carried {
                Some(Carried::Session) => th.tr("The full agent session came with you.").to_owned(),
                Some(Carried::Brief) => match &m.note {
                    Some(note) => localized!(
                        th,
                        "The agent starts from a summary of this thread. {note}",
                        "El agente empezará con un resumen de este hilo. {note}"
                    ),
                    None => th
                        .tr("Its agent here starts from a brief of this conversation.")
                        .to_owned(),
                },
                None => String::new(),
            };
            (
                "moved",
                notice(
                    th,
                    "move-line",
                    parts::Lamp::Live,
                    localized!(th, "Moved to {to}", "Trasladado a {to}"),
                    carried,
                )
                .child(dismiss()),
            )
        }
        Step::Failed => {
            let (thread, again) = (m.thread.clone(), m.to.clone());
            let enabled = can_move(s, &thread, &again);
            let retry = parts::Button::new(th.tr("Retry move"))
                .look(if enabled { Look::Rest } else { Look::Disabled })
                .build(th)
                .key("move-retry")
                .on_press(move |s: &mut State| s.retry_move(thread.clone(), again.clone()));
            let error = m
                .error
                .clone()
                .unwrap_or_else(|| localized!(th, "Couldn't move to {to}.", "No se pudo mover a {to}."));
            (
                "failed",
                notice(
                    th,
                    "move-line",
                    parts::Lamp::Signal,
                    localized!(th, "This thread stayed on {from}", "Este hilo sigue en {from}"),
                    error,
                )
                .child(retry)
                .child(dismiss()),
            )
        }
        _ => ("moving", progress(s, th, m, &to)),
    };
    // Replace the previous status immediately so two sentences never overlap.
    Some(
        motion::enter(col())
            .key(format!("move-card-{form}"))
            .w_full()
            .max_w(size::MEASURE)
            .transition_motion(motion::ENTER, rune::Anim::INSTANT)
            .motion_intent(rune::MotionIntent::CUT)
            .child(content),
    )
}

pub mod scenes;
