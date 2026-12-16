//! How the Issues screen draws: the list (its filters, then a two-line row per issue) beside the
//! side panel, or one issue's page. Every value comes from the design tokens.

use crate::i18n::Translate;
use ftll_protocol::feedback::{Cleanup, Issue, Report, Scope, Sort, Stats, Status, Summary, Triage};
use rune::{El, ScrollSpec, Tx, col, el, row, text_input};

use super::{status_mark, status_name};
use crate::app::State;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Theme, glass, icon, motion, size, space, text};
use ftll_design::theme::brand::{self, palette};

// Paper 08, Open issues and Simulator image missing.
const TITLE: rune::TextStyle = brand::PAGE_TITLE;
const HEADING: rune::TextStyle = brand::SECTION;
const LABEL: rune::TextStyle = brand::geist(14., 400., 21.);
const INPUT: rune::TextStyle = brand::geist(14., 400., 22.);
const BODY: rune::TextStyle = brand::geist(15., 400., 23.);

/// The screen's title row in the top bar.
pub fn bar_title(s: &State, th: &Theme) -> El {
    let title = text::line(th, th.tr("Issues"), brand::geist(14., 540., 21.)).color(palette(th).foreground);
    let mut bar = row()
        .key("issues-title")
        .h_full()
        .px(space::X4)
        .gap(space::X3)
        .center_y();
    if let Some(seq) = s.feedback.viewing {
        bar = bar
            .child(
                motion::hover(
                    row()
                        .key("issue-back")
                        .role("button")
                        .label(th.tr("Back to issues"))
                        .hit()
                        .focusable(true)
                        .child(title),
                    th.hover,
                )
                .on_press(State::close_feedback_issue),
            )
            .child(
                text::line(th, format!("/ #{seq}"), LABEL)
                    .key("issue-number")
                    .color(th.ink2),
            );
    } else {
        bar = bar.child(title);
    }
    bar.child(el().key("issue-title-spacer").grow(1.))
        .children(s.feedback.issue.as_ref().map(|issue| {
            motion::screen(
                row()
                    .key(format!("issue-task-control.{}", summary_task_form(issue)))
                    .child(task_control(th, issue)),
            )
        }))
        .child(
            parts::icon_button(th, &icon::X, th.tr("Close issues"))
                .key("issues-close")
                .on_press(State::close_feedback),
        )
}

pub fn view(s: &State, th: &Theme, width: f32) -> El {
    let p = palette(th);
    let (mut main, panel, side) = match (&s.feedback.viewing, &s.feedback.issue) {
        (Some(_), Some(issue)) => (issue_page(s, th, issue), Some(inspector(s, th, issue)), 354.),
        (Some(seq), None) => (
            col()
                .key("issue-loading")
                .px(space::X5)
                .py(space::X5)
                .child(text::line(th, format!("#{seq}"), text::CODE).color(th.ink3)),
            None,
            0.,
        ),
        _ => (
            list(s, th),
            s.feedback
                .page
                .as_ref()
                .filter(|page| page.stats.open + page.stats.closed > 0)
                .map(|page| totals(th, &page.stats)),
            333.,
        ),
    };
    let mut dock = None;
    if let Some(panel) = panel {
        let panel = panel.w_full().px(26.).py(34.).fill(p.sidebar);
        if width >= side + size::MAIN_MIN * th.text_scale.max(1.) {
            dock = Some(
                col()
                    .key("issues-side")
                    .w(side)
                    .h_full()
                    .fill(p.sidebar)
                    .border_sides(glass::LEFT, p.border)
                    .scroll(ScrollSpec { stick_bottom: false })
                    .child(panel),
            );
        } else {
            main = main.child(panel.border_sides(glass::TOP, p.border));
        }
    }
    row()
        .key("issues")
        .role("main")
        .label(th.tr("Issues agents filed"))
        .grow(1.)
        .shrink()
        .w_full()
        .h(0.)
        .fill(p.background)
        .child(
            col()
                .key("issues-scroll")
                .grow(1.)
                .shrink()
                .min_w(0.)
                .w(0.)
                .h_full()
                .scroll(ScrollSpec { stick_bottom: false })
                .child(motion::page(th, main)),
        )
        .children(dock)
}

fn search_seat(s: &mut State) -> &mut rune::TextEdit {
    &mut s.feedback.search
}

fn comment_seat(s: &mut State) -> &mut rune::TextEdit {
    &mut s.feedback.comment
}

fn tags_seat(s: &mut State) -> &mut rune::TextEdit {
    &mut s.feedback.tags
}

