//! Settings › Swarms (H11): every project with its swarm, on or off. A swarm is started, opened
//! and stopped here as from its project's menu and ⌘K, and a project can turn off messages from
//! other projects' swarms. Each change is a `hub.*` command; the page shows what the commander
//! says back.

use crate::i18n::Translate;
use crate::theme::font;
use ftll_design::theme::brand;
use ftll_protocol::hub::{self, Settings};
use ftll_protocol::{Command, ProjectId};
use rune::{El, col, row};

use crate::app::State;
use crate::settings::view::preference;
use crate::theme::parts::Tone;
use crate::theme::{self, Status, Theme, glass, parts, text};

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

/// One row per project. Configuring a stopped swarm preserves its settings for the next start.
pub fn page(s: &State, th: &Theme) -> Vec<El> {
    let projects = &s.store.shell.projects;
    let title = |title: &str| text::line(th, title, font::UI).color(th.ink2);
    let mut swarms = col().w_full().child(
        row()
            .w_full()
            .center_y()
            .gap(15.)
            .h(42.)
            .child(title(th.tr("Project")).grow(1.).min_w(136.).w(0.))
            .child(title(th.tr("Running")).w(120.))
            .child(title(&localized!(th, "Allow messages", "Permitir mensajes")).w(167.))
            .child(row().w(152.)),
    );

    for project in projects {
        let id = project.id.clone();
        let hub = s.hub_of(&id);
        let on = hub.is_some_and(|h| h.enabled);
        let (lamp, activity) = match hub.filter(|h| h.enabled) {
            Some(h) => {
                let (status, word) = super::display(h);
                let n = h
                    .workers
                    .iter()
                    .filter(|worker| worker.status == ftll_protocol::ThreadStatus::Running)
                    .count();
                let lamp = match status {
                    Status::Waiting => parts::Lamp::Signal,
                    Status::Running => parts::Lamp::Live,
                    _ if n > 0 && !h.paused => parts::Lamp::Live,
                    _ => parts::Lamp::Offline,
                };
                let agents = format!("{n} {}", if n == 1 { th.tr("agent") } else { th.tr("agents") });
                let activity = if n == 0 {
                    th.tr(word).to_owned()
                } else if status == Status::Waiting || h.paused {
                    format!("{agents}\n{}", th.tr(word))
                } else {
                    agents
                };
                (lamp, activity)
            }
            None => (parts::Lamp::Offline, th.tr("Idle").to_owned()),
        };
        let (open, stop, start) = (id.clone(), id.clone(), id.clone());
        let control = if on {
            row()
                .gap(10.)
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
                        Tone::Secondary,
                    )
                    .on_press(move |s: &mut State| s.stop_swarm(stop.clone())),
                )
        } else {
            row().child(
                theme::button(
                    th,
                    &format!("settings-swarm-start-{id}"),
                    th.tr("Start"),
                    Tone::Secondary,
                )
                .on_press(move |s: &mut State| {
                    s.close_settings();
                    s.start_swarm(start.clone());
                }),
            )
        };
        let accepts = hub.is_some_and(|h| h.settings.accepts_messages());
        let toggle = id.clone();
        let messages = parts::switch(th, &format!("settings-swarm-messages-{id}"), accepts)
            .label(localized!(
                th,
                "Allow messages to {} from other projects",
                "Permitir mensajes de otros proyectos a {}",
                project.name
            ))
            .help(if hub.is_some() {
                th.tr("Other projects' swarms may message it and set it up.")
            } else {
                th.tr("Start a swarm first.")
            })
            .disabled(hub.is_none())
            .on_press(move |s: &mut State| s.swarm_accepts_messages(toggle.clone(), !accepts));
        let mut name = text::clipped(th, &project.name, brand::geist(14., 400., 22.))
            .color(th.ink)
            .grow(1.)
            .min_w(136.)
            .w(0.);
        if let Some(model) = hub.and_then(|h| h.model.as_ref().or(h.settings.model.as_ref())) {
            name = name.help(format!("{} · {model}", project.name));
        }
        swarms = swarms.child(
            row()
                .key(format!("settings-swarm-{id}"))
                .w_full()
                .min_h(76.)
                .gap(15.)
                .center_y()
                .border_sides(glass::TOP, th.line)
                .child(name)
                .child(
                    row()
                        .w(120.)
                        .gap(8.)
                        .center_y()
                        .child(parts::lamp(th, lamp, 7.))
                        .child(
                            text::para(th, activity, brand::geist(14., 400., 22.))
                                .color(th.ink2)
                                .shrink(),
                        ),
                )
                .child(row().w(167.).child(messages))
                .child(control.w(152.).flex_wrap().justify_end()),
        );
    }
    let count = s
        .store
        .automations
        .automations
        .iter()
        .filter(|a| {
            !a.paused
                && a.next_at.is_some()
                && matches!(a.trigger, ftll_protocol::automation::Trigger::Schedule { .. })
        })
        .count();
    let schedule = if count == 0 {
        localized!(
            th,
            "None scheduled across the fleet.",
            "No hay automatizaciones programadas en la flota."
        )
    } else {
        localized!(
            th,
            "{count} scheduled across the fleet.",
            "{count} programadas en la flota."
        )
    };
    let automations = preference(
        th,
        th.tr("Automations"),
        &schedule,
        theme::button(th, "settings-automations", th.tr("Manage"), Tone::Secondary).on_press(
            |s: &mut State| {
                s.close_settings();
                s.open_automations(None);
            },
        ),
    );
    let table = if projects.is_empty() {
        preference(
            th,
            th.tr("No projects yet"),
            th.tr("Add a repo, then start a swarm for it here or from its menu."),
            rune::el(),
        )
    } else {
        col().w_full().scroll_x().child(swarms)
    };
    vec![table, automations]
}
