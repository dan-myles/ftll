//! One recovery step for the latest failed turn. Never rerun a prompt on the user's behalf.

use crate::i18n::Translate;
use ftll_client::ThreadView;
use ftll_protocol::{Millis, RunStatus, ThreadStatus, TurnItem};
use rune::{El, Tx, col, row};

use crate::app::State;
use crate::sidebar::threads::resumes_at;
use crate::theme::parts::Tone;
use crate::theme::{self, Theme, motion, parts, space, text};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Current {
    resume: Option<Millis>,
    reset: Option<Millis>,
}

/// A new run, a changed account meter or an acknowledgement from the machine
/// can change the guidance without changing the item itself.
pub(super) fn current(s: &State, view: &ThreadView, index: usize) -> Option<Current> {
    let run = view.runs.last()?;
    if run.status != RunStatus::Failed || view.items[index].run.as_ref() != Some(&run.id) {
        return None;
    }
    let thread = s.store.shell.thread(&view.thread.id)?;
    (thread.status == ThreadStatus::Failed).then(|| Current {
        resume: resumes_at(thread),
        reset: s.reset_at(),
    })
}

pub(crate) fn is_limit(message: &str) -> bool {
    matches!(failure(message), Some(Failure::Limit))
}

/// The snapshot’s last error must belong to the last run. A new run can
/// arrive before its first item.
pub(crate) fn limit_card(s: &State) -> bool {
    let Some(view) = s.thread() else { return false };
    let Some((index, true)) = s.transcript.timeline.last_error else {
        return false;
    };
    current(s, view, index).is_some()
}

/// A reset time is only a schedule. Wait for a running continuation
/// after the limit, and hand back to the normal verb on its first response.
pub(super) fn resuming(s: &State) -> bool {
    use ftll_protocol::TurnItemBody;
    let Some(view) = s.thread() else { return false };
    let [.., previous, active] = view.runs.as_slice() else {
        return false;
    };
    let [.., error, prompt] = view.items.as_slice() else {
        return false;
    };
    active.status == RunStatus::Running
        && previous.status == RunStatus::Failed
        && error.run.as_ref() == Some(&previous.id)
        && prompt.run.as_ref() == Some(&active.id)
        && s.transcript.timeline.last_error == Some((view.items.len() - 2, true))
        && matches!(&prompt.body, TurnItemBody::UserMessage {text, attachments} if text == "continue" && attachments.is_empty())
}

enum Failure {
    Stopped,
    Login,
    Key,
    Limit,
}

/// Recognise the gateway's status, not a port, file name or request id.
fn failure(message: &str) -> Option<Failure> {
    let lower = message.trim().to_ascii_lowercase();
    let status = |code: &str| {
        lower.match_indices(code).any(|(i, _)| {
            let before = lower[..i].trim_end_matches([' ', ':', '=']);
            let after = &lower[i + code.len()..];
            (before.is_empty()
                || ["http", "status", "status code", "gateway returned"]
                    .iter()
                    .any(|label| {
                        before
                            .strip_suffix(label)
                            .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with(char::is_whitespace))
                    }))
                && after
                    .chars()
                    .next()
                    .is_none_or(|c| c.is_ascii_whitespace() || matches!(c, ':' | ',' | '.' | ')'))
        })
    };
    if lower.starts_with("opencode stopped unexpectedly")
        || lower.starts_with("opencode stopped before this run finished")
    {
        Some(Failure::Stopped)
    } else if lower.starts_with("sign in to ") && lower.contains(" again:") {
        Some(Failure::Login)
    } else if status("401")
        || lower.contains("invalid api key")
        || lower.contains("invalid_api_key")
        || (lower.contains(" refused the key ") && lower.ends_with("replace it in accounts."))
    {
        Some(Failure::Key)
    } else if status("429") || lower.contains("too many requests") || lower.contains("rate limit exceeded") {
        Some(Failure::Limit)
    } else {
        None
    }
}