/// A one-line field in a well; Return runs `submit`.
fn field(
    th: &Theme,
    key: &str,
    label: &str,
    edit: &rune::TextEdit,
    placeholder: &str,
    seat: fn(&mut State) -> &mut rune::TextEdit,
    submit: fn(&mut State),
) -> El {
    let p = palette(th);
    row()
        .key(format!("{key}-well"))
        .w_full()
        .min_h(size::ROW_TWO)
        .center_y()
        .fill(p.well)
        .border(1., p.input)
        .radius(brand::RADIUS_CARD)
        .px(14.)
        .gap(space::X3)
        .children((key == "issues-search").then(|| icon::icon(&icon::SEARCH, p.muted_foreground)))
        .child(
            text_input(edit, th.text(INPUT))
                .key(key.to_owned())
                .label(label.to_owned())
                .placeholder(placeholder, p.muted_foreground)
                .color(p.foreground)
                .grow(1.)
                .shrink()
                .min_w(0.)
                .single_line()
                .on_edit(seat)
                .on_submit(move |s: &mut State, _: &mut Tx| submit(s)),
        )
}

pub(crate) fn sort_menu(s: &State, th: &Theme) -> Option<El> {
    use rune::{Align, Side};
    if !s.feedback.open || !s.feedback.sort_open || s.feedback.viewing.is_some() {
        return None;
    }
    let choices = [(Sort::Newest, "Newest"), (Sort::Priority, "Priority")]
        .into_iter()
        .map(|(sort, label)| {
            parts::menu_row(th, th.tr(label), s.feedback.query.sort == sort, false, None)
                .key(format!("issues-sort-{label}"))
                .on_press(move |s: &mut State| s.feedback_sort(sort))
        })
        .collect();
    Some(
        crate::widgets::below_picker(
            th,
            parts::menu(&th.solid(true), "issues-sort-menu", choices).w(152.),
        )
        .anchored_fit("issues-sort", Side::Bottom, Align::Start, space::X1)
        .raise()
        .modal(true, |s: &mut State| s.feedback.sort_open = false),
    )
}

fn status_label(th: &Theme, status: Status) -> String {
    if status == Status::Todo {
        localized!(th, "To do", "Por hacer")
    } else {
        th.tr(status_name(status)).to_owned()
    }
}

fn filters(s: &State, th: &Theme) -> El {
    let query = &s.feedback.query;
    let stats = s.feedback.page.as_ref().map(|page| &page.stats);
    let (open, closed) = stats.map_or((0, 0), |stats| (stats.open, stats.closed));
    let scopes = [
        localized!(th, "Open {open}", "Abiertas {open}"),
        localized!(th, "Closed {closed}", "Cerradas {closed}"),
        localized!(th, "All {}", "Todas {}", open + closed),
    ];
    let scope_on = match query.scope {
        Scope::Open => 0,
        Scope::Closed => 1,
        Scope::All => 2,
    };
    let p = palette(th);
    let statuses = row()
        .key("issues-statuses")
        .gap(space::X2)
        .center_y()
        .flex_wrap()
        .w_full()
        .children(
            Status::ALL
                .into_iter()
                .filter(|status| status.is_open())
                .map(|status| {
                    let n = stats
                        .and_then(|stats| stats.statuses.get(status.name()))
                        .copied()
                        .unwrap_or(0);
                    let tone = if query.statuses == [status] {
                        Tone::Primary
                    } else {
                        Tone::Secondary
                    };
                    theme::button(
                        th,
                        &format!("issues-status-{}", status.name()),
                        &format!("{}  {n}", status_label(th, status)),
                        tone,
                    )
                    .on_press(move |s: &mut State| s.feedback_status(status))
                }),
        )
        .child(el().grow(1.))
        .child(
            row()
                .gap(space::X2)
                .center_y()
                .child(
                    text::line(
                        th,
                        localized!(th, "Workarounds only", "Solo con solución provisional"),
                        text::UI,
                    )
                    .color(p.muted_foreground),
                )
                .child(
                    parts::switch(th, "issues-workarounds", query.workarounds)
                        .label(th.tr("Workarounds"))
                        .on_press(State::feedback_workarounds),
                ),
        );
    let sort = th.tr(if query.sort == Sort::Newest {
        "Newest"
    } else {
        "Priority"
    });
    let picker = row()
        .key("issues-sort")
        .w(152.)
        .min_h(size::ROW_TWO)
        .gap(space::X3)
        .center_y()
        .fill(p.well)
        .border(1., p.input)
        .radius(brand::RADIUS_CARD)
        .px(14.)
        .role("button")
        .label(th.tr("Sort"))
        .expanded(s.feedback.sort_open)
        .hit()
        .focusable(true)
        .child(text::line(th, sort, INPUT).color(p.foreground).grow(1.))
        .child(icon::small(&icon::CHEVRON_DOWN, p.muted_foreground))
        .on_press(|s: &mut State| s.feedback.sort_open = !s.feedback.sort_open);
    let tabs = row()
        .key("issues-scope")
        .w_full()
        .gap(space::X6)
        .role("tablist")
        .border_sides(glass::BOTTOM, p.border)
        .children(scopes.into_iter().enumerate().map(|(i, label)| {
            let on = scope_on == i;
            let tab = row()
                .key(format!("issues-scope-{label}"))
                .role("tab")
                .label(label.clone())
                .checked(on)
                .hit()
                .focusable(true)
                .h(54.)
                .center_y()
                .child(
                    text::line(th, label, if on { brand::geist(14., 550., 21.) } else { LABEL })
                        .color(if on { p.foreground } else { p.muted_foreground }),
                );
            let tab = if on {
                tab.border_sides([0., 0., 2., 0.], p.foreground)
            } else {
                motion::hover(tab, p.accent)
            };
            tab.on_press(move |s: &mut State| s.feedback_scope([Scope::Open, Scope::Closed, Scope::All][i]))
        }));
    col()
        .key("issues-filters")
        .w_full()
        .gap(17.)
        .child(
            row()
                .w_full()
                .gap(space::X3)
                .center_y()
                .child(
                    field(
                        th,
                        "issues-search",
                        th.tr("Search issues"),
                        &s.feedback.search,
                        th.tr("Search issues"),
                        search_seat,
                        State::feedback_search,
                    )
                    .w(0.)
                    .min_w(0.)
                    .grow(1.)
                    .shrink(),
                )
                .child(picker),
        )
        .child(tabs)
        .child(statuses)
}

