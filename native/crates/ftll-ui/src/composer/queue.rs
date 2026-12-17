//! Messages waiting for the agent to finish, above the field: send one now (steering it into the
//! run), edit it in the field, move it up or down, or remove it. The daemon holds the queue.

use crate::i18n::Translate;
use ftll_protocol::{Command, QueuedId, RunStatus};
use rune::{El, col, row};

use crate::app::State;
use crate::theme::{
    self, Theme, glass, icon, motion,
    parts::{self, Glyph, Tone},
    radius, size, space, text,
};

impl State {
    fn queue_command(&mut self, command: impl FnOnce(ftll_protocol::ThreadId) -> Command) {
        if let Some(thread) = self.selected.clone() {
            self.send(command(thread));
        }
    }

    pub(super) fn ask_clear_queue(&mut self) {
        if let Some(view) = self.thread() {
            self.composer.clear_queue = view.queue.iter().map(|m| m.id.clone()).collect();
        }
    }

    pub(super) fn confirm_clear_queue(&mut self) {
        // A message that arrived while the confirmation was open stays queued.
        let ids = std::mem::take(&mut self.composer.clear_queue);
        if let Some(thread) = self.selected.clone() {
            self.clear_queued(thread, ids);
        }
    }

    pub fn send_queued_now(&mut self, id: QueuedId) {
        self.queue_command(|thread| Command::QueueSendNow { thread, id });
    }

    pub fn remove_queued(&mut self, id: QueuedId) {
        self.queue_command(|thread| Command::QueueRemove { thread, id });
    }

    /// Remove from the tail and wait for each acknowledgement. Removing a blocked
    /// head first could send the very next message before its removal reached the machine.
    pub(super) fn clear_queued(&mut self, thread: ftll_protocol::ThreadId, mut ids: Vec<QueuedId>) {
        let Some(id) = ids.pop() else { return };
        if self.selected.as_ref() == Some(&thread) && self.composer.editing.as_ref() == Some(&id) {
            self.composer.editing = None;
        }
        self.composer_ask(
            Command::QueueRemove {
                thread: thread.clone(),
                id,
            },
            super::Asked::ClearQueue(thread, ids),
        );
    }

    pub fn move_queued(&mut self, id: QueuedId, to: u32) {
        self.queue_command(|thread| Command::QueueMove { thread, id, to });
    }

    /// Puts a queued message's text in the field; sending saves it back.
    pub fn edit_queued(&mut self, id: QueuedId) {
        let text = self
            .thread()
            .and_then(|view| view.queue.iter().find(|m| m.id == id))
            .map(|m| m.text.clone());
        if let Some(text) = text {
            self.composer.set_draft(text);
            self.composer.editing = Some(id);
        }
    }
}

