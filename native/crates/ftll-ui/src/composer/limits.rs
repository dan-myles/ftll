//! Usage limits (U6): the account's allowance where the project runs, when its agent harness
//! reports one (OpenCode 2.4.6: its own Console's meters and budgets). The toolbar shows the
//! fullest meter, above the field, once it passes [`SHOWN_FROM`]; used up, it says when it
//! resets, and a thread whose run failed on it can be set to resume then: its machine keeps the
//! time and resumes it, also with no app open (`thread.resume_at`).

use crate::i18n::Translate;
use ftll_client::Update;
use ftll_protocol::composer::UsageLimits;
use ftll_protocol::{Command, Event, EventRecord, Millis, ProjectId, StreamItem, ThreadId, ThreadStatus};
use rune::{El, row};

use super::Asked;
use crate::app::State;
use crate::theme::{self, Theme, parts::Tone, text};

/// The meter shows from this much used, in percent.
pub const SHOWN_FROM: f32 = 75.0;

/// Asked again no sooner than this, in ms, unless a run finished meanwhile.
const FRESH_FOR: Millis = 60_000;

/// What the composer knows of a project's allowance.
#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    pub limits: Option<UsageLimits>,
    pub at: Millis,
}

impl State {
    /// Asks for the project's allowance unless a fresh answer is here or one is on its way.
    pub(crate) fn load_limits(&mut self, project: ProjectId) {
        let now = self.sidebar.now();
        let fresh = self
            .composer
            .limits
            .get(&project)
            .is_some_and(|k| now - k.at < FRESH_FOR);
        let asking = self
            .composer
            .asked
            .values()
            .any(|a| *a == Asked::Limits(project.clone()));
        if !fresh && !asking {
            self.composer_ask(
                Command::UsageLimits {
                    project: project.clone(),
                },
                Asked::Limits(project),
            );
        }
    }

    pub(super) fn limits_arrived(&mut self, project: ProjectId, limits: Option<UsageLimits>) {
        let at = self.sidebar.now();
        self.composer.limits.insert(project, Known { limits, at });
    }

    /// A run that finished used some of the allowance: its project's is asked for again.
    pub(crate) fn limits_update(&mut self, update: &Update) {
        let Update::Stream {
            item:
                StreamItem::Event(EventRecord {
                    event: Event::RunFinished { thread, .. },
                    ..
                }),
            ..
        } = update
        else {
            return;
        };
        let project = self.store.shell.thread(thread).map(|t| t.project.clone());
        if let Some(project) = project {
            self.composer.limits.remove(&project);
            if self.current_project().as_ref() == Some(&project) {
                self.load_limits(project);
            }
        }
    }

    pub(crate) fn expects_limits(&self, request: &ftll_protocol::RequestId) -> bool {
        matches!(
            self.composer.asked.get(request),
            Some(Asked::Limits(project)) if self.current_project().as_ref() == Some(project)
        )
    }

    fn current_limits(&self) -> Option<&UsageLimits> {
        // Project meters belong to the machine login. A pin may use a different allowance.
        if self.current_thread()?.login.pin.is_some() {
            return None;
        }
        let project = self.current_project()?;
        self.composer.limits.get(&project)?.limits.as_ref()
    }

    /// Sets the selected thread, stopped on a used-up limit, to resume when it resets; again
    /// takes that back.
    pub fn toggle_resume_at_reset(&mut self) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        // The machine holds the time: set, or taken back.
        let set = self
            .store
            .shell
            .thread(&thread)
            .and_then(crate::sidebar::threads::resumes_at)
            .is_some();
        let resume = if set {
            None
        } else {
            let (Some(at), Some(after)) = (self.reset_at(), self.stopped_after(&thread)) else {
                return;
            };
            Some(ftll_protocol::ResumeAt { after, at })
        };
        self.send(Command::ThreadResumeAt { thread, resume });
    }

    /// When the used-up meter resets.
    pub(crate) fn reset_at(&self) -> Option<Millis> {
        let meter = self.current_limits()?.fullest()?;
        meter.limited.then_some(meter.resets_at).flatten()
    }

    /// The thread's finished-run count, when its last run stopped short.
    fn stopped_after(&self, thread: &ThreadId) -> Option<u64> {
        self.store
            .shell
            .thread(thread)
            .filter(|t| matches!(t.status, ThreadStatus::Failed | ThreadStatus::Interrupted))
            .map(|t| t.sidebar.finished)
    }
}