fn route_mark(issue: &Summary) -> theme::Status {
    match issue.cleanup {
        Some(Cleanup::Activation { .. } | Cleanup::NeedsYou { .. }) => theme::Status::Waiting,
        Some(Cleanup::Queued) => theme::Status::Idle,
        Some(Cleanup::Fixing { .. }) => theme::Status::Running,
        Some(Cleanup::Fixed { .. }) => theme::Status::Done,
        None => status_mark(issue.status),
    }
}

fn route_name(th: &Theme, route: &Cleanup) -> String {
    match route {
        Cleanup::Activation { .. } => localized!(th, "Waiting for activation", "Pendiente de activación"),
        Cleanup::Queued => localized!(th, "Queued for cleanup", "En cola para corregir"),
        Cleanup::Fixing { .. } => localized!(th, "Being fixed", "En reparación"),
        Cleanup::Fixed { pr, .. } => {
            let number = pr.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
            localized!(th, "Fixed in PR #{number}", "Corregido en el PR #{number}")
        }
        Cleanup::NeedsYou { .. } => localized!(th, "Needs you", "Requiere tu atención"),
    }
}

fn cleanup_control(s: &State, th: &Theme, issue: &Summary) -> El {
    let name = s
        .store
        .shell
        .projects
        .iter()
        .find(|p| p.id == issue.project)
        .map_or(issue.project.as_str(), |p| p.name.as_str());
    let label = localized!(
        th,
        "Automatic cleanup in {name} · repo setting",
        "Corrección automática en {name} · ajuste del repositorio"
    );
    let mut line = row()
        .w_full()
        .key("issue-cleanup")
        .center_y()
        .gap(space::X3)
        .flex_wrap();
    if let Some(route) = &issue.cleanup {
        line = match route {
            Cleanup::Queued => line,
            Cleanup::Activation { entry } | Cleanup::NeedsYou { entry } => {
                let key = entry.clone();
                line.child(
                    theme::button(
                        th,
                        "issue-decision",
                        &localized!(th, "Review decision", "Revisar decisión"),
                        Tone::Secondary,
                    )
                    .on_press(move |s: &mut State| {
                        s.close_feedback();
                        s.sidebar.view = crate::sidebar::View::Inbox;
                        s.open_entry(key.clone());
                    }),
                )
            }
            Cleanup::Fixing { thread } => {
                let thread = thread.clone();
                line.child(
                    theme::button(th, "issue-worker", th.tr("Open thread"), Tone::Secondary)
                        .on_press(move |s: &mut State| s.open_reporting_thread(thread.clone())),
                )
            }
            Cleanup::Fixed { pr, .. } => {
                let pr = pr.clone();
                line.child(
                    theme::button(
                        th,
                        "issue-fix",
                        &localized!(th, "Open PR", "Abrir PR"),
                        Tone::Secondary,
                    )
                    .on_press_tx(move |s: &mut State, tx: &mut Tx| s.open_link(&pr, tx)),
                )
            }
        };
    }
    col()
        .key(if issue.automatic_cleanup {
            "issue-cleanup-on"
        } else {
            "issue-cleanup-off"
        })
        .w_full()
        .gap(space::X2)
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(
                    text::para(th, &label, LABEL)
                        .grow(1.)
                        .color(th.ink2)
                        .min_w(0.0)
                        .shrink(),
                )
                .child(
                    parts::switch(th, "issue-auto", issue.automatic_cleanup)
                        .label(label)
                        .on_press(State::toggle_cleanup),
                ),
        )
        .child(line)
}

