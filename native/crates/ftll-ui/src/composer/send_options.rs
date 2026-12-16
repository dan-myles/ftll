//! Move after acceptance, so a rejected draft stays editable. Comparisons use the commander's
//! existing batch scheduler and one worktree per model.

use super::Asked;
use crate::app::State;
use crate::i18n::Translate;
use ftll_protocol::{Command, ProjectId, RequestId, ThreadId, swarm};

#[derive(Debug, Clone, PartialEq)]
pub(super) enum After {
    New(ProjectId),
    Next(ThreadId),
}

impl State {
    pub(super) fn plain_draft(&self) -> bool {
        let c = &self.composer;
        c.attachments.is_empty()
            && c.contexts.is_empty()
            && c.mentions.is_empty()
            && !c.reading()
            && c.editing.is_none()
            && self
                .selected
                .as_ref()
                .is_some_and(|id| self.scripts.review.of(id).is_empty())
    }

    pub(super) fn untouched_after_send(&self) -> bool {
        self.plain_draft() && self.composer.draft.text.is_empty()
    }

    /// Opening a thread resets the field. Leave the new thread in the sidebar if the
    /// user switched threads or started another draft while creation was in flight.
    pub(crate) fn can_open_created_thread(&mut self, request: &RequestId) -> bool {
        match self.composer.opening_after_send.take() {
            Some((id, generation)) if id == *request => {
                self.composer.generation == generation && self.untouched_after_send()
            }
            _ => true,
        }
    }

    pub(super) fn send_and_move(&mut self, fresh: bool) {
        let Some(view) = self.thread() else { return };
        if self.running() || self.composer.editing.is_some() {
            self.notice = Some(
                self.tr("Wait for the current turn or finish editing first.")
                    .into(),
            );
            return;
        }
        let next = if fresh || view.items.is_empty() {
            None
        } else {
            crate::sidebar::list::index(self)
                .step(self.selected.as_ref(), 1)
                .filter(|id| Some(id) != self.selected.as_ref())
        };
        let after = next
            .map(After::Next)
            .unwrap_or_else(|| After::New(view.thread.project.clone()));
        self.submit_then(
            false,
            crate::machines::thread::selected_offline(self),
            Some(after),
        );
    }

    // The draft stays visible while the commander accepts a launch. A second
    // Return in that interval must not also send the comparison as a chat message.
    pub(super) fn comparing_draft(&self) -> bool {
        let c = &self.composer;
        c.asked.values().any(|asked| {
            matches!(asked, Asked::Compare(_, id, generation, text)
                if self.selected.as_ref() == Some(id) && c.generation == *generation && c.draft.text == *text)
        })
    }

    fn comparison_ready(&mut self) -> bool {
        let text = self.composer.draft.text.trim();
        if !self.plain_draft()
            || text.is_empty()
            || super::popovers::parse_slash(text, self.composer_commands()).is_some()
            || !super::popovers::named_skills(text, self.composer_commands()).is_empty()
        {
            self.notice = Some(
                self.tr("Write a text-only prompt to compare models in separate worktrees.")
                    .into(),
            );
            return false;
        }
        if self.composer.draft.text.len() > swarm::MAX_INPUT {
            self.notice = Some(localized!(
                self,
                "A comparison prompt can contain up to {} bytes.",
                "El mensaje de comparación admite hasta {} bytes.",
                swarm::MAX_INPUT
            ));
            return false;
        }
        true
    }

    pub(super) fn open_comparison(&mut self) {
        if self.comparing_draft() {
            return;
        }
        let Some(project) = self.current_project() else {
            return;
        };
        if !self.hub_of(&project).is_some_and(|hub| hub.enabled) {
            self.notice = Some(
                self.tr("Start this project's swarm before comparing models.")
                    .into(),
            );
            return;
        }
        if !self.comparison_ready() {
            return;
        }
        self.open_model_picker();
        self.composer.compare = Some(Vec::new());
    }

    pub(super) fn toggle_comparison_model(&mut self, id: String) {
        let Some(ids) = &mut self.composer.compare else {
            return;
        };
        if let Some(at) = ids.iter().position(|selected| selected == &id) {
            ids.remove(at);
        } else if ids.len() < swarm::MAX_MODELS {
            ids.push(id);
        } else {
            self.notice = Some(localized!(
                self,
                "Choose up to {} models.",
                "Elige hasta {} modelos.",
                swarm::MAX_MODELS
            ));
        }
    }

    pub(super) fn send_comparison(&mut self) {
        let (Some(thread), Some(project), Some(models)) = (
            self.selected.clone(),
            self.current_project(),
            self.composer.compare.clone(),
        ) else {
            return;
        };
        if models.len() < 2 || self.comparing_draft() || !self.comparison_ready() {
            return;
        }
        let text = self.composer.draft.text.clone();
        let batch = swarm::BatchId(ftll_client::new_request_id().0);
        // A literal input avoids interpreting {key} and {input} in a user's prompt as template fields.
        let launch = swarm::Launch {
            batch: batch.clone(),
            project,
            owner: swarm::Owner::Project,
            title: text
                .trim()
                .chars()
                .take(swarm::MAX_TITLE)
                .map(|c| if c.is_whitespace() { ' ' } else { c })
                .collect(),
            brief: "{input}".into(),
            items: vec![swarm::ItemSpec {
                project: None,
                key: "Compare".into(),
                input: Some(text.clone()),
                brief: None,
            }],
            max_parallel: models.len() as u32,
            models,
            placement: swarm::Placement::Any,
            retry: swarm::Retry {
                attempts: 1,
                ..Default::default()
            },
            collect: swarm::Collect::Report,
            stages: Vec::new(),
            worktree: true,
        };
        if let Err(reason) = launch.planned() {
            self.notice = Some(reason);
            return;
        }
        if let Some(request) = self.send(Command::Swarm(swarm::Command::Launch(Box::new(launch)))) {
            self.composer.asked.insert(
                request,
                Asked::Compare(batch, thread, self.composer.generation, text),
            );
            self.composer.picker = None;
            self.composer.compare = None;
        }
    }
}