pub fn view(s: &State, th: &Theme) -> Option<El> {
    let queue = &s.thread()?.queue;
    if queue.is_empty() {
        return None;
    }
    let count = queue.len();
    let first = &queue[0];
    let interrupted = s
        .thread()?
        .runs
        .last()
        .is_some_and(|r| r.status == RunStatus::Interrupted);
    let waiting = !s.running() && queue.iter().any(|m| m.waiting_for_slot);
    let (state, action) = if waiting {
        (slot_wait(s), String::new())
    } else if first.returned {
        (
            localized!(
                th,
                "Agent busy · Returned to the front",
                "Agente ocupado · De nuevo al principio"
            ),
            localized!(th, "Try again", "Reintentar"),
        )
    } else if s.running() {
        (
            localized!(th, "Next", "Siguiente"),
            localized!(th, "Send next", "Enviar siguiente"),
        )
    } else if interrupted {
        (
            localized!(th, "Stopped by you", "Detenido por ti"),
            localized!(th, "Resume queue", "Reanudar cola"),
        )
    } else {
        (status(s, queue), localized!(th, "Send next", "Enviar siguiente"))
    };
    let mut list = col()
        .key("queue-rows")
        .w_full()
        .max_h(168.)
        .scroll(rune::ScrollSpec::default());
    let last = queue.len() - 1;
    for (at, message) in queue.iter().enumerate() {
        let id = message.id.clone();
        let editing = s.composer.editing.as_ref() == Some(&id);
        let mut summary = message.text.lines().next().unwrap_or_default().to_owned();
        if !message.attachments.is_empty() {
            summary.push_str(&localized!(
                th,
                "  +{} attached",
                "  +{} adjuntos",
                message.attachments.len()
            ));
        }
        let button = |key: &str, label: &str, face: El| {
            motion::press(motion::hover(
                row()
                    .key(format!("{key}-{id}"))
                    .role("button")
                    .label(label.to_owned())
                    .help(label.to_owned())
                    .focusable(true)
                    .hit()
                    .center()
                    .size(size::PILL, size::PILL)
                    .radius(radius::CHIP)
                    .child(face),
                th.hover,
            ))
        };
        let (now, edit, remove, up, down) = (id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
        let mut controls = row()
            .key(format!("queue-controls-{id}"))
            .gap(2.)
            .children((!waiting).then(|| {
                button(
                    "queued-send",
                    th.tr("Send now"),
                    parts::glyph_sized(Glyph::Play, th.ink3, icon::SIZE),
                )
                .on_press(move |s: &mut State| s.send_queued_now(now.clone()))
            }));
        // One that may already have reached the agent goes as it is, with the same id.
        if !message.maybe_received {
            controls = controls.child(
                button("queued-edit", th.tr("Edit"), icon::icon(&icon::PENCIL, th.ink3))
                    .on_press(move |s: &mut State| s.edit_queued(edit.clone())),
            );
        }
        // Leave each movement control its own slot so the remaining
        // buttons don't slide twice when either neighbour disappears.
        let slot = || rune::el().size(size::PILL, size::PILL);
        if at > 0 {
            let to = (at - 1) as u32;
            controls = controls.child(
                button(
                    "queued-up",
                    &localized!(th, "Move up", "Subir"),
                    icon::icon(&icon::ARROW_UP, th.ink3),
                )
                .on_press(move |s: &mut State| s.move_queued(up.clone(), to)),
            );
        } else {
            controls = controls.child(slot());
        }
        if at < last {
            let to = (at + 1) as u32;
            controls = controls.child(
                button(
                    "queued-down",
                    &localized!(th, "Move down", "Bajar"),
                    icon::icon(&icon::ARROW_UP, th.ink3).rotate(std::f32::consts::PI),
                )
                .on_press(move |s: &mut State| s.move_queued(down.clone(), to)),
            );
        } else {
            controls = controls.child(slot());
        }
        controls = controls.child(
            button("queued-remove", th.tr("Remove"), icon::icon(&icon::X, th.ink3))
                .on_press(move |s: &mut State| s.remove_queued(remove.clone())),
        );
        let mut detail = if at == 0 {
            state.clone()
        } else {
            th.tr("Waiting").to_owned()
        };
        let mut key = format!("queued-state-{id}");
        let mut ink = th.ink3;
        if let Some(note) = note(th.language, message, s.running()) {
            key = format!("queued-note-{id}");
            if message.maybe_received || at > 0 {
                detail = note;
            }
        }
        if !s.running() && message.waiting_for_slot {
            key = format!("queued-slot-{id}");
            detail = slot_wait(s);
        }
        if let Some(error) = &message.error {
            key = format!("queued-error-{id}");
            detail = localized!(th, "Couldn't send: {error}", "No se pudo enviar: {error}");
            ink = th.fail;
        }
        let message = col()
            .min_w(0.)
            .grow(1.)
            .shrink()
            .gap(3.)
            .child(text::clipped(th, summary, text::TURN_TITLE).color(if editing { th.ink3 } else { th.ink }))
            .child(motion::words(
                th,
                col()
                    .key(format!("queue-detail-{id}-{}", rune::memo::digest(&detail).0))
                    .child(
                        text::clipped(th, &detail, text::TURN_DETAIL)
                            .key(key)
                            .help(detail)
                            .color(ink),
                    ),
            ));
        let line = row()
            .key(format!("queued-{id}"))
            // A reordering row carries its ground across its neighbour.
            .fill(th.base)
            .w_full()
            .min_h(56.)
            .border_sides(glass::TOP, th.line)
            .gap(13.)
            .center_y();
        list = list.child(motion::above_controls(
            th,
            line.child(icon::icon(&icon::CLOCK, th.ink3))
                .child(message)
                .child(controls),
        ));
    }
    let next = first.id.clone();
    let amount = if count == 1 {
        localized!(th, "1 message", "1 mensaje")
    } else {
        localized!(th, "{count} messages", "{count} mensajes")
    };
    let header = row()
        .center_y()
        .gap(space::X3)
        .child(text::line(th, th.tr("Queue"), ftll_design::theme::brand::SECTION).color(th.ink))
        .child(row().grow(1.))
        .child(motion::words(
            th,
            row().key(format!("queue-count-{count}")).child(
                text::line(th, amount, text::TURN_META)
                    .key("queue-status")
                    .label(status(s, queue))
                    .color(th.ink3),
            ),
        ));
    let clear = if !queue.iter().any(|m| s.composer.clear_queue.contains(&m.id)) {
        theme::button(th, "queue-clear", th.tr("Clear"), Tone::Secondary).on_press(State::ask_clear_queue)
    } else {
        row()
            .key("queue-confirmation")
            .gap(space::X2)
            .child(
                theme::button(th, "queue-keep", th.tr("Cancel"), Tone::Quiet)
                    .on_press(|s: &mut State| s.composer.clear_queue.clear()),
            )
            .child(
                theme::button(
                    th,
                    "queue-confirm",
                    &localized!(th, "Clear queue", "Vaciar cola"),
                    Tone::Destructive,
                )
                .on_press(State::confirm_clear_queue),
            )
    };
    Some(
        col()
            .key("queue")
            .w_full()
            .gap(11.)
            .pb(11.)
            .child(header)
            .child(list)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(10.)
                    .flex_wrap()
                    .child(rune::el().grow(1.))
                    .child(motion::page(th, clear))
                    .children((!waiting).then(|| {
                        theme::button(th, "queue-next", &action, Tone::Primary)
                            .on_press(move |s: &mut State| s.send_queued_now(next.clone()))
                    })),
            ),
    )
}