fn issue_row(s: &State, th: &Theme, issue: &Summary) -> El {
    let p = palette(th);
    let seq = issue.seq;
    let when = crate::sidebar::threads::ago(s.language(), s.sidebar.now(), issue.updated);
    let mut details = vec![issue.reporter.clone()];
    if issue.reports > 1 {
        details.push(localized!(th, "{} reports", "{} reportes", issue.reports));
    }
    if issue.has_workaround {
        details.push(th.tr("Workaround").into());
    }
    details.extend(issue.tags.iter().cloned());
    let meta = row()
        .key("meta")
        .gap(space::X2)
        .center_y()
        .flex_wrap()
        .w_full()
        .children(issue.cleanup.as_ref().map(|route| {
            let color = match route {
                Cleanup::Activation { .. } | Cleanup::NeedsYou { .. } => p.signal,
                Cleanup::Fixing { .. } => p.live,
                _ => p.foreground,
            };
            text::line(th, route_name(th, route), text::UI).color(color)
        }))
        .child(motion::swap(
            &format!("issue-{seq}-reports"),
            issue.reports.to_string(),
            row().shrink().min_w(0.).child(
                text::clipped(th, details.join(" · "), text::UI)
                    .color(p.muted_foreground)
                    .shrink()
                    .min_w(0.),
            ),
        ));
    let base = row()
        .key(format!("issue-{seq}"))
        .role("button")
        .label(format!("#{seq} {}", issue.title))
        .focusable(true)
        .hit()
        .w_full()
        .gap(space::X3)
        .pt(18.)
        .pb(space::X2)
        .border_sides(glass::TOP, p.border)
        .child(text::line(th, format!("#{seq}"), brand::CODE).color(p.muted_foreground))
        .child(text::line(th, format!("P{}", issue.priority), brand::CODE).color(p.foreground))
        .child(
            col()
                .grow(1.)
                .w(0.)
                .min_w(0.)
                .shrink()
                .gap(6.)
                .child(
                    text::clipped(th, &issue.title, brand::geist(16., 510., 24.))
                        .w_full()
                        .color(p.foreground),
                )
                .child(meta),
        )
        .child(text::line(th, when, text::CAPTION).color(p.muted_foreground));
    motion::unfold(motion::hover(base, p.accent)).on_press(move |s: &mut State| s.open_feedback_issue(seq))
}

fn list(s: &State, th: &Theme) -> El {
    if let Some(page) = &s.feedback.page
        && s.feedback.error.is_none()
        && page.issues.is_empty()
        && page.stats.open == 0
        && page.stats.closed == 0
        && s.feedback.query == ftll_protocol::feedback::Query::default()
        && s.feedback.search.text.is_empty()
    {
        return col()
            .key("issues-empty")
            .w_full()
            .grow(1.)
            .center()
            .gap(16.)
            .px(20.)
            .pb(40.)
            .child(rune::icon(&icon::CHECK, icon::EMPTY).color(th.live))
            .child(
                text::para(
                    th,
                    localized!(th, "No issues reported", "No se han notificado incidencias"),
                    text::CONTACT,
                )
                .color(th.ink),
            )
            .child(
                text::para(
                    th,
                    localized!(
                        th,
                        "Issues agents find across the fleet will appear here.",
                        "Aquí verás las incidencias que los agentes detecten en la flota."
                    ),
                    BODY,
                )
                .max_w(505.)
                .color(th.ink2),
            )
            .child(
                row().pt(10.).child(
                    theme::button(
                        th,
                        "issues-refresh",
                        &localized!(th, "Refresh", "Actualizar"),
                        Tone::Secondary,
                    )
                    .on_press(State::read_feedback),
                ),
            );
    }
    let mut out = col()
        .key("issues-list")
        .w_full()
        .px(34.)
        .py(30.)
        .gap(17.)
        .child(
            col()
                .gap(6.)
                .child(text::line(th, th.tr("Issues"), TITLE).color(palette(th).foreground))
                .child(
                    text::para(
                        th,
                        localized!(
                            th,
                            "Reports from agents across your fleet.",
                            "Reportes de agentes en toda tu flota."
                        ),
                        BODY,
                    )
                    .color(palette(th).muted_foreground),
                ),
        )
        .child(filters(s, th));
    if let Some(error) = &s.feedback.error {
        out = out.child(failure(th, "issues-error", error));
    }
    let Some(page) = &s.feedback.page else {
        return out.child(
            text::line(
                th,
                localized!(th, "Loading issues…", "Cargando incidencias…"),
                text::UI,
            )
            .color(th.ink3),
        );
    };
    let offset = page.query.offset;
    let limit = page.query.limit;
    let next = offset.saturating_add(limit);
    if offset > 0 || next < page.total {
        out = out.child(
            row()
                .w_full()
                .gap(space::X2)
                .children((offset > 0).then(|| {
                    theme::button(
                        th,
                        "issues-previous",
                        &localized!(th, "Previous", "Anterior"),
                        Tone::Secondary,
                    )
                    .on_press(move |s: &mut State| s.feedback_page(offset.saturating_sub(limit)))
                }))
                .child(el().grow(1.))
                .children((next < page.total).then(|| {
                    theme::button(
                        th,
                        "issues-next",
                        &localized!(th, "Next", "Siguiente"),
                        Tone::Secondary,
                    )
                    .on_press(move |s: &mut State| s.feedback_page(next))
                })),
        );
    }
    if page.issues.is_empty() {
        return out.child(
            text::para(th, th.tr("No issues match."), text::UI)
                .key("issues-empty")
                .color(th.ink3),
        );
    }
    out.child(
        col()
            .key("issues-rows")
            .gap(17.)
            .w_full()
            .children(page.issues.iter().map(|issue| issue_row(s, th, issue))),
    )
}

