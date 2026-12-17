use std::collections::{HashMap, HashSet};

use ftll_design::theme::brand::{self, geist, palette};
use ftll_protocol::{Project, Shelf};
use rune::{El, Key, PointerPress, ScrollSpec, Tx, col, el, row, text_input};

use super::{Branch, Index, Location, locations};
use crate::State;
use crate::i18n::Translate;
use crate::sidebar::{MenuState, Target, threads};
use crate::theme::{self, Theme, glass, icon, motion, parts::Tone, text};
use crate::widgets::MenuAt;

fn machine(s: &State, th: &Theme, location: &Location) -> String {
    location.machine.as_ref().map_or_else(
        || th.tr("This machine").into(),
        |id| crate::machines::name_of(s, id),
    )
}

fn field(s: &State, th: &Theme, page: &Index) -> El {
    let label = localized!(th, "Find a project", "Buscar un proyecto");
    let input = text_input(&page.query, th.text(crate::search::view::QUERY))
        .key("projects-query")
        .label(label.clone())
        .placeholder(label, th.ink2)
        .color(th.ink)
        .single_line()
        .on_edit(|s: &mut State| match &mut s.organize.index {
            Some(index) => &mut index.query,
            None => &mut s.git.scratch,
        })
        .on_input_key(|s: &mut State, key, _| {
            if key.key != Key::Escape {
                return false;
            }
            if let Some(page) = &mut s.organize.index
                && !page.query.text.is_empty()
            {
                page.query = Default::default();
                page.query.focused = true;
            } else {
                s.organize.index = None;
            }
            true
        });
    crate::search::view::field(th, input, None, s.keys.label("thread.find").as_deref())
}

fn heading(th: &Theme, repos: usize, machines: usize, narrow: bool) -> El {
    let repos = if repos == 1 {
        localized!(th, "1 repo", "1 repositorio")
    } else {
        localized!(th, "{repos} repos", "{repos} repositorios")
    };
    let subtitle = if machines == 1 {
        localized!(th, "{repos} on 1 machine", "{repos} en 1 máquina")
    } else {
        localized!(
            th,
            "{repos} on {machines} machines",
            "{repos} en {machines} máquinas"
        )
    };
    let title = col()
        .gap(6.)
        .min_w(0.)
        .shrink()
        .child(text::line(th, th.tr("Projects"), brand::PAGE_TITLE).color(th.ink))
        .child(text::line(th, subtitle, geist(15., 400., 23.)).color(th.ink2));
    let actions = row()
        .center_y()
        .gap(10.)
        .wrap()
        .child(
            theme::button(th, "projects-new", th.tr("New project"), Tone::Secondary)
                .on_press(State::open_new_project),
        )
        .child(
            theme::button(th, "projects-add", th.tr("Add a repo"), Tone::Primary).on_press(State::open_clone),
        );
    if narrow {
        col().w_full().gap(12.).child(title).child(actions)
    } else {
        row()
            .w_full()
            .center_y()
            .gap(12.)
            .child(title)
            .child(el().grow(1.))
            .child(actions)
    }
}

fn columns(th: &Theme) -> El {
    let label = |words: String| text::clipped(th, words, geist(13., 400., 20.)).color(th.ink2);
    row()
        .w_full()
        .h(42.)
        .gap(15.)
        .center_y()
        .child(label(th.tr("Project").into()).grow(1.).w(0.))
        .child(label(th.tr("Machine").into()).w(132.))
        .child(label(th.tr("Branch").into()).w(175.))
        .child(label(th.tr("Threads").into()).w(80.))
        .child(label(localized!(th, "Last active", "Última actividad")).w(92.))
}

struct Entry<'a> {
    project: &'a Project,
    location: Location,
    machine: String,
    branch: String,
    count: usize,
    active: String,
}

fn project_row(th: &Theme, entry: Entry<'_>, narrow: bool) -> El {
    let Entry {
        project,
        location,
        machine,
        branch,
        count,
        active,
    } = entry;
    let id = project.id.clone();
    let menu = id.clone();
    let key = format!(
        "project-row-{id}-{}",
        location.machine.as_ref().map_or("local", |m| m.as_str())
    );
    let line = |value: &str| text::clipped(th, value, geist(14., 400., 22.)).color(th.ink);
    let base = motion::hover(
        row()
            .key(key)
            .role("button")
            .label(format!("{}, {machine}, {branch}", project.name))
            .help(location.path)
            .hit()
            .focusable(true)
            .center_y()
            .w_full()
            .gap(15.)
            .border_sides(glass::TOP, palette(th).border)
            .on_press(move |s: &mut State| s.project_details(id.clone()))
            .on_secondary_press(move |s: &mut State, at: PointerPress, _: &mut Tx| {
                s.sidebar.menu = Some(MenuState::new(
                    Target::Project(menu.clone()),
                    MenuAt::Point(at.x, at.y),
                ));
            }),
        th.hover,
    );
    if narrow {
        let detail = localized!(
            th,
            "{machine} · {branch} · {count} threads · {active}",
            "{machine} · {branch} · {count} hilos · {active}"
        );
        return base.py(10.).child(
            col().gap(3.).w_full().child(line(&project.name).w_full()).child(
                text::para(th, detail, geist(13., 400., 20.))
                    .wrap_anywhere()
                    .w_full()
                    .color(th.ink2),
            ),
        );
    }
    base.h(59.)
        .child(line(&project.name).grow(1.).w(0.))
        .child(line(&machine).w(132.))
        .child(
            row()
                .w(175.)
                .gap(8.)
                .center_y()
                .child(rune::icon(&icon::GIT_BRANCH, 16.).color(th.ink2))
                .child(text::clipped(th, branch, brand::CODE).shrink().color(th.ink)),
        )
        .child(line(&count.to_string()).w(80.))
        .child(line(&active).w(92.))
}