/// Why a message that came back from the agent unsent is waiting, if it did.
pub fn note(
    language: crate::theme::Language,
    message: &ftll_protocol::QueuedMessage,
    running: bool,
) -> Option<String> {
    let waiting =
        (message.returned && running).then_some(language.tr("Waiting for the agent to finish its own work."));
    let unconfirmed = message
        .maybe_received
        .then_some(language.tr("Delivery unconfirmed. It may already have reached the agent."));
    match (waiting, unconfirmed) {
        (Some(waiting), Some(unconfirmed)) => Some(format!("{waiting} {unconfirmed}")),
        (one, other) => one.or(other).map(str::to_owned),
    }
}

fn slot_wait(s: &State) -> String {
    match s.thread().and_then(|view| view.thread.machine.as_ref()) {
        Some(id) => localized!(
            s,
            "Waiting for a free slot on {}",
            "En espera de un espacio libre en {}",
            crate::machines::name_of(s, id)
        ),
        None => localized!(s, "Waiting for a free slot", "En espera de un espacio libre"),
    }
}

/// The line above the queue: whether it goes on its own, and if not, why and how to go on.
pub fn status(s: &State, queue: &[ftll_protocol::QueuedMessage]) -> String {
    let count = queue.len();
    if s.running() {
        return localized!(
            s,
            "{count} queued, sent when the agent finishes",
            "{count} en cola para cuando termine el agente"
        );
    }
    if queue.iter().any(|m| m.waiting_for_slot) {
        return slot_wait(s);
    }
    if queue.first().is_some_and(|m| m.error.is_some()) {
        return localized!(
            s,
            "{count} queued and paused. Fix or remove the first one to go on.",
            "{count} en pausa. Corrige o quita el primer mensaje para continuar."
        );
    }
    let last = s.thread().and_then(|view| view.runs.last()).map(|run| run.status);
    match last {
        Some(RunStatus::Interrupted) => localized!(
            s,
            "{count} queued, paused after Stop. Send now to go on.",
            "{count} en pausa tras detener la ejecución. Pulsa Enviar ahora para continuar."
        ),
        Some(RunStatus::Failed) => localized!(
            s,
            "{count} queued, paused after a failed run. Send now to go on.",
            "{count} en pausa tras un error. Pulsa Enviar ahora para continuar."
        ),
        Some(RunStatus::Completed) => localized!(
            s,
            "{count} queued, sending the next one",
            "{count} en cola. Enviando el siguiente"
        ),
        _ => localized!(
            s,
            "{count} queued and paused. Send now to go on.",
            "{count} en pausa. Pulsa Enviar ahora para continuar."
        ),
    }
}
