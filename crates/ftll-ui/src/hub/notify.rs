//! A swarm that comes to wait on you notifies, as a thread waiting on an approval does
//! (`crate::notify`): once, when it turns amber ([`super::display`]: paused, stopped, or an agent
//! asking), never on first sight, never while you're looking at its page with the window in
//! front. Clicking it opens the swarm's page. When it stops waiting, its notification goes.

use crate::i18n::Translate;
use ftll_protocol::{ProjectId, ThreadId};

use crate::app::State;
use crate::notify::{Kind, Note};
use crate::theme::Status;

const PREFIX: &str = "swarm-";

/// The id a swarm's notification posts under.
pub fn note_id(project: &ProjectId) -> String {
    format!("{PREFIX}{project}")
}

/// The project a notification's id names, when it is a swarm's.
pub fn project_of(id: &str) -> Option<ProjectId> {
    id.strip_prefix(PREFIX).map(ProjectId::from)
}

impl State {
    /// After the store took a new set of hubs: posts what came to wait on you, withdraws what
    /// stopped, and sets the badge.
    pub(crate) fn notify_swarms(&mut self) {
        let looking_at = self
            .hub
            .open
            .clone()
            .filter(|_| !self.notify.background && !self.machines.open);
        let mut posts = Vec::new();
        let mut withdrawals = Vec::new();
        let mut present = std::collections::HashSet::new();
        for hub in self.store.hubs.hubs.iter().filter(|hub| hub.enabled) {
            present.insert(hub.project.clone());
            let (status, word) = super::display(hub);
            let word = self.tr(word);
            let waits = status == Status::Waiting;
            match self.hub.seen.insert(hub.project.clone(), waits) {
                Some(false) if waits && looking_at.as_ref() != Some(&hub.project) => {
                    let name = self
                        .store
                        .shell
                        .projects
                        .iter()
                        .find(|p| p.id == hub.project)
                        .map_or_else(|| hub.project.to_string(), |p| p.name.clone());
                    posts.push(Note {
                        id: note_id(&hub.project),
                        thread: hub.pm.clone().unwrap_or_else(|| ThreadId(String::new())),
                        kind: Kind::Swarm,
                        title: localized!(self, "{name} swarm", "Enjambre de {name}"),
                        body: word.to_owned(),
                    });
                }
                Some(true) if !waits => withdrawals.push(note_id(&hub.project)),
                _ => {}
            }
        }
        self.hub.seen.retain(|project, _| present.contains(project));
        // Outbox and the decision queue: with a commander's queue, a swarm's stop and its
        // questions notify from the queue.
        if self.store.queue.is_some() {
            posts.clear();
        }
        if let Some(sink) = &self.notify.sink {
            for note in &posts {
                sink.post(note);
            }
            for id in &withdrawals {
                sink.withdraw(id);
            }
        }
        self.sync_badge();
    }
}
