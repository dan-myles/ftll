use super::{PAGE, Projects};
use crate::State;
use crate::i18n::Translate;
use crate::theme::{self, Theme, glass, icon, motion, parts::Tone, text};
use ftll_design::theme::brand;
use ftll_protocol::Project;
use rune::{El, col, el, row, text_input};

fn counts(s: &State, page: &Projects) -> String {
    let repos = match page.count {
        1 => localized!(s, "1 repo", "1 repositorio"),
        n => localized!(s, "{n} repos", "{n} repositorios"),
    };
    match page.machines {
        0 => repos,
        1 => localized!(s, "{repos} on 1 machine", "{repos} en 1 equipo"),
        n => localized!(s, "{repos} on {n} machines", "{repos} en {n} equipos"),
    }
}

fn machine(s: &State, p: &Project) -> String {
    match p.checkouts.as_slice() {
        [] => localized!(s, "This machine", "Este equipo"),
        [one] => crate::machines::name_of(s, &one.machine),
        all => localized!(s, "{} machines", "{} equipos", all.len()),
    }
}

fn search(th: &Theme, page: &Projects) -> El {
    let p = brand::palette(th);
    let label = th.tr("Find a project");
    row()
        .w_full()
        .h(46.)
        .center_y()
        .gap(12.)
        .px(14.)
        .radius(brand::RADIUS_INPUT)
        .fill(p.well)
        .border(1., p.input)
        .child(icon::small(&icon::SEARCH, p.muted_foreground))
        .child(
            text_input(&page.search, th.text(brand::BODY))
                .key("projects-search")
                .role("searchbox")
                .label(label.to_owned())
                .single_line()
                .color(p.foreground)
                .placeholder(label.to_owned(), p.muted_foreground)
                .grow(1.)
                .shrink()
                .min_w(0.)
                .on_edit(|s: &mut State| match &mut s.organize.projects {
                    Some(page) => &mut page.search,
                    None => &mut s.git.scratch,
                }),
        )
        .child(
            text::line(
                th,
                if cfg!(target_os = "macos") {
                    "⌘ F"
                } else {
                    "Ctrl F"
                },
                brand::mono(12., 400., 18.),
            )
            .color(p.muted_foreground),
        )
}

fn table_row(s: &State, th: &Theme, page: &Projects, project: Option<&Project>, wide: bool) -> El {
    let p = brand::palette(th);
    let header = project.is_none();
    let style = if header {
        brand::geist(13., 400., 20.)
    } else {
        brand::geist(14., 400., 22.)
    };
    let ink = if header { p.muted_foreground } else { p.foreground };
    let column = |value: &str, width: f32| {
        text::clipped(th, value, style)
            .w(width)
            .min_w(0.)
            .shrink()
            .color(ink)
    };
    let line = row().w_full().center_y().gap(15.);
    let Some(project) = project else {
        return line
            .h(42.)
            .child(
                text::clipped(th, th.tr("Project"), style)
                    .grow(1.)
                    .min_w(0.)
                    .shrink()
                    .color(ink),
            )
            .child(column(th.tr("Machine"), 132.))
            .children(wide.then(|| column(th.tr("Branch"), 175.)))
            .child(column(th.tr("Threads"), 80.))
            .children(wide.then(|| column(&localized!(th, "Last active", "Última actividad"), 92.)));
    };
    let id = project.id.clone();
    let activity = page.activity.get(&id);
    let threads = activity.map_or(0, |a| a.threads);
    let last = activity
        .and_then(|a| a.last)
        .map(|at| crate::sidebar::threads::ago(s.language(), s.organize_now(), at))
        .unwrap_or_else(|| "–".into());
    let branch = match page.branches.get(&id) {
        Some(Some(name)) => name.as_str(),
        None if page.pending.values().any(|(key, _)| key == &id) => "…",
        _ => "–",
    };
    let line = line
        .h(59.)
        .border_sides(glass::TOP, p.border)
        .key(format!("projects-row-{id}"))
        .role("button")
        .focusable(true)
        .hit()
        .label(project.name.clone())
        .child(
            text::clipped(th, &project.name, style)
                .grow(1.)
                .min_w(0.)
                .shrink()
                .color(ink),
        )
        .child(column(&machine(s, project), 132.))
        .children(wide.then(|| {
            row()
                .w(175.)
                .shrink()
                .min_w(0.)
                .center_y()
                .gap(8.)
                .child(icon::small(&icon::GIT_BRANCH, p.muted_foreground))
                .child(
                    text::clipped(th, branch, brand::CODE)
                        .min_w(0.)
                        .shrink()
                        .color(ink),
                )
        }))
        .child(column(&threads.to_string(), 80.))
        .children(wide.then(|| column(&last, 92.)));
    motion::hover(line, th.hover).on_press(move |s: &mut State| s.show_identity(id.clone()))
}