fn archived(s: &State, th: &Theme, project: &Project) -> El {
    let id = project.id.clone();
    let hosts = locations(project)
        .map(|l| machine(s, th, &l))
        .collect::<Vec<_>>()
        .join(", ");
    let detail = if let Some(at) = project.sidebar.archived_at {
        let date = crate::sidebar::archive_date(s, at);
        localized!(th, "{hosts} · Archived {date}", "{hosts} · Archivado el {date}")
    } else {
        format!("{hosts} · {}", th.tr("Archived"))
    };
    row()
        .w_full()
        .min_h(68.)
        .gap(13.)
        .center_y()
        .border_sides(glass::TOP, palette(th).border)
        .child(rune::icon(&icon::FOLDER, 16.).color(th.ink2))
        .child(
            col()
                .min_w(0.)
                .grow(1.)
                .shrink()
                .gap(3.)
                .child(
                    text::clipped(th, &project.name, geist(15., 500., 23.))
                        .w_full()
                        .color(th.ink),
                )
                .child(
                    text::para(th, detail, geist(13., 400., 20.))
                        .w_full()
                        .wrap_anywhere()
                        .color(th.ink2),
                ),
        )
        .child(
            theme::button(
                th,
                &format!("projects-restore-{id}"),
                th.tr("Restore"),
                Tone::Secondary,
            )
            .on_press(move |s: &mut State| s.archive_project(id.clone(), false)),
        )
}

pub(crate) fn view(s: &State, th: &Theme, page: &Index, width: f32) -> El {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (
        s.store.shell.seq,
        page.revision,
        &page.query,
        s.keys.keymap.generation,
        theme::key(th),
        width.to_bits(),
        s.sidebar.now() / 60_000,
    )
        .hash(&mut h);
    if let Some(fleet) = &s.store.fleet {
        for machine in &fleet.machines {
            (&machine.machine.id, machine.machine.display_name()).hash(&mut h);
        }
    }
    rune::memo("projects-index", h.finish(), || build(s, th, page, width))
}

fn build(s: &State, th: &Theme, page: &Index, width: f32) -> El {
    let shell = &s.store.shell;
    let mut counts = HashMap::new();
    for thread in &shell.threads {
        if thread.sidebar.shelf == Shelf::Archived {
            continue;
        }
        let (count, last) = counts
            .entry((&thread.project, thread.machine.as_ref()))
            .or_insert((0, 0));
        *count += 1;
        *last = (*last).max(thread.updated_at);
    }
    let query = page.query.text.trim().to_lowercase();
    let matches = |text: &str| query.is_empty() || text.to_lowercase().contains(&query);
    let mut hosts = HashSet::new();
    let mut rows = Vec::new();
    let mut archived_projects = Vec::new();
    let mut repos = 0;
    let now = s.sidebar.now();
    for project in shell.projects.iter().filter(|p| !p.sidebar.scratch) {
        if project.sidebar.archived {
            if matches(&project.name) || locations(project).any(|loc| matches(&machine(s, th, &loc))) {
                archived_projects.push(project);
            }
            continue;
        }
        repos += 1;
        for location in locations(project) {
            hosts.insert(location.machine.clone());
            let machine = machine(s, th, &location);
            let branch = match page.branches.get(&location) {
                Some(Branch::Named(name)) => name.clone(),
                Some(Branch::Detached) => localized!(th, "Detached HEAD", "HEAD separado"),
                Some(Branch::Unavailable) => localized!(th, "Unavailable", "No disponible"),
                None => th.tr("Loading…").to_owned(),
            };
            if !matches(&project.name) && !matches(&machine) && !matches(&branch) {
                continue;
            }
            let (count, last) = counts
                .get(&(&project.id, location.machine.as_ref()))
                .copied()
                .unwrap_or_default();
            let active = if last == 0 {
                localized!(th, "No activity", "Sin actividad")
            } else if now.saturating_sub(last) < 60_000 {
                localized!(th, "Now", "Ahora")
            } else {
                threads::ago(th.language, now, last)
            };
            rows.push(Entry {
                project,
                location,
                machine,
                branch,
                count,
                active,
            });
        }
    }
    let width = (width - 48.).clamp(0., 836.);
    let narrow = width < 700. * th.text_scale;
    let mut body = col()
        .key("projects-body")
        .w(width)
        .self_center()
        .pt(50.)
        .pb(40.)
        .gap(27.)
        .child(heading(th, repos, hosts.len(), narrow))
        .child(field(s, th, page));
    if !rows.is_empty() {
        body = body.child(
            col()
                .w_full()
                .children((!narrow).then(|| columns(th)))
                .children(rows.into_iter().map(|row| project_row(th, row, narrow))),
        );
    } else if archived_projects.is_empty() {
        body = body.child(
            text::para(
                th,
                localized!(th, "No projects found.", "No se encontraron proyectos."),
                brand::BODY,
            )
            .key("projects-empty")
            .color(th.ink2),
        );
    }
    if !archived_projects.is_empty() {
        archived_projects.sort_by_key(|p| std::cmp::Reverse(p.sidebar.archived_at));
        body = body.child(
            col()
                .w_full()
                .gap(13.)
                .child(
                    text::line(
                        th,
                        localized!(th, "Recently archived", "Archivados recientemente"),
                        brand::SECTION,
                    )
                    .color(th.ink),
                )
                .child(
                    col()
                        .w_full()
                        .children(archived_projects.into_iter().map(|p| archived(s, th, p))),
                ),
        );
    }
    col()
        .role("main")
        .label(th.tr("Projects"))
        .w_full()
        .grow(1.)
        .shrink()
        .h(0.)
        .fill(palette(th).background)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(body)
}
