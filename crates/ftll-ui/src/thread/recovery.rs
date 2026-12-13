//! One recovery step for the latest failed turn. Never rerun a prompt on the user's behalf.

use crate::i18n::Translate;
use ftll_client::ThreadView;
use ftll_protocol::{Millis, RunStatus, ThreadStatus, TurnItem};
use rune::{El, Tx, col, row};

use crate::app::State;
use crate::sidebar::threads::{clock, resumes_at};
use crate::theme::parts::Tone;
use crate::theme::{self, Status, Theme, glass, icon, motion, parts, space, text};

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

pub(super) fn view(s: &State, th: &Theme, item: &TurnItem, message: &str, current: Current) -> Option<El> {
    let kind = failure(message)?;
    let action = |label| theme::button(th, &format!("recover-{}", item.id), label, Tone::Secondary);
    let (heading, hint, next) = match kind {
        Failure::Stopped => (
            th.tr("OpenCode stopped before it finished"),
            th.tr("FTLL restarts OpenCode automatically. Check the work so far, then ask the agent to continue.")
                .into(),
            Some(
                action(th.tr("Write a follow-up"))
                    .on_press_tx(|_: &mut State, tx: &mut Tx| tx.focus("composer-input", false)),
            ),
        ),
        Failure::Login | Failure::Key => (
            th.tr("The provider refused access"),
            if matches!(kind, Failure::Login) {
                th.tr("Sign in again in Accounts.")
            } else {
                th.tr("Check the provider’s API key in Accounts.")
            }
            .into(),
            Some(action(th.tr("Open Accounts")).on_press(State::open_accounts_page)),
        ),
        Failure::Limit => {
            let schedule = |label: &str| {
                theme::button(th, "resume-at-reset", label, Tone::Secondary)
                    .on_press(State::toggle_resume_at_reset)
            };
            let (hint, next) = if let Some(at) = current.resume {
                (
                    localized!(th,"Resumes at {} when the limit resets.", "Se reanuda a las {} cuando se restablezca el límite.", clock(at)),
                    Some(schedule(th.tr("Cancel resume"))),
                )
            } else if let Some(at) = current.reset {
                (
                    th.tr("Your agent can continue when the limit resets.").into(),
                    Some(schedule(&localized!(th, "Resume at {}", "Reanudar a las {}", clock(at)))),
                )
            } else {
                (
                    th.tr("Try again later or choose a model from another provider.").into(),
                    Some(action(th.tr("Choose model")).on_press(State::open_model_picker)),
                )
            };
            (th.tr("Usage limit reached"), hint, next)
        }
    };
    let key = format!("error-details-{}", item.id);
    let expanded = s.transcript.is_expanded(&key);
    let show = th.tr("Show details");
    let hide = th.tr("Hide details");
    let label = if expanded { hide } else { show };
    // Keep the hit target and its text box fixed when the verb changes.
    let width = |label| rune::text::measure(label, &[], th.text(text::UI), None).0;
    let details = super::items::quiet_button(th, key.clone(), label)
        .child(motion::screen(
            text::line(th, label, text::UI)
                .key(format!("{key}-{expanded}"))
                .w(width(show).max(width(hide)))
                .color(th.ink3),
        ))
        .on_press(move |s: &mut State| s.toggle(&key));
    Some(
        glass::card(
            th,
            col()
                .key(format!("item-{}", item.id))
                .w_full()
                .padding(space::X4)
                .gap(space::X2),
        )
        .child(
            row()
                .center_y()
                .gap(space::X2)
                .child(if matches!(kind, Failure::Limit) {
                    icon::icon(&icon::CLOCK, th.ink2)
                } else {
                    parts::mark(th, Status::Failed)
                })
                .child(text::para(th, heading, text::READ_STRONG).color(th.ink).shrink()),
        )
        .child(text::para(th, hint, text::UI).color(th.ink2))
        .child(
            row()
                .flex_wrap()
                .center_y()
                .gap(space::X2)
                .children(next)
                .child(details),
        )
        .children(expanded.then(|| {
            motion::unfold(
                text::para(th, message, text::CODE)
                    .key(format!("error-message-{}", item.id))
                    .wrap_anywhere()
                    .color(th.ink2)
                    .selectable(true),
            )
        })),
    )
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