fn failure(th: &Theme, key: &str, message: &str) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .gap(space::X2)
        .center_y()
        .child(parts::mark(th, theme::Status::Failed))
        .child(text::para(th, message, text::UI).color(th.ink).grow(1.0).shrink())
}

fn heading(th: &Theme, title: &str) -> El {
    text::line(th, title, HEADING).color(palette(th).foreground)
}

fn distribution(th: &Theme, key: &str, title: &str, buckets: &[(String, u32)], total: u32) -> El {
    let p = palette(th);
    col()
        .key(key)
        .gap(19.)
        .w_full()
        .child(heading(th, title))
        .children(buckets.iter().take(6).map(|(label, n)| {
            let count = (*n as u64 * 30 + u64::from(total) / 2) / u64::from(total.max(1));
            col()
                .key(format!("{key}-{label}"))
                .gap(space::X2)
                .w_full()
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(space::X3)
                        .child(
                            text::clipped(th, label, LABEL)
                                .color(p.foreground)
                                .grow(1.)
                                .shrink()
                                .min_w(0.),
                        )
                        .child(motion::count(
                            th,
                            format!("{key}-{label}-n"),
                            *n,
                            text::CAPTION,
                            p.muted_foreground,
                        )),
                )
                .child(
                    row()
                        .w_full()
                        .gap(3.)
                        .role("presentation")
                        .children((0..30).map(|i| {
                            el().grow(1.).h(space::X3).fill(p.input).child(
                                el().w_full()
                                    .h_full()
                                    .fill(p.live)
                                    .opacity(if i < count { 1. } else { 0. })
                                    .opacity_motion(motion::SETTLE),
                            )
                        })),
                )
        }))
}

fn totals(th: &Theme, stats: &Stats) -> El {
    let p = palette(th);
    let priorities = stats
        .priorities
        .iter()
        .enumerate()
        .map(|(i, n)| format!("P{i} {n}"))
        .collect::<Vec<_>>()
        .join("   ");
    let tags = stats
        .tags
        .iter()
        .take(16)
        .map(|(t, _)| t.as_str())
        .collect::<Vec<_>>()
        .join(" · ");
    let open = stats.open;
    let report_count = match (stats.reports, open) {
        (1, 1) => localized!(th, "report on 1 issue", "reporte en 1 incidencia"),
        (_, 1) => localized!(th, "reports on 1 issue", "reportes en 1 incidencia"),
        _ => localized!(
            th,
            "reports across {open} issues",
            "reportes en {open} incidencias"
        ),
    };
    let workarounds = match (open, stats.with_workaround) {
        (1, 0) => localized!(
            th,
            "The open issue has no workaround.",
            "La incidencia abierta no tiene solución provisional."
        ),
        (1, _) => localized!(
            th,
            "The open issue has a workaround.",
            "La incidencia abierta tiene una solución provisional."
        ),
        (_, n) => localized!(
            th,
            "{n} of {open} open issues have a workaround.",
            "{n} de {open} incidencias abiertas tienen una solución provisional."
        ),
    };
    col()
        .key("issues-totals")
        .gap(19.)
        .child(
            text::line(
                th,
                localized!(th, "Open reports", "Reportes abiertos"),
                brand::PANEL_TITLE,
            )
            .color(p.foreground),
        )
        .child(
            row()
                .w_full()
                .gap(space::X3)
                .center_y()
                .child(motion::count(
                    th,
                    "issues-report-count",
                    stats.reports,
                    brand::pixel(40., 400., 60.),
                    p.foreground,
                ))
                .child(
                    text::para(th, report_count, LABEL)
                        .color(p.muted_foreground)
                        .grow(1.)
                        .shrink(),
                ),
        )
        .child(distribution(
            th,
            "issues-machines",
            &localized!(th, "By machine", "Por equipo"),
            &stats.by_machine,
            stats.reports,
        ))
        .child(distribution(
            th,
            "issues-models",
            &localized!(th, "By agent", "Por agente"),
            &stats.by_model,
            stats.reports,
        ))
        .child(heading(th, th.tr("Workarounds")))
        .child(text::para(th, workarounds, LABEL).color(p.muted_foreground))
        .child(heading(th, th.tr("Priority")))
        .child(text::line(th, priorities, brand::CODE).color(p.foreground))
        .children((!tags.is_empty()).then(|| text::para(th, tags, LABEL).color(p.muted_foreground)))
}

