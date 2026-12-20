//! The named swarms and the project swarms the user can open or start.
use crate::theme::font;
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::{Project, ThreadStatus, captain::Captain};
use rune::{El, ScrollSpec, col, row};

use crate::app::State;
use crate::hub::project_name;
use crate::i18n::Translate;
use crate::theme::{self, Theme, glass, motion, parts::Tone, text};

fn line(th: &Theme, name: &str, meta: String, action: El, height: f32) -> El {
    let p = palette(th);
    row()
        .w_full()
        .min_h(height)
        .gap(13.)
        .center_y()
        .border_sides(glass::TOP, p.border)
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(3.)
                .child(text::clipped(th, name, brand::geist(15., 500., 23.)).color(p.foreground))
                .child(
                    text::clipped(th, meta.clone(), font::UI)
                        .color(p.muted_foreground)
                        .help(meta),
                ),
        )
        .child(action)
}

fn named(s: &State, th: &Theme, captain: &Captain) -> El {
    let id = captain.id.clone();
    let repos = std::iter::once(&captain.project)
        .chain(&captain.repositories)
        .map(|p| project_name(s, p))
        .collect::<Vec<_>>()
        .join(", ");
    let stopped = captain.alert.as_ref().is_some_and(|a| a.kind.stops());
    let state = if stopped {
        th.tr("Paused").to_owned()
    } else {
        match captain.crew.len() {
            1 => localized!(th, "1 agent", "1 agente"),
            n => localized!(th, "{n} agents", "{n} agentes"),
        }
    };
    let action = theme::button(
        th,
        &format!("directory-named-{id}"),
        if stopped { th.tr("Resume") } else { th.tr("Open") },
        Tone::Secondary,
    )
    .on_press(move |s: &mut State| {
        if stopped {
            s.resume_captain(id.clone());
        }
        s.open_captain(id.clone());
    });
    motion::unfold_late(
        line(th, &captain.name, format!("{state} · {repos}"), action, 88.)
            .key(format!("directory-row-named-{}", captain.id)),
    )
}

fn project(s: &State, th: &Theme, repo: &Project) -> El {
    let id = repo.id.clone();
    let hub = s.hub_of(&id).filter(|h| h.enabled);
    let active = hub.map_or(0, |h| {
        h.workers
            .iter()
            .filter(|w| w.status == ThreadStatus::Running)
            .count()
    });
    let detail = match hub {
        Some(h) if h.paused || h.alert.as_ref().is_some_and(|a| a.kind.stops()) => th.tr("Paused").to_owned(),
        _ => match active {
            0 => localized!(th, "No running threads", "No hay hilos en ejecución"),
            1 => localized!(th, "1 active agent", "1 agente activo"),
            n => localized!(th, "{n} active agents", "{n} agentes activos"),
        },
    };
    let action = theme::button(
        th,
        &format!("directory-project-{id}"),
        if hub.is_some() {
            th.tr("Open")
        } else {
            th.tr("Start")
        },
        Tone::Secondary,
    )
    .on_press(move |s: &mut State| {
        if s.hub_of(&id).is_some_and(|h| h.enabled) {
            s.open_hub(id.clone());
            s.show_project_overview();
        } else {
            s.start_swarm(id.clone());
        }
    });
    motion::unfold_late(
        line(th, &repo.name, detail, action, 68.).key(format!("directory-row-project-{}", repo.id)),
    )
}

pub(crate) fn view(s: &State, th: &Theme) -> El {
    let p = palette(th);
    let head = row()
        .w_full()
        .center_y()
        .gap(12.)
        .flex_wrap()
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .shrink()
                .gap(6.)
                .child(text::para(th, th.tr("Named swarms"), brand::PAGE_TITLE).color(p.foreground))
                .child(
                    text::para(
                        th,
                        localized!(th, "Across your projects", "En tus proyectos"),
                        brand::geist(15., 400., 23.),
                    )
                    .color(p.muted_foreground),
                ),
        )
        .child(
            theme::button(th, "directory-back", th.tr("All swarms"), Tone::Quiet)
                .on_press(State::open_swarms),
        )
        .child(
            theme::button(th, "directory-new", th.tr("New swarm"), Tone::Primary)
                .on_press(State::new_named_across_projects),
        );
    let named_rows = s
        .store
        .hubs
        .captains
        .iter()
        .filter(|c| !c.archived)
        .map(|c| named(s, th, c));
    let projects = s
        .store
        .shell
        .projects
        .iter()
        .filter(|p| !p.sidebar.scratch && !p.sidebar.archived)
        .map(|p| project(s, th, p));
    let content = col()
        .w_full()
        .max_w(1016.)
        .px(38.)
        .py(30.)
        .gap(21.)
        .child(head)
        .child(col().w_full().children(named_rows))
        .child(
            col()
                .w_full()
                .gap(13.)
                .child(text::line(th, th.tr("Project swarms"), brand::SECTION).color(p.foreground))
                .child(col().w_full().children(projects)),
        );
    col()
        .key("named-directory")
        .role("main")
        .label(th.tr("Named swarms"))
        .w_full()
        .grow(1.)
        .h(0.)
        .shrink()
        .fill(p.background)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(row().w_full().justify_center().child(motion::page(th, content)))
}