/// The composer's allowance line: the fullest meter once it's high, and when it resets once it's used
/// up, with the resume for a thread it stopped.
pub fn meter(s: &State, th: &Theme) -> Option<El> {
    let limits = s.current_limits()?;
    let meter = limits.fullest()?;
    if !meter.limited && meter.percent < SHOWN_FROM {
        return None;
    }
    let reset = s.reset_at();
    let words = match (reset, meter.limited) {
        (Some(at), true) => localized!(
            th,
            "{} limit reached, resets at {}",
            "Se alcanzó el límite de {}. Se restablece a las {}",
            meter.label,
            crate::sidebar::threads::clock(at)
        ),
        (None, true) => localized!(th, "{} limit reached", "Se alcanzó el límite de {}", meter.label),
        (_, false) => format!("{} {:.0}% used", meter.label, meter.percent),
    };
    let all: Vec<String> = limits
        .meters
        .iter()
        .map(|m| format!("{} {:.0}%", m.label, m.percent))
        .collect();
    let mut help = format!("{}: {}", limits.account, all.join(", "));
    if let Some(at) = reset {
        let when = crate::hub::automation::view::until(th, s.sidebar.now(), at);
        help.push_str(&localized!(th, " · Resets {when}", " · Se restablece {when}"));
    }
    let stopped = s.selected.as_ref().and_then(|t| s.stopped_after(t)).is_some();
    // Keep a single action when a gateway error is already in the transcript.
    if let Some(reset) = reset
        && stopped
        && !crate::thread::recovery::limit_card(s)
    {
        let armed = s
            .selected
            .as_ref()
            .and_then(|t| s.store.shell.thread(t))
            .and_then(crate::sidebar::threads::resumes_at);
        let (title, detail, button) = retry(
            th,
            armed.unwrap_or(reset),
            armed.is_some(),
            localized!(th, "{} limit reached", "Se alcanzó el límite de {}", meter.label),
        );
        return Some(
            super::status_strip(th, "usage-limit".into(), &title, &detail, armed.is_some(), button)
                .key("usage-limits")
                .help(help)
                .mb(11.),
        );
    }
    Some(
        row().key("usage-limits").w_full().pb(11.).child(
            text::clipped(th, words, text::ACTIVITY)
                .key("usage-limit")
                .color(if meter.limited { th.ink2 } else { th.ink3 })
                .help(help),
        ),
    )
}

/// Both the account meter and the last gateway failure schedule the same retry.
pub(crate) fn retry(th: &Theme, at: Millis, scheduled: bool, heading: String) -> (String, String, El) {
    let when = crate::sidebar::threads::clock(at);
    let (title, detail, action) = if scheduled {
        (
            localized!(th, "Resuming at {when}", "Se reanudará a las {when}"),
            localized!(
                th,
                "FTLL will retry when the allowance resets.",
                "FTLL lo reintentará cuando se restablezca el límite."
            ),
            localized!(th, "Cancel retry", "Cancelar reintento"),
        )
    } else {
        (
            heading,
            localized!(
                th,
                "The next allowance resets at {when}.",
                "El límite se restablece a las {when}."
            ),
            localized!(th, "Resume at {when}", "Reanudar a las {when}"),
        )
    };
    let button = theme::button(th, "resume-at-reset", &action, Tone::Secondary)
        .on_press(State::toggle_resume_at_reset);
    (title, detail, button)
}