fn block(th: &Theme, key: &str, title: &str, body: &str, mono: bool) -> El {
    let p = palette(th);
    let content = if mono {
        col()
            .w_full()
            .px(space::X4)
            .py(space::X4)
            .fill(p.well)
            .border(1., p.border)
            .radius(brand::RADIUS_CARD)
            .child(
                text::para(th, body, brand::mono(14., 400., 21.))
                    .color(p.foreground)
                    .w_full(),
            )
    } else {
        text::para(th, body, BODY).color(p.foreground).w_full()
    };
    col()
        .key(key)
        .w_full()
        .gap(space::X2)
        .child(heading(th, title))
        .child(content)
}

fn report_row(th: &Theme, n: usize, report: &Report) -> El {
    let p = palette(th);
    let thread = report.thread.clone();
    let mut source = vec![report.machine.to_string()];
    if let Some(at) = &report.checkout {
        source.extend(at.branch.clone());
        source.extend(at.revision.as_ref().map(|r| r.chars().take(7).collect()));
    }
    row()
        .key(format!("issue-report-{n}"))
        .w_full()
        .min_h(43.)
        .gap(space::X3)
        .center_y()
        .border_sides(glass::BOTTOM, p.border)
        .child(
            text::clipped(th, source.join(" · "), brand::CODE)
                .color(p.foreground)
                .grow(1.)
                .shrink()
                .min_w(0.),
        )
        .child(
            theme::button(
                th,
                &format!("issue-report-{n}-thread"),
                th.tr("Open thread"),
                Tone::Quiet,
            )
            .on_press(move |s: &mut State| s.open_reporting_thread(thread.clone())),
        )
}

/// "Make a task", or the task it was made into, and once that task is done, the offer to close
/// the issue.
fn task_control(th: &Theme, issue: &Issue) -> El {
    let summary = &issue.summary;
    match &summary.task {
        None if !summary.status.is_open() || summary.cleanup.is_some() => el(),
        None => theme::button(th, "issue-make-task", th.tr("Make a task"), Tone::Primary)
            .on_press(State::make_feedback_task),
        Some(task) => {
            let project = task.project.clone();
            let seq = task.seq;
            let mut out = row()
                .key("issue-task")
                .flex_wrap()
                .gap(space::X2)
                .center_y()
                .child(
                    theme::button(
                        th,
                        "issue-open-task",
                        &localized!(th, "Open task", "Abrir tarea"),
                        Tone::Secondary,
                    )
                    .on_press(move |s: &mut State| s.feedback_board(&project, seq, true)),
                );
            if task.done {
                out = out.child(text::line(th, th.tr("done"), text::UI).color(th.ink3));
                if summary.status.is_open() {
                    out = out.child(
                        theme::button(th, "issue-close", th.tr("Close issue"), Tone::Secondary).on_press(
                            |s: &mut State| {
                                s.triage_feedback(Triage {
                                    status: Some(Status::Closed),
                                    ..Triage::default()
                                })
                            },
                        ),
                    );
                }
            }
            out
        }
    }
}

/// Which form the task control is in: an offer, a task, or a done task.
fn summary_task_form(issue: &Issue) -> &'static str {
    match &issue.summary.task {
        None => "offer",
        Some(task) if task.done => "done",
        Some(_) => "task",
    }
}