pub(super) fn view(s: &State, th: &Theme, item: &TurnItem, message: &str, current: Current) -> El {
    use ftll_design::theme::brand;
    let kind = failure(message);
    let action = |label: &str| theme::button(th, &format!("recover-{}", item.id), label, Tone::Secondary);
    let key = format!("error-details-{}", item.id);
    let expanded = s.transcript.is_expanded(&key);
    let (heading, hint, next) = match kind {
        Some(Failure::Stopped) => (
            localized!(th, "OpenCode stopped", "OpenCode se detuvo"),
            localized!(
                th,
                "The agent exited unexpectedly. FTLL restarts it automatically.",
                "El agente se cerró inesperadamente. FTLL lo reinicia automáticamente."
            ),
            action(th.tr("Write a follow-up"))
                .on_press_tx(|_: &mut State, tx: &mut Tx| tx.focus("composer-input", false)),
        ),
        Some(Failure::Login) => (
            localized!(th, "Sign-in required", "Inicia sesión"),
            localized!(
                th,
                "Sign in again to resume this thread.",
                "Vuelve a iniciar sesión para reanudar este hilo."
            ),
            action(&localized!(th, "Sign in", "Iniciar sesión")).on_press(State::open_accounts_page),
        ),
        Some(Failure::Key) => (
            th.tr("The provider refused access").to_owned(),
            th.tr("Check the provider’s API key in Accounts.").to_owned(),
            action(th.tr("Open Accounts")).on_press(State::open_accounts_page),
        ),
        Some(Failure::Limit) => {
            if let Some(at) = current.resume.or(current.reset) {
                crate::composer::limits::retry(
                    th,
                    at,
                    current.resume.is_some(),
                    localized!(th, "Waiting for capacity", "Esperando disponibilidad"),
                )
            } else {
                (
                    th.tr("Usage limit reached").to_owned(),
                    localized!(
                        th,
                        "The provider hasn’t reported a reset time.",
                        "El proveedor no ha indicado cuándo se restablecerá la cuota."
                    ),
                    action(&localized!(th, "Change model", "Cambiar modelo"))
                        .on_press(State::open_model_picker),
                )
            }
        }
        None => {
            let thread = item.thread.clone();
            let run = item.run.clone();
            (
                localized!(th, "Run failed", "Falló la ejecución"),
                text::sentence(message.lines().next().unwrap_or_default()),
                action(&localized!(th, "Retry", "Reintentar")).on_press(move |s: &mut State| {
                    if s.selected.as_ref() == Some(&thread)
                        && s.thread().and_then(|v| v.runs.last()).is_some_and(|last| {
                            last.status == RunStatus::Failed && Some(&last.id) == run.as_ref()
                        })
                    {
                        s.resume(thread.clone());
                    }
                }),
            )
        }
    };
    // A transcript row lays out immediately. Reserve the same slot for the
    // model choice, the scheduled retry and its cancellation.
    let next = if matches!(kind, Some(Failure::Limit)) {
        let resume = localized!(th, "Resume at 00:00", "Reanudar a las 00:00");
        let cancel = localized!(th, "Cancel retry", "Cancelar reintento");
        let model = localized!(th, "Change model", "Cambiar modelo");
        let width = [resume, cancel, model]
            .iter()
            .map(|label| rune::text::measure(label, &[], th.text(text::UI_STRONG), None).0)
            .fold(0., f32::max)
            .ceil()
            + 2. * (space::X3 + 2.);
        row().w(width).justify_end().child(motion::words(
            th,
            row()
                .key(format!(
                    "retry-action-{}-{}",
                    current.reset.is_some(),
                    current.resume.is_some()
                ))
                .child(next),
        ))
    } else {
        next
    };
    let details =
        super::items::details_button(th, &key, expanded).on_press(move |s: &mut State| s.toggle(&key));
    col()
        .key(format!("item-{}", item.id))
        .w_full()
        .py(18.)
        .gap(12.)
        .border_sides([1., 0., 1., 0.], th.line)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(14.)
                .flex_wrap()
                .child(motion::swap(
                    "recovery-lamp",
                    current.resume.is_some(),
                    parts::lamp(
                        th,
                        if matches!(kind, Some(Failure::Limit)) && current.resume.is_some() {
                            parts::Lamp::Live
                        } else {
                            parts::Lamp::Signal
                        },
                        7.,
                    ),
                ))
                .child(
                    col()
                        .grow(1.)
                        .min_w(160.)
                        .gap(3.)
                        .child(motion::words(
                            th,
                            text::para(th, &heading, brand::geist(15., 510., 23.))
                                .key(format!("recovery-title-{}", rune::memo::digest(&heading).0))
                                .color(th.ink),
                        ))
                        .child(motion::words(
                            th,
                            text::para(th, &hint, brand::geist(14., 400., 21.))
                                .key(format!("recovery-hint-{}", rune::memo::digest(&hint).0))
                                .color(th.ink2)
                                .wrap_anywhere(),
                        )),
                )
                .child(motion::screen(next))
                .child(details),
        )
        .children(expanded.then(|| {
            let copy = message.to_owned();
            motion::unfold_late(
                col()
                    .key(format!("error-report-{}", item.id))
                    .w_full()
                    .gap(space::X3)
                    .child(
                        text::para(
                            th,
                            if kind.is_none() {
                                message.split_once('\n').map_or(message, |(_, details)| details)
                            } else {
                                message
                            },
                            brand::CODE,
                        )
                        .key(format!("error-message-{}", item.id))
                        .wrap_anywhere()
                        .color(th.ink2)
                        .selectable(true),
                    )
                    .child(
                        row()
                            .flex_wrap()
                            .gap(space::X2)
                            .child(
                                theme::button(
                                    th,
                                    &format!("copy-error-{}", item.id),
                                    &localized!(th, "Copy details", "Copiar detalles"),
                                    Tone::Secondary,
                                )
                                .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(copy.clone())),
                            )
                            .child(
                                theme::button(
                                    th,
                                    &format!("diagnose-error-{}", item.id),
                                    &localized!(th, "Open diagnostics", "Abrir diagnóstico"),
                                    Tone::Secondary,
                                )
                                .on_press(|s: &mut State| {
                                    s.open_settings_page(ftll_protocol::settings::Page::Diagnostics)
                                }),
                            ),
                    ),
            )
        }))
}

