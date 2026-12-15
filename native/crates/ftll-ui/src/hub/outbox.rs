//! A swarm's Outbox, as the app words it: what a swarm sends you reads as coming from the swarm
//! ("ftll swarm asks"), never from a PM or a captain. Its notices are decided in the Inbox
//! (`crate::queue`).

use crate::i18n::Translate;
use ftll_protocol::ProjectId;

use crate::app::State;

/// A project's swarm by name: "ftll swarm".
pub fn swarm_name(s: &State, project: Option<&ProjectId>) -> String {
    let name = project.and_then(|p| {
        s.store
            .shell
            .projects
            .iter()
            .find(|known| &known.id == p)
            .map(|known| known.name.clone())
    });
    match name {
        Some(name) => localized!(s, "{name} swarm", "Enjambre de {name}"),
        None => "A swarm".to_owned(),
    }
}

/// The line above a swarm's question: "ftll swarm asks".
pub fn asks(s: &State, project: Option<&ProjectId>) -> String {
    localized!(s, "{} asks", "{} pregunta", swarm_name(s, project))
}