fn inspector(s: &State, th: &Theme, issue: &Issue) -> El {
    let p = palette(th);
    let summary = &issue.summary;
    let priorities = row().gap(6.).flex_wrap().children((0..=3).map(|priority| {
        let on = priority == summary.priority;
        let label = format!("P{priority}");
        theme::button(
            th,
            &format!("issue-priority-{label}"),
            &label,
            if on { Tone::Primary } else { Tone::Secondary },
        )
        .help(th.tr(super::priority_name(priority)))
        .checked(on)
        .on_press(move |s: &mut State| {
            s.triage_feedback(Triage {
                priority: Some(priority),
                ..Default::default()
            })
        })
    }));
    let mut panel = col()
        .key("issue-inspector")
        .gap(23.)
        .child(heading(th, th.tr("Priority")))
        .child(priorities)
        .child(
            col()
                .w_full()
                .gap(space::X2)
                .child(text::line(th, th.tr("Tags"), LABEL).color(p.foreground))
                .child(field(
                    th,
                    "issue-tags",
                    th.tr("Tags"),
                    &s.feedback.tags,
                    th.tr("Tags, separated by commas"),
                    tags_seat,
                    State::save_feedback_tags,
                )),
        )
        .child(cleanup_control(s, th, summary));
    if let Some(report) = issue.filed.first() {
        let checkout = report.checkout.as_ref();
        let when = crate::machines::ago(s.language(), s.sidebar.now(), report.at);
        let mut info = col()
            .key("issue-latest")
            .w_full()
            .gap(10.)
            .pt(22.)
            .border_sides(glass::TOP, p.border)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(space::X2)
                    .child(heading(th, &localized!(th, "Latest report", "Último reporte")))
                    .child(el().grow(1.))
                    .child(
                        text::line(th, localized!(th, "{when} ago", "hace {when}"), text::CAPTION)
                            .color(p.muted_foreground),
                    ),
            );
        for (label, value) in [
            (th.tr("Model"), report.model.as_deref()),
            (
                &*localized!(th, "Harness", "Motor"),
                Some(if report.backend == "opencode" {
                    "OpenCode"
                } else {
                    &report.backend
                }),
            ),
            (th.tr("Machine"), Some(report.machine.as_str())),
            (&*localized!(th, "Health", "Estado"), Some(report.health.as_str())),
            (th.tr("Branch"), checkout.and_then(|c| c.branch.as_deref())),
            (
                &*localized!(th, "Revision", "Revisión"),
                checkout.and_then(|c| c.revision.as_deref()),
            ),
        ] {
            if let Some(value) = value {
                info = info.child(
                    row()
                        .w_full()
                        .gap(10.)
                        .min_h(size::FIELD)
                        .center_y()
                        .child(text::line(th, label, LABEL).color(p.foreground))
                        .child(el().grow(1.))
                        .child(
                            text::clipped(th, value, text::CAPTION)
                                .help(value.to_owned())
                                .color(p.muted_foreground)
                                .min_w(0.)
                                .shrink(),
                        ),
                );
            }
        }
        panel = panel.child(info);
        if let Some(c) = checkout {
            panel = panel.child(
                col()
                    .w_full()
                    .gap(space::X2)
                    .child(text::line(th, th.tr("Checkout"), LABEL).color(p.muted_foreground))
                    .child(
                        text::clipped(th, &c.workspace, brand::CODE)
                            .help(c.workspace.clone())
                            .color(p.foreground)
                            .w_full(),
                    ),
            );
        }
    }
    if summary.merged_into.is_none() && summary.task.is_none() && summary.status.is_open() {
        panel = panel.child(merge(s, th));
    }
    panel
}

fn merge(s: &State, th: &Theme) -> El {
    let button = theme::button(
        th,
        "issue-merge",
        &localized!(th, "Merge duplicate", "Fusionar duplicado"),
        Tone::Secondary,
    );
    let Some(edit) = s.feedback.duplicate.as_ref() else {
        return row().child(button.on_press(|s: &mut State| s.feedback.duplicate = Some(Default::default())));
    };
    let label = localized!(th, "Issue to keep", "Incidencia que se conserva");
    col()
        .w_full()
        .gap(space::X2)
        .child(
            text::para(
                th,
                localized!(
                    th,
                    "Move reports and comments to another issue and close this one.",
                    "Mueve los reportes y comentarios a otra incidencia y cierra esta."
                ),
                text::UI,
            )
            .color(palette(th).muted_foreground),
        )
        .child(field(
            th,
            "issue-merge-into",
            &label,
            edit,
            &label,
            |s| s.feedback.duplicate.get_or_insert_default(),
            State::merge_feedback,
        ))
        .child(
            row()
                .gap(space::X2)
                .flex_wrap()
                .child(button.on_press(State::merge_feedback))
                .child(
                    theme::button(th, "issue-merge-cancel", th.tr("Cancel"), Tone::Quiet)
                        .on_press(|s: &mut State| s.feedback.duplicate = None),
                ),
        )
}

