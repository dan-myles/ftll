//! Usage limits (U6): the account's allowance where the project runs, when its agent harness
//! reports one (OpenCode 2.4.6: its own Console's meters and budgets). The toolbar shows the
//! fullest meter, above the field, once it passes [`SHOWN_FROM`]; used up, it says when it resets, and a thread
//! whose run failed on it can be set to resume then. The resume waits in the app, so it goes only
//! while FTLL is open, and the toolbar says so.

use ftll_client::Update;
use ftll_protocol::composer::UsageLimits;
use ftll_protocol::{Command, Event, EventRecord, Millis, ProjectId, StreamItem, ThreadId, ThreadStatus};
use rune::{El, row};

use super::Asked;
use crate::app::State;
use crate::theme::{Theme, text};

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

/// A stopped thread set to resume when the limit resets.
#[derive(Debug, Clone, PartialEq)]
pub struct ResumeAt {
    pub thread: ThreadId,
    /// Its finished-run count when the user chose, as `thread.resume` takes it.
    pub after: u64,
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

    fn current_limits(&self) -> Option<&UsageLimits> {
        let project = self.current_project()?;
        self.composer.limits.get(&project)?.limits.as_ref()
    }

    /// Sets the selected thread, stopped on a used-up limit, to resume when it resets; again
    /// takes that back.
    pub fn toggle_resume_at_reset(&mut self) {
        if self.composer.resume_at.take().is_some() {
            return;
        }
        let Some(thread) = self.selected.clone() else {
            return;
        };
        let (Some(at), Some(after)) = (self.reset_at(), self.stopped_after(&thread)) else {
            return;
        };
        self.composer.resume_at = Some(ResumeAt { thread, after, at });
    }

    /// When the used-up meter resets.
    fn reset_at(&self) -> Option<Millis> {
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

    /// From the app's poll: resumes the thread once its limit has reset. The machine refuses a
    /// resume of a run that isn't the one that stopped, so a thread the user went on with
    /// meanwhile is left alone.
    pub(crate) fn poll_resume(&mut self) -> bool {
        let due = self
            .composer
            .resume_at
            .as_ref()
            .is_some_and(|r| self.sidebar.now() >= r.at);
        if !due {
            return false;
        }
        let Some(resume) = self.composer.resume_at.take() else {
            return false;
        };
        self.send(Command::ThreadResume {
            thread: resume.thread,
            after: resume.after,
        });
        true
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
    let now = s.sidebar.now();
    let resets = meter
        .resets_at
        .map(|at| crate::hub::automation::view::until(now, at));
    let words = match (&resets, meter.limited) {
        (Some(when), true) => format!("{} limit reached, resets {when}", meter.label),
        (None, true) => format!("{} limit reached", meter.label),
        (_, false) => format!("{} {:.0}% used", meter.label, meter.percent),
    };
    let all: Vec<String> = limits
        .meters
        .iter()
        .map(|m| format!("{} {:.0}%", m.label, m.percent))
        .collect();
    let mut out = row()
        .key("usage-limits")
        .w_full()
        .px(crate::theme::space::X4)
        .pt(crate::theme::space::X3)
        .gap(crate::theme::space::X2)
        .center_y()
        .child(
            text::line(th, words, text::FIGURE)
                .key("usage-limit")
                .color(if meter.limited { th.fail } else { th.ink3 })
                .help(format!("{}: {}", limits.account, all.join(", "))),
        );
    let stopped = s.selected.as_ref().and_then(|t| s.stopped_after(t)).is_some();
    if meter.limited && meter.resets_at.is_some() && stopped {
        let armed = s
            .composer
            .resume_at
            .as_ref()
            .is_some_and(|r| s.selected.as_ref() == Some(&r.thread));
        let label = if armed {
            "Resumes then, while FTLL is open"
        } else {
            "Resume when it resets"
        };
        out = out.child(
            super::chip(th, "resume-at-reset", label).on_press(|s: &mut State| s.toggle_resume_at_reset()),
        );
    }
    Some(out)
}
