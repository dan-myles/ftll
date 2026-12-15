//! Settings › Swarms (H11): every project with its swarm, on or off. A swarm is started, opened
//! and stopped here as from its project's menu and ⌘K, and a project can turn off messages from
//! other projects' swarms. Each change is a `hub.*` command; the page shows what the commander
//! says back.

use crate::i18n::Translate;
use ftll_protocol::hub::{self, Settings};
use ftll_protocol::{Command, ProjectId};
use rune::{El, row};

use crate::app::State;
use crate::settings::view::{action_row, card};
use crate::theme::parts::Tone;
use crate::theme::{self, Theme, parts, space};

impl State {
    /// Lets other projects' swarms message `project`'s, or stops them.
    pub fn swarm_accepts_messages(&mut self, project: ProjectId, on: bool) {
        self.send(Command::Hub(hub::Command::Configure {
            project,
            settings: Settings {
                accept_messages: Some(on),
                ..Settings::default()
            },
        }));
    }
}

/// The page's cards: the swarms, then what other projects may do.
pub fn page(s: &State, th: &Theme) -> Vec<El> {
    let projects = &s.store.shell.projects;
    if projects.is_empty() {
        return vec![card(
            th,
            th.tr("Swarms"),
            vec![action_row(
                th,
                th.tr("No projects yet"),
                th.tr("Add a project folder, then start a swarm for it here or from its menu."),
                rune::el(),
            )],
        )];
    }
    let mut swarms = Vec::new();
    let mut messages = Vec::new();
    for project in projects {
        let id = project.id.clone();
        let hub = s.hub_of(&id);
        let on = hub.is_some_and(|h| h.enabled);
        let about = match hub {
            Some(hub) if hub.enabled => {
                let (_, word) = super::display(hub);
                let word = th.tr(word);
                let agents = hub.workers.len();
                let model = hub.model.clone().or_else(|| hub.settings.model.clone());
                let mut about = format!(
                    "{word} · {agents} {}",
                    th.tr(if agents == 1 { "agent" } else { "agents" })
                );
                if let Some(model) = model {
                    about.push_str(&format!(" · {model}"));
                }
                about
            }
            Some(_) => th
                .tr("Stopped. Its memory, Board and threads stay; starting it again picks them up.")
                .into(),
            None => th
                .tr("No swarm yet. An orchestrator plans toward the project's goal and launches agents.")
                .into(),
        };
        let (open, stop, start) = (id.clone(), id.clone(), id.clone());
        let control = if on {
            row()
                .gap(space::X2)
                .child(
                    theme::button(
                        th,
                        &format!("settings-swarm-open-{id}"),
                        th.tr("Open"),
                        Tone::Secondary,
                    )
                    .on_press(move |s: &mut State| {
                        s.close_settings();
                        s.open_hub(open.clone());
                    }),
                )
                .child(
                    theme::button(
                        th,
                        &format!("settings-swarm-stop-{id}"),
                        th.tr("Stop"),
                        Tone::Quiet,
                    )
                    .on_press(move |s: &mut State| s.stop_swarm(stop.clone())),
                )
        } else {
            row().child(
                theme::button(
                    th,
                    &format!("settings-swarm-start-{id}"),
                    th.tr("Start swarm"),
                    Tone::Secondary,
                )
                .on_press(move |s: &mut State| {
                    s.close_settings();
                    s.start_swarm(start.clone());
                }),
            )
        };
        swarms.push(action_row(th, &project.name, &about, control));
        if let Some(hub) = hub.filter(|h| h.enabled) {
            let accepts = hub.settings.accepts_messages();
            let toggle = id.clone();
            messages.push(action_row(
                th,
                &project.name,
                if accepts {
                    th.tr("Other projects' swarms may message it and set it up.")
                } else {
                    th.tr("Messages from other projects' swarms are refused.")
                },
                parts::switch(th, &format!("settings-swarm-messages-{id}"), accepts)
                    .label(localized!(
                        th,
                        "{}: take messages from other projects",
                        "{}: aceptar mensajes de otros proyectos",
                        project.name
                    ))
                    .on_press(move |s: &mut State| s.swarm_accepts_messages(toggle.clone(), !accepts)),
            ));
        }
    }
    let mut cards = vec![card(th, th.tr("Swarms"), swarms)];
    if !messages.is_empty() {
        cards.push(card(th, th.tr("Messages from other projects"), messages));
    }
    cards
}