fn issue_page(s: &State, th: &Theme, issue: &Issue) -> El {
    let summary = &issue.summary;
    let p = palette(th);
    let n = summary.reports;
    let age = crate::machines::ago(s.language(), s.sidebar.now(), summary.created);
    let machine = issue
        .filed
        .last()
        .filter(|_| issue.filed.len() == n as usize)
        .map_or_else(String::new, |r| localized!(th, " on {}", " en {}", r.machine));
    let reports = if n == 1 {
        localized!(th, "Reported once", "Un reporte")
    } else {
        localized!(th, "Reported {n} times", "{n} reportes")
    };
    let note = localized!(
        th,
        "{reports} · First seen {age} ago{machine}",
        "{reports} · Primera vez hace {age}{machine}"
    );
    let mut page = col()
        .key(format!("issue-page-{}", summary.seq))
        .w_full()
        .px(space::X10)
        .py(34.)
        .gap(21.)
        .child(
            col()
                .w_full()
                .gap(6.)
                .child(
                    text::para(th, &summary.title, TITLE)
                        .key("issue-title")
                        .color(p.foreground),
                )
                .child(text::para(th, note, BODY).color(p.muted_foreground))
                .children(summary.cleanup.as_ref().map(|route| {
                    let name = route_name(th, route);
                    motion::swap(
                        "issue-state",
                        &name,
                        row().child(parts::state(th, route_mark(summary), &name)),
                    )
                })),
        );
    if let Some(error) = &s.feedback.error {
        page = page.child(failure(th, "issue-error", error));
    }
    if let Some(into) = summary.merged_into {
        page = page.child(
            text::line(
                th,
                localized!(th, "Merged into #{into}.", "Fusionada en #{into}."),
                text::UI,
            )
            .key("issue-merged")
            .color(th.ink2),
        );
    }
    let triage = row()
        .key("issue-triage")
        .w_full()
        .gap(space::X2)
        .flex_wrap()
        .children(Status::ALL.into_iter().map(|status| {
            let on = summary.status == status;
            let title = status_label(th, status);
            theme::button(
                th,
                &format!("issue-status-{}", status_name(status)),
                &title,
                if on { Tone::Primary } else { Tone::Secondary },
            )
            .checked(on)
            .on_press(move |s: &mut State| {
                s.triage_feedback(Triage {
                    status: Some(status),
                    ..Default::default()
                })
            })
        }));
    page = page
        .children(summary.task.as_ref().filter(|task| !task.done).map(|task| {
            let project = task.project.clone();
            let seq = task.seq;
            let body = match s.store.shell.projects.iter().find(|p| p.id == project) {
                Some(p) => localized!(
                    th,
                    "Task #{seq} is on the {} swarm board.",
                    "La tarea #{seq} está en el tablero del enjambre de {}.",
                    p.name
                ),
                None => localized!(
                    th,
                    "Task #{seq} is on the swarm board.",
                    "La tarea #{seq} está en el tablero del enjambre."
                ),
            };
            row()
                .key("issue-task-created")
                .w_full()
                .py(18.)
                .gap(14.)
                .center_y()
                .border_sides([1., 0., 1., 0.], th.line)
                .child(parts::lamp(th, parts::Lamp::Live, 7.))
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .gap(3.)
                        .child(
                            text::para(
                                th,
                                localized!(th, "Task created", "Tarea creada"),
                                brand::geist(15., 510., 23.),
                            )
                            .color(th.ink),
                        )
                        .child(
                            text::para(th, body, brand::geist(14., 400., 21.))
                                .color(th.ink2)
                                .wrap_anywhere(),
                        ),
                )
                .child(
                    theme::button(
                        th,
                        "issue-view-board",
                        &localized!(th, "View board", "Ver tablero"),
                        Tone::Secondary,
                    )
                    .on_press(move |s: &mut State| s.feedback_board(&project, seq, false)),
                )
        }))
        .child(triage)
        .child(block(
            th,
            "issue-intent",
            &localized!(th, "What the agent was doing", "Qué hacía el agente"),
            &issue.intent,
            false,
        ))
        .child(block(
            th,
            "issue-details",
            th.tr("What happened"),
            &issue.details,
            true,
        ));
    if let Some(workaround) = &issue.workaround {
        page = page.child(block(
            th,
            "issue-workaround",
            th.tr("Workaround"),
            workaround,
            false,
        ));
    }
    page = page.child(
        col()
            .key("issue-reports")
            .w_full()
            .child(
                row()
                    .w_full()
                    .center_y()
                    .child(heading(th, th.tr("Reports")))
                    .child(el().grow(1.))
                    .child(motion::count(
                        th,
                        "issue-report-count",
                        summary.reports,
                        text::CAPTION,
                        p.muted_foreground,
                    )),
            )
            .children(
                issue
                    .filed
                    .iter()
                    .enumerate()
                    .map(|(n, report)| report_row(th, n, report)),
            ),
    );
    page.child(
        col()
            .key("issue-comments")
            .w_full()
            .gap(space::X2)
            .children((!issue.discussion.is_empty()).then(|| heading(th, th.tr("Comments"))))
            .children(issue.discussion.iter().enumerate().map(|(n, comment)| {
                col()
                    .key(format!("issue-comment-{n}"))
                    .w_full()
                    .gap(2.0)
                    .py(space::X2)
                    .border_sides(glass::BOTTOM, th.line)
                    .child(
                        row()
                            .gap(space::X2)
                            .center_y()
                            .child(text::line(th, &comment.author, text::UI_STRONG).color(th.ink))
                            .children(
                                comment
                                    .workaround
                                    .then(|| text::line(th, th.tr("Workaround"), text::UI).color(th.ink2)),
                            )
                            .child(el().grow(1.0))
                            .child(
                                text::line(
                                    th,
                                    crate::machines::ago(s.language(), s.sidebar.now(), comment.at),
                                    text::FIGURE,
                                )
                                .color(th.ink3),
                            ),
                    )
                    .child(text::para(th, &comment.body, text::READ).color(th.ink))
            }))
            .child(
                field(
                    th,
                    "issue-comment",
                    th.tr("Comment"),
                    &s.feedback.comment,
                    th.tr("Add a comment"),
                    comment_seat,
                    State::comment_feedback,
                )
                .pr(space::X2)
                .child(
                    theme::button(
                        th,
                        "issue-comment-send",
                        &localized!(th, "Post", "Publicar"),
                        Tone::Secondary,
                    )
                    .on_press(State::comment_feedback),
                ),
            ),
    )
}
