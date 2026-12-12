//! Messages waiting for the agent to finish, above the field: send one now (steering it into the
//! run), edit it in the field, move it up or down, or remove it. The daemon holds the queue.

use crate::i18n::Translate;
use ftll_protocol::{Command, QueuedId, RunStatus};
use rune::{El, col, row};

use crate::app::State;
use crate::theme::{Theme, size, space, text};

impl State {
    fn queue_command(&mut self, command: impl FnOnce(ftll_protocol::ThreadId) -> Command) {
        if let Some(thread) = self.selected.clone() {
            self.send(command(thread));
        }
    }

    pub fn send_queued_now(&mut self, id: QueuedId) {
        self.queue_command(|thread| Command::QueueSendNow { thread, id });
    }

    pub fn remove_queued(&mut self, id: QueuedId) {
        self.queue_command(|thread| Command::QueueRemove { thread, id });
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
    let mut list = col()
        .key("queue")
        .w_full()
        .px(space::X4)
        .pt(space::X2)
        .gap(space::X1)
        .child(
            text::line(th, status(s, queue), text::UI)
                .key("queue-status")
                .color(th.ink3),
        );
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
        // The message leads; its controls stay quiet.
        let button = |key: &str, label: &str| super::quiet_chip(th, &format!("{key}-{id}"), label, th.ink3);
        let (now, edit, remove, up, down) = (id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
        let mut controls = row().gap(2.0).child(
            button("queued-send", th.tr("Send now"))
                .on_press(move |s: &mut State| s.send_queued_now(now.clone())),
        );
        // One that may already have reached the agent goes as it is, with the same id.
        if !message.maybe_received {
            controls = controls.child(
                button("queued-edit", th.tr("Edit"))
                    .on_press(move |s: &mut State| s.edit_queued(edit.clone())),
            );
        }
        if at > 0 {
            let to = (at - 1) as u32;
            controls = controls
                .child(button("queued-up", "↑").on_press(move |s: &mut State| s.move_queued(up.clone(), to)));
        }
        if at < last {
            let to = (at + 1) as u32;
            controls = controls.child(
                button("queued-down", "↓").on_press(move |s: &mut State| s.move_queued(down.clone(), to)),
            );
        }
        controls = controls.child(
            button("queued-remove", "×").on_press(move |s: &mut State| s.remove_queued(remove.clone())),
        );
        list = list.child(
            row()
                .key(format!("queued-{id}"))
                .w_full()
                .min_h(size::ROW)
                .gap(space::X2)
                .center_y()
                .child(
                    text::clipped(th, summary, text::UI)
                        .color(if editing { th.ink3 } else { th.ink })
                        .grow(1.0)
                        .shrink(),
                )
                .child(controls),
        );
        if let Some(why) = note(th.language, message, s.running()) {
            list = list.child(
                text::para(th, why, text::UI)
                    .key(format!("queued-note-{id}"))
                    .color(th.ink3),
            );
        }
        if let Some(error) = &message.error {
            list = list.child(
                text::para(
                    th,
                    localized!(th, "Couldn't send: {error}", "No se pudo enviar: {error}"),
                    text::UI,
                )
                .key(format!("queued-error-{id}"))
                .color(th.fail),
            );
        }
    }
    Some(list)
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