/// The shell carries the outcome even for a thread we aren't watching. A
/// transcript snapshot fills in the cause after reopening a failed thread.
pub(crate) fn observe(s: &State, update: &ftll_client::Update) -> Option<(ftll_protocol::ThreadId, bool)> {
    use ftll_client::{Topic, Update};
    use ftll_protocol::{Event, RunOutcome, StreamItem, TurnItemBody};
    match update {
        Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(record),
        } if s.store.shell.seq.is_none_or(|seq| record.seq > seq) => match &record.event {
            Event::RunFinished { thread, outcome, .. } => Some((
                thread.clone(),
                matches!(outcome, RunOutcome::Failed { message } if is_limit(message)),
            )),
            Event::ThreadDeleted { thread } => Some((thread.clone(), false)),
            _ => None,
        },
        Update::Stream {
            topic: Topic::Thread(id),
            item: StreamItem::Thread(snapshot),
        } if snapshot.thread.status == ThreadStatus::Failed
            && s.store
                .shell
                .thread(id)
                .is_some_and(|t| t.sidebar.finished == snapshot.thread.sidebar.finished) =>
        {
            let run = snapshot.runs.last()?;
            let message = snapshot.items.iter().rev().find_map(|item| match &item.body {
                TurnItemBody::Error { message }
                    if item.parent.is_none() && item.run.as_ref() == Some(&run.id) =>
                {
                    Some(message)
                }
                _ => None,
            })?;
            Some((id.clone(), is_limit(message)))
        }
        _ => None,
    }
}

impl State {
    pub(crate) fn note_limit(&mut self, id: &ftll_protocol::ThreadId, limited: bool) {
        let next = if limited {
            self.store.shell.thread(id).map(|t| t.sidebar.finished)
        } else {
            None
        };
        if self.sidebar.limited.get(id).copied() != next {
            match next {
                Some(count) => {
                    self.sidebar.limited.insert(id.clone(), count);
                }
                None => {
                    self.sidebar.limited.remove(id);
                }
            }
            self.sidebar.limit_revision += 1;
        }
    }
}