fn archived(s: &State, th: &Theme, project: &Project) -> El {
    let p = brand::palette(th);
    let id = project.id.clone();
    let mut detail = machine(s, project);
    if let Some(at) = project
        .sidebar
        .archived_at
        .and_then(|at| jiff::Timestamp::from_millisecond(at).ok())
        && let Some(zone) = &s.organize.zone
    {
        let at = at.to_zoned(zone.clone());
        let date = if s.language() == theme::Language::Spanish {
            at.strftime("%-d/%-m/%Y")
        } else {
            at.strftime("%b %-d, %Y")
        };
        detail = localized!(s, "{detail} · Archived {date}", "{detail} · Archivado el {date}");
    }
    row()
        .w_full()
        .center_y()
        .gap(13.)
        .min_h(68.)
        .border_sides(glass::TOP, p.border)
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(3.)
                .child(text::clipped(th, &project.name, brand::geist(15., 500., 23.)).color(p.foreground))
                .child(text::clipped(th, detail, text::UI).color(p.muted_foreground)),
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

pub(crate) fn page(s: &State, th: &Theme, page: &Projects, width: f32) -> El {
    let p = brand::palette(th);
    let wide = width >= 770.;
    let title = col()
        .shrink()
        .min_w(0.)
        .gap(6.)
        .child(
            text::clipped(
                th,
                th.tr("Projects"),
                brand::geist(32., 450., 40.).tracking(-1.12),
            )
            .color(p.foreground),
        )
        .child(text::clipped(th, counts(s, page), brand::geist(15., 400., 23.)).color(p.muted_foreground));
    let buttons = row()
        .gap(10.)
        .center_y()
        .child(
            theme::button(th, "projects-new", th.tr("New project"), Tone::Secondary)
                .on_press(State::open_new_project),
        )
        .child(
            theme::button(th, "projects-add", th.tr("Add a repo"), Tone::Primary).on_press(State::open_clone),
        );
    let heading = if width < 580. {
        col().w_full().gap(12.).child(title).child(buttons)
    } else {
        row()
            .w_full()
            .center_y()
            .gap(12.)
            .child(title)
            .child(el().grow(1.))
            .child(buttons)
    };
    let mut content = col()
        .w_full()
        .max_w(836.)
        .gap(27.)
        .child(heading)
        .child(search(th, page));
    if page.visible(s).any(|p| !p.sidebar.archived) {
        content = content.child(
            col().w_full().child(table_row(s, th, page, None, wide)).children(
                page.visible(s)
                    .filter(|p| !p.sidebar.archived)
                    .map(|p| table_row(s, th, page, Some(p), wide)),
            ),
        );
    }
    if page.visible(s).any(|p| p.sidebar.archived) {
        content = content.child(
            col()
                .w_full()
                .gap(13.)
                .child(
                    text::line(
                        th,
                        localized!(th, "Recently archived", "Archivados recientemente"),
                        brand::geist(16., 550., 24.),
                    )
                    .color(p.foreground),
                )
                .child(
                    col().w_full().children(
                        page.visible(s)
                            .filter(|p| p.sidebar.archived)
                            .map(|p| archived(s, th, p)),
                    ),
                ),
        );
    }
    if page.matches.is_empty() {
        let label = if page.query.trim().is_empty() {
            localized!(s, "No projects yet", "Todavía no hay proyectos")
        } else {
            localized!(s, "No matching projects", "Ningún proyecto coincide")
        };
        content = content.child(
            text::para(th, label, brand::BODY)
                .key("projects-empty")
                .color(p.muted_foreground),
        );
    }
    if page.matches.len() > PAGE {
        content = content.child(
            row()
                .w_full()
                .gap(10.)
                .center_y()
                .child(
                    theme::button(
                        th,
                        "projects-prev",
                        &localized!(th, "Previous", "Anterior"),
                        Tone::Secondary,
                    )
                    .disabled(page.start == 0)
                    .on_press(|s: &mut State| {
                        if let Some(page) = &mut s.organize.projects {
                            page.start = page.start.saturating_sub(PAGE);
                        }
                    }),
                )
                .child(
                    theme::button(
                        th,
                        "projects-next",
                        &localized!(th, "Next", "Siguiente"),
                        Tone::Secondary,
                    )
                    .disabled(page.start + PAGE >= page.matches.len())
                    .on_press(|s: &mut State| {
                        if let Some(page) = &mut s.organize.projects {
                            page.start += PAGE;
                        }
                    }),
                ),
        );
    }
    col()
        .key("all-projects")
        .role("main")
        .label(th.tr("Projects"))
        .grow(1.)
        .h(0.)
        .shrink()
        .w_full()
        .scroll(Default::default())
        .items_center()
        .py(50.)
        .px(24.)
        .child(content)
}
