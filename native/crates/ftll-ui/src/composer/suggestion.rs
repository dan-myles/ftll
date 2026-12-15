//! Opt-in predictions for the empty field. Nothing enters the draft until the user accepts.
//! A thread change, a keystroke or a new run drops the pending request along with its result.

use crate::i18n::Translate;
use ftll_client::{Topic, Update};
use ftll_protocol::{Command, Delivery, Event, Reply, RequestId, RunId, RunOutcome, RunStatus, StreamItem};
use rune::{Key, KeyEvent, Mods};

use crate::app::State;

#[derive(Default)]
pub(super) enum Suggestion {
    #[default]
    Off,
    Waiting {
        request: RequestId,
        run: RunId,
    },
    Ready {
        run: RunId,
        text: String,
    },
}

impl State {
    pub(crate) fn toggle_suggestions(&mut self) {
        let prefs = &mut self.composer.prefs;
        prefs.suggestions = !prefs.suggestions;
        self.composer.suggestion = Suggestion::Off;
        self.transcript.toast = Some(
            if prefs.suggestions {
                self.tr("Next prompt suggestions on. Each uses one model request.")
            } else {
                self.tr("Next prompt suggestions off")
            }
            .into(),
        );
        self.save_prefs();
    }

    fn can_suggest(&self, run: &RunId) -> bool {
        let c = &self.composer;
        c.prefs.suggestions
            && c.draft.text.is_empty()
            && c.editing.is_none()
            && c.contexts.is_empty()
            && c.attachments.is_empty()
            && !c.reading()
            && self.thread().is_some_and(|v| {
                v.queue.is_empty()
                    && v.undelivered.is_empty()
                    && v.thread.status == ftll_protocol::ThreadStatus::Idle
                    && v.runs
                        .last()
                        .is_some_and(|r| &r.id == run && r.status == RunStatus::Completed)
            })
    }

    pub(crate) fn expects_suggestion(&self, id: &RequestId) -> bool {
        matches!(&self.composer.suggestion, Suggestion::Waiting { request, run }
            if request == id && self.can_suggest(run))
    }

    pub(crate) fn suggestion_update(&mut self, update: &Update) -> Option<RunId> {
        if !self.composer.prefs.suggestions {
            return None;
        }
        match update {
            Update::Stream {
                topic: Topic::Thread(id),
                item,
            } if self.selected.as_ref() == Some(id) => match item {
                StreamItem::Event(record) if self.thread().is_some_and(|v| v.seq < record.seq) => {
                    match &record.event {
                        Event::RunFinished {
                            run,
                            outcome: RunOutcome::Completed,
                            ..
                        } => return Some(run.clone()),
                        Event::RunStarted { .. } => self.composer.suggestion = Suggestion::Off,
                        _ => {}
                    }
                }
                StreamItem::Thread(_) => self.composer.suggestion = Suggestion::Off,
                _ => {}
            },
            Update::Replied { request, .. } | Update::Failed { request, .. } => {
                if let Suggestion::Waiting {
                    request: pending,
                    run,
                } = &self.composer.suggestion
                    && pending == request
                {
                    self.composer.suggestion = match update {
                        Update::Replied {
                            reply: Reply::Suggestion { text: Some(text) },
                            ..
                        } if self.can_suggest(run) => Suggestion::Ready {
                            run: run.clone(),
                            text: text.clone(),
                        },
                        _ => Suggestion::Off,
                    };
                }
            }
            _ => {}
        }
        None
    }

    pub(crate) fn suggest_after(&mut self, run: RunId) {
        if !self.can_suggest(&run) {
            return;
        }
        let (Some(thread), Some(outbox)) = (self.selected.clone(), &self.outbox) else {
            return;
        };
        // Two windows watching this turn share the satellite's receipt and model call.
        let request = RequestId(format!("suggest-{run}"));
        outbox.resend(
            request.clone(),
            Command::ThreadSuggest {
                thread,
                run: run.clone(),
            },
            Delivery::Now,
        );
        self.composer.suggestion = Suggestion::Waiting { request, run };
    }

    pub(super) fn suggested_text(&self) -> Option<&str> {
        match &self.composer.suggestion {
            Suggestion::Ready { run, text } if self.can_suggest(run) => Some(text),
            _ => None,
        }
    }

    pub(super) fn use_suggestion(&mut self) -> bool {
        let Some(text) = self.suggested_text() else {
            return false;
        };
        self.composer.set_draft(text.to_owned());
        true
    }

    pub(super) fn suggestion_key(&mut self, key: &KeyEvent) -> bool {
        if key.mods != Mods::default() {
            return false;
        }
        if key.key == Key::Escape && !matches!(self.composer.suggestion, Suggestion::Off) {
            self.composer.suggestion = Suggestion::Off;
            return true;
        }
        if matches!(key.key, Key::Tab | Key::Right) {
            return self.use_suggestion();
        }
        self.composer.suggestion = Suggestion::Off;
        false
    }
}
