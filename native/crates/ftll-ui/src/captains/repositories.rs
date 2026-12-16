//! Repository access is a separate, explicit edit. Picking a target for a batch
//! never extends the swarm’s reach.
use ftll_client::Update;
use ftll_protocol::captain::{self, Captain, CaptainId};
use ftll_protocol::{Command, ProjectId, Reply, RequestId};
use rune::{El, ScrollSpec, col, row};

use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{
    self, Theme,
    parts::{self, Tone},
    space, text,
};

#[derive(Debug)]
pub(super) struct Edit {
    captain: CaptainId,
    revision: u64,
    projects: Vec<ProjectId>,
    sent: Option<RequestId>,
    error: Option<String>,
}

impl State {
    fn edit_repositories(&mut self) {
        self.hub.captains.repositories = self.open_captain_page().map(|c| Edit {
            captain: c.id.clone(),
            revision: c.repository_revision,
            projects: c.repositories.clone(),
            sent: None,
            error: None,
        });
    }

    fn toggle_repository(&mut self, project: &ProjectId) {
        if let Some(edit) = self.hub.captains.repositories.as_mut()
            && edit.sent.is_none()
        {
            if edit.projects.contains(project) {
                edit.projects.retain(|id| id != project);
            } else {
                edit.projects.push(project.clone());
            }
        }
    }

    fn save_repositories(&mut self) {
        let Some(edit) = &self.hub.captains.repositories else {
            return;
        };
        if edit.sent.is_some() || self.hub.captains.open.as_ref() != Some(&edit.captain) {
            return;
        }
        let command = Command::Captain(captain::Command::Repositories {
            captain: edit.captain.clone(),
            projects: edit.projects.clone(),
            expected_revision: edit.revision,
        });
        let request = self.send(command);
        if let Some(edit) = &mut self.hub.captains.repositories {
            edit.sent = request;
        }
    }

    pub(super) fn repositories_update(&mut self, update: &Update) {
        let Some(edit) = &mut self.hub.captains.repositories else {
            return;
        };
        match update {
            Update::Replied {
                request,
                reply: Reply::Accepted,
            } if edit.sent.as_ref() == Some(request) => self.hub.captains.repositories = None,
            Update::Failed { request, error, .. } if edit.sent.as_ref() == Some(request) => {
                edit.error = Some(error.message.clone());
                edit.sent = None;
            }
            _ => {}
        }
    }
}

pub(super) fn view(s: &State, th: &Theme, captain: &Captain) -> El {
    let pane = col()
        .key("swarm-repository-editor")
        .w_full()
        .px(space::X2)
        .gap(space::X2);
    let Some(edit) = s
        .hub
        .captains
        .repositories
        .as_ref()
        .filter(|e| e.captain == captain.id)
    else {
        let label = localized!(
            th,
            "Repos · {}",
            "Repositorios · {}",
            captain.repositories.len() + 1
        );
        return pane.child(row().child(
            theme::button(th, "swarm-repositories", &label, Tone::Quiet).on_press(State::edit_repositories),
        ));
    };
    let choices = s
        .store
        .shell
        .projects
        .iter()
        .filter(|p| {
            p.id != captain.project && !p.sidebar.scratch && !p.sidebar.archived && p.git != Some(false)
        })
        .map(|project| {
            let id = project.id.clone();
            let checked = edit.projects.contains(&id);
            parts::menu_row(th, &project.name, checked, false, None)
                .key(format!("swarm-attach-{id}"))
                .role("checkbox")
                .checked(checked)
                .on_press(move |s: &mut State| s.toggle_repository(&id))
        });
    let help = localized!(
        th,
        "Allow this swarm to run batches in these repos as well as its home repo. It receives the results.",
        "Permite que el enjambre ejecute lotes también en estos repositorios. Recibirá los resultados."
    );
    pane.child(text::para(th, help, text::UI).color(th.ink2))
        .child(
            col()
                .w_full()
                .max_h(180.)
                .scroll(ScrollSpec { stick_bottom: false })
                .children(choices),
        )
        .children(
            edit.error
                .as_ref()
                .map(|e| text::para(th, e.clone(), text::UI).color(th.fail)),
        )
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(space::X2)
                .child(
                    theme::button(th, "swarm-attach-cancel", th.tr("Cancel"), Tone::Quiet)
                        .on_press(|s: &mut State| s.hub.captains.repositories = None),
                )
                .child(
                    theme::button(th, "swarm-attach-save", th.tr("Save"), Tone::Primary)
                        .on_press(State::save_repositories),
                ),
        )
}
