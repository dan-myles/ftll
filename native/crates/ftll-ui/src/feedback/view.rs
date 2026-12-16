//! How the Issues screen draws: the list (its filters, then a two-line row per issue) beside the
//! side panel, or one issue's page. Every value comes from the design tokens.

use crate::i18n::Translate;
use ftll_protocol::feedback::{Cleanup, Issue, Report, Scope, Sort, Stats, Status, Summary, Triage};
use rune::{El, ScrollSpec, Tx, col, el, row, text_input};

use super::{priority_name, status_mark, status_name};
use crate::app::State;
use crate::theme::parts::{self, Look, Tone};
use crate::theme::{self, Theme, glass, icon, motion, radius, size, space, text};

/// The side panel's width.
const SIDE: f32 = 280.0;
/// An issue page's measure.
const PAGE: f32 = 760.0;

/// The screen's title row in the L frame's top bar.
pub fn bar_title(s: &State, th: &Theme) -> El {
    let open = s.feedback.page.as_ref().map_or(0, |page| page.stats.open);
    row()
        .key("issues-title")
        .h_full()
        .px(space::X5)
        .gap(space::X3)
        .center_y()
        .child(text::line(th, th.tr("Issues"), text::UI_STRONG).color(th.ink))
        .child(text::line(th, th.tr("filed by agents"), text::UI).color(th.ink3))
        // Motion (A1): the open count rolls to its new number.
        .child(row().key("issues-open-count").child(motion::count(
            th,
            "issues-open-count-n",
            open,
            text::FIGURE,
            th.ink2,
        )))
        .child(el().grow(1.0))
        .child(
            parts::icon_button(th, &icon::X, th.tr("Close issues"))
                .key("issues-close")
                .on_press(State::close_feedback),
        )
}

/// The screen, filling the main column.
pub fn view(s: &State, th: &Theme) -> El {
    let main = match (&s.feedback.viewing, &s.feedback.issue) {
        (Some(_), Some(issue)) => issue_page(s, th, issue),
        (Some(seq), None) => col()
            .key("issue-loading")
            .px(space::X5)
            .py(space::X5)
            .child(text::line(th, format!("#{seq}"), text::CODE).color(th.ink3)),
        _ => list(s, th),
    };
    row()
        .key("issues")
        .role("main")
        .label(th.tr("Issues agents filed"))
        .grow(1.0)
        .shrink()
        .w_full()
        .h(0.0)
        .child(
            col()
                .key("issues-main")
                .grow(1.0)
                .shrink()
                .h_full()
                .min_w(0.0)
                .child(
                    col()
                        .key("issues-scroll")
                        .w_full()
                        .grow(1.0)
                        .h(0.0)
                        .scroll(ScrollSpec { stick_bottom: false })
                        // Motion (A1): an issue's page and the list replace each other as pages.
                        .child(motion::page(th, main)),
                ),
        )
        // The side panel describes what's there: nothing yet, no panel.
        .children(
            s.feedback
                .page
                .as_ref()
                .filter(|page| page.stats.open + page.stats.closed > 0)
                .map(|page| side(th, &page.stats)),
        )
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
    glass::well(
        th,
        row()
            .key(format!("{key}-well"))
            .w_full()
            .h(size::FIELD)
            .center_y(),
        radius::CONTROL,
    )
    .child(
        text_input(edit, th.text(text::UI))
            .key(key.to_owned())
            .label(label.to_owned())
            .placeholder(placeholder, th.ink3)
            .color(th.ink)
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .px(space::X3)
            .single_line()
            .on_edit(seat)
            .on_submit(move |s: &mut State, _: &mut Tx| submit(s)),
    )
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
    let names: Vec<&str> = scopes.iter().map(String::as_str).collect();
    let statuses = row()
        .key("issues-statuses")
        .gap(space::X1)
        .flex_wrap()
        // Closed has its own tab above; the chips filter within it.
        .children(
            Status::ALL
                .into_iter()
                .filter(|status| status.is_open())
                .map(|status| {
                    let n = stats
                        .and_then(|stats| stats.statuses.get(status.name()))
                        .copied()
                        .unwrap_or(0);
                    let on = query.statuses == [status];
                    let chip = row()
                        .key(format!("issues-status-{}", status.name()))
                        .role("button")
                        .label(format!("{} {n}", th.tr(status_name(status))))
                        .focusable(true)
                        .hit()
                        .min_h(size::CHIP)
                        .px(space::X2)
                        .gap(space::X1 + 2.0)
                        .center_y()
                        .radius(radius::CHIP)
                        .border(1.0, if on { th.ink2 } else { th.line });
                    let chip = if on {
                        chip.fill(th.hover)
                    } else {
                        motion::hover(chip, th.hover)
                    };
                    // A mark only where there is something: an amber Triage over nothing would say a
                    // person is waited on.
                    chip.children((n > 0).then(|| {
                        motion::lead_mark(
                            row()
                                .key(format!("issues-status-{}-mark", status.name()))
                                .child(parts::mark(th, status_mark(status))),
                        )
                    }))
                    .child(text::line(th, th.tr(status_name(status)), text::UI).color(th.ink2))
                    // Motion (A1): its count rolls to its new number.
                    .child(motion::count(
                        th,
                        format!("issues-status-{}-n", status.name()),
                        n,
                        text::FIGURE,
                        th.ink3,
                    ))
                    .on_press(move |s: &mut State| s.feedback_status(status))
                }),
        );
    let workarounds = {
        let on = query.workarounds;
        let chip = parts::chip(
            th,
            th.tr("Workarounds"),
            false,
            if on { Look::Hover } else { Look::Rest },
        )
        .key("issues-workarounds")
        .role("switch")
        .checked(on)
        .focusable(true)
        .hit();
        chip.on_press(State::feedback_workarounds)
    };
    col()
        .key("issues-filters")
        .w_full()
        .gap(space::X3)
        .pb(space::X3)
        .border_sides(glass::BOTTOM, th.line)
        .child(field(
            th,
            "issues-search",
            th.tr("Search issues"),
            &s.feedback.search,
            th.tr("Search issues"),
            search_seat,
            State::feedback_search,
        ))
        .child(
            row()
                .key("issues-scope-row")
                .w_full()
                .gap(space::X3)
                .center_y()
                .flex_wrap()
                .child(parts::segmented_on(
                    th,
                    "issues-scope",
                    &names,
                    scope_on,
                    |s: &mut State, i| s.feedback_scope([Scope::Open, Scope::Closed, Scope::All][i]),
                ))
                .child(el().grow(1.0))
                .child(text::line(th, th.tr("Sort"), text::UI).color(th.ink3))
                .child(parts::segmented_on(
                    th,
                    "issues-sort",
                    &[th.tr("Newest"), th.tr("Priority")],
                    usize::from(query.sort == Sort::Priority),
                    |s: &mut State, i| s.feedback_sort(if i == 1 { Sort::Priority } else { Sort::Newest }),
                )),
        )
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .flex_wrap()
                .child(statuses)
                .child(workarounds),
        )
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
        "Automatic cleanup for {name}",
        "Corrección automática para {name}"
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
    line.child(el().grow(1.0))
        .child(
            text::clipped(th, &label, text::UI)
                .color(th.ink2)
                .min_w(0.0)
                .shrink(),
        )
        .child(
            parts::switch(th, "issue-auto", issue.automatic_cleanup)
                .label(label)
                .on_press(State::toggle_cleanup),
        )
}

/// `#12` in mono, a priority, the reporter and what else there is: a row's second line.
fn meta(th: &Theme, issue: &Summary) -> El {
    let mut line = row()
        .key("meta")
        .gap(space::X2)
        .center_y()
        .flex_wrap()
        .children(issue.cleanup.as_ref().map(|route| {
            text::line(th, route_name(th, route), text::UI_STRONG).color(
                if matches!(route, Cleanup::Activation { .. } | Cleanup::NeedsYou { .. }) {
                    th.status(theme::Status::Waiting)
                } else {
                    th.ink2
                },
            )
        }))
        .child(text::line(th, &issue.reporter, text::UI).color(th.ink3));
    // Motion (A1): another report of the same issue (dedup) ticks its count up in place.
    if issue.reports > 1 {
        line = line.child(motion::appear(
            row()
                .key("reports")
                .gap(space::X1)
                .center_y()
                .child(motion::count(
                    th,
                    format!("issue-{}-reports", issue.seq),
                    issue.reports,
                    text::UI,
                    th.ink2,
                ))
                .child(text::line(th, th.tr("reports"), text::UI).color(th.ink2)),
        ));
    }
    if issue.has_workaround {
        line = line.child(
            row()
                .key("workaround")
                .gap(space::X1)
                .center_y()
                .child(icon::small(&icon::CORNER_DOWN_RIGHT, th.ink2))
                .child(text::line(th, th.tr("Workaround"), text::UI).color(th.ink2)),
        );
    }
    if issue.comments > 0 {
        line = line.child(
            text::line(
                th,
                if issue.comments == 1 {
                    th.tr("1 comment").to_owned()
                } else {
                    localized!(th, "{} comments", "{} comentarios", issue.comments)
                },
                text::UI,
            )
            .color(th.ink3),
        );
    }
    line.children(
        issue
            .tags
            .iter()
            .map(|tag| parts::chip(th, tag, true, Look::Rest)),
    )
}

fn issue_row(s: &State, th: &Theme, issue: &Summary) -> El {
    let seq = issue.seq;
    let when = crate::machines::ago(s.language(), s.sidebar.now(), issue.updated);
    let head = row()
        .w_full()
        .gap(space::X2)
        .center_y()
        .child(
            text::line(th, format!("#{seq}"), text::CODE)
                .color(th.ink3)
                .min_w(36.0),
        )
        .child(parts::mark(th, route_mark(issue)))
        .child(text::line(th, format!("P{}", issue.priority), text::CODE).color(th.ink2))
        .child(
            text::clipped(th, &issue.title, text::UI_STRONG)
                .color(th.ink)
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(text::line(th, when, text::FIGURE).color(th.ink3));
    let base = col()
        .key(format!("issue-{seq}"))
        .role("button")
        .label(format!("#{seq} {}", issue.title))
        .focusable(true)
        .hit()
        .w_full()
        .px(space::X3)
        .py(space::X3)
        .gap(space::X1)
        .border_sides(glass::BOTTOM, th.line)
        .child(head)
        .child(meta(th, issue).pl(36.0 + space::X2));
    // Motion (A1): a row arriving (a new issue, a filter let go) unfolds into the room the rows
    // below make for it, never over them; one leaving folds shut. Rows that stay move as one.
    motion::unfold(motion::hover(base, th.hover)).on_press(move |s: &mut State| s.open_feedback_issue(seq))
}

fn list(s: &State, th: &Theme) -> El {
    let mut out = col()
        .key("issues-list")
        .w_full()
        .px(space::X5)
        .py(space::X5)
        .gap(space::X3)
        .child(filters(s, th));
    if let Some(error) = &s.feedback.error {
        out = out.child(failure(th, "issues-error", error));
    }
    let Some(page) = &s.feedback.page else {
        return out.child(text::line(th, th.tr("Asking the construct"), text::UI).color(th.ink3));
    };
    if page.issues.is_empty() {
        let line = if page.stats.open + page.stats.closed == 0 {
            th.tr("No issues yet. Agents file one when something outside their task gets in the way.")
        } else {
            th.tr("No issues match.")
        };
        return out.child(text::para(th, line, text::UI).key("issues-empty").color(th.ink3));
    }
    out.child(
        col()
            .key("issues-rows")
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

// The side panel

fn section(th: &Theme, key: &str, heading: &str, rows: Vec<El>) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .gap(space::X2)
        .pb(space::X4)
        .child(text::label(th, heading).color(th.ink3))
        .children(rows)
}

fn meter_row(th: &Theme, key: String, name: &str, n: u32, total: u32) -> El {
    col()
        .key(key.clone())
        .w_full()
        .gap(space::X1)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text::clipped(th, name, text::UI)
                        .color(th.ink2)
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(motion::count(th, format!("{key}-n"), n, text::FIGURE, th.ink)),
        )
        .child(parts::level_meter(
            th,
            u64::from(n),
            u64::from(total.max(1)),
            th.ink2,
        ))
}

fn side(th: &Theme, stats: &Stats) -> El {
    let machines = stats.by_machine.len();
    let share = (stats.with_workaround * 100).checked_div(stats.open).unwrap_or(0);
    let reports =
        section(
            th,
            "issues-race",
            th.tr("Reports"),
            std::iter::once(
                text::para(
                    th,
                    localized!(
                        th,
                        "{} reports from {} machines",
                        "{} reportes de {} equipos",
                        stats.reports,
                        machines
                    ),
                    text::UI,
                )
                .color(th.ink3),
            )
            .chain(
                stats.by_model.iter().take(6).map(|(model, n)| {
                    meter_row(th, format!("issues-model-{model}"), model, *n, stats.reports)
                }),
            )
            .chain(std::iter::once(
                row()
                    .key("issues-workaround-share")
                    .gap(space::X2)
                    .center_y()
                    .child(icon::small(&icon::CORNER_DOWN_RIGHT, th.ink2))
                    .child(text::line(th, format!("{share}%"), text::FIGURE).color(th.ink))
                    .child(text::line(th, th.tr("included a workaround"), text::UI).color(th.ink3)),
            ))
            .collect(),
        );
    let machines_section = section(
        th,
        "issues-machines",
        th.tr("Machines"),
        stats
            .by_machine
            .iter()
            .take(6)
            .map(|(machine, n)| {
                meter_row(
                    th,
                    format!("issues-machine-{machine}"),
                    machine,
                    *n,
                    stats.reports,
                )
            })
            .collect(),
    );
    let priorities = section(
        th,
        "issues-priorities",
        th.tr("Priority"),
        stats
            .priorities
            .iter()
            .enumerate()
            .map(|(p, n)| {
                row()
                    .key(format!("issues-priority-{p}"))
                    .w_full()
                    .gap(space::X2)
                    .center_y()
                    .child(text::line(th, format!("P{p}"), text::CODE).color(th.ink2))
                    .child(
                        text::line(th, th.tr(priority_name(p as u8)), text::UI)
                            .color(th.ink3)
                            .grow(1.0),
                    )
                    .child(text::line(th, n.to_string(), text::FIGURE).color(if *n > 0 {
                        th.ink
                    } else {
                        th.ink3
                    }))
            })
            .collect(),
    );
    let tags = section(
        th,
        "issues-tags",
        th.tr("Tags"),
        vec![
            row().w_full().gap(space::X1).flex_wrap().children(
                stats
                    .tags
                    .iter()
                    .take(16)
                    .map(|(tag, n)| parts::chip(th, &format!("{tag} {n}"), true, Look::Rest)),
            ),
        ],
    );
    col()
        .key("issues-side")
        .w(SIDE)
        .h_full()
        .border_sides(glass::LEFT, th.line)
        .child(
            col()
                .key("issues-side-scroll")
                .w_full()
                .grow(1.0)
                .h(0.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(
                    col()
                        .w_full()
                        .px(space::X5)
                        .py(space::X5)
                        .child(reports)
                        .child(machines_section)
                        .child(priorities)
                        .children((!stats.tags.is_empty()).then_some(tags)),
                ),
        )
}

// One issue's page

fn block(th: &Theme, key: &str, heading: &str, body: &str, mono: bool) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .gap(space::X1)
        .child(text::label(th, heading).color(th.ink3))
        .child(
            text::para(th, body, if mono { text::CODE } else { text::READ })
                .color(th.ink)
                .w_full(),
        )
}

fn report_row(s: &State, th: &Theme, n: usize, report: &Report) -> El {
    let thread = report.thread.clone();
    // Where it was: the branch and revision first, then the folder, each on its own line.
    let at = report
        .checkout
        .as_ref()
        .and_then(|c| match (&c.branch, &c.revision) {
            (Some(branch), Some(revision)) => Some(format!("{branch} at {revision}")),
            (Some(branch), None) => Some(branch.clone()),
            (None, Some(revision)) => Some(revision.clone()),
            (None, None) => None,
        });
    let folder = report.checkout.as_ref().map(|c| c.workspace.clone());
    row()
        .key(format!("issue-report-{n}"))
        .w_full()
        .py(space::X2)
        .gap(space::X3)
        .center_y()
        .border_sides(glass::BOTTOM, th.line)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .gap(space::X2)
                        .center_y()
                        .child(text::line(th, report.who(), text::UI_STRONG).color(th.ink))
                        .children(report.workaround.then(|| {
                            row()
                                .gap(space::X1)
                                .center_y()
                                .child(icon::small(&icon::CORNER_DOWN_RIGHT, th.ink2))
                                .child(text::line(th, th.tr("Workaround"), text::UI).color(th.ink2))
                        })),
                )
                .child(text::clipped(th, &report.health, text::UI).color(th.ink3))
                .children(at.map(|line| text::clipped(th, line, text::CODE).color(th.ink2)))
                .children(folder.map(|line| text::clipped(th, line, text::CODE).color(th.ink3))),
        )
        .child(
            text::line(
                th,
                crate::machines::ago(s.language(), s.sidebar.now(), report.at),
                text::FIGURE,
            )
            .color(th.ink3),
        )
        .child(
            theme::button(
                th,
                &format!("issue-report-{n}-thread"),
                th.tr("Open thread"),
                Tone::Secondary,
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
        None => theme::button(th, "issue-make-task", th.tr("Make a task"), Tone::Secondary)
            .on_press(State::make_feedback_task),
        Some(task) => {
            let mut out = row()
                .key("issue-task")
                .gap(space::X2)
                .center_y()
                .child(text::line(th, th.tr("Board task"), text::UI).color(th.ink3))
                .child(text::line(th, format!("#{}", task.seq), text::CODE).color(th.ink2));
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

fn issue_page(s: &State, th: &Theme, issue: &Issue) -> El {
    let summary = &issue.summary;
    let status_on = Status::ALL
        .iter()
        .position(|status| *status == summary.status)
        .unwrap_or(0);
    let status_names: Vec<&str> = Status::ALL
        .iter()
        .map(|status| th.tr(status_name(*status)))
        .collect();
    let priorities = ["P0", "P1", "P2", "P3"];
    let state = summary.cleanup.as_ref().map_or_else(
        || th.tr(status_name(summary.status)).to_owned(),
        |route| route_name(th, route),
    );
    let mut page = col()
        .key(format!("issue-page-{}", summary.seq))
        .w_full()
        .max_w(PAGE)
        .px(space::X5)
        .py(space::X5)
        .gap(space::X4)
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(
                    parts::icon_button(th, &icon::UNDO_2, th.tr("Back to issues"))
                        .key("issue-back")
                        .on_press(State::close_feedback_issue),
                )
                .child(text::line(th, format!("#{}", summary.seq), text::CODE).color(th.ink3))
                // Motion (A1): a triaged status replaces the last in place.
                .child(motion::swap(
                    "issue-state",
                    &state,
                    row().child(parts::state(th, route_mark(summary), &state)),
                )),
        )
        .child(
            text::para(th, &summary.title, text::READ_STRONG)
                .key("issue-title")
                .color(th.ink),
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
    let triage = col()
        .key("issue-triage")
        .w_full()
        .gap(space::X2)
        .child(
            row()
                .key("issue-status-row")
                .w_full()
                .gap(space::X3)
                .center_y()
                .flex_wrap()
                .child(parts::segmented_on(
                    th,
                    "issue-status",
                    &status_names,
                    status_on,
                    |s: &mut State, i| {
                        s.triage_feedback(Triage {
                            status: Some(Status::ALL[i]),
                            ..Triage::default()
                        })
                    },
                ))
                .child(el().grow(1.0))
                // Motion (A1): Make a task becoming "Board task #N" is the control changing form:
                // the old clears and the new fades in where it stood, never through each other.
                .child(motion::screen(
                    row()
                        .key(format!("issue-task-control.{}", summary_task_form(issue)))
                        .child(task_control(th, issue)),
                )),
        )
        .child(
            row()
                .w_full()
                .gap(space::X3)
                .center_y()
                .child(parts::segmented_on(
                    th,
                    "issue-priority",
                    &priorities,
                    usize::from(summary.priority.min(3)),
                    |s: &mut State, i| {
                        s.triage_feedback(Triage {
                            priority: Some(i as u8),
                            ..Triage::default()
                        })
                    },
                ))
                .child(
                    field(
                        th,
                        "issue-tags",
                        th.tr("Tags"),
                        &s.feedback.tags,
                        th.tr("Tags, separated by commas"),
                        tags_seat,
                        State::save_feedback_tags,
                    )
                    .grow(1.0)
                    .shrink(),
                ),
        );
    page = page
        .child(cleanup_control(s, th, summary))
        .child(triage)
        .child(block(
            th,
            "issue-intent",
            th.tr("What it was doing"),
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
                text::label(
                    th,
                    localized!(th, "Reports ({})", "Reportes ({})", summary.reports),
                )
                .color(th.ink3),
            )
            .children(
                issue
                    .filed
                    .iter()
                    .enumerate()
                    .map(|(n, report)| report_row(s, th, n, report)),
            ),
    );
    page.child(
        col()
            .key("issue-comments")
            .w_full()
            .gap(space::X2)
            .child(text::label(th, th.tr("Comments")).color(th.ink3))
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
                row()
                    .w_full()
                    .gap(space::X2)
                    .center_y()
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
                        .grow(1.0)
                        .shrink(),
                    )
                    .child(
                        theme::button(th, "issue-comment-send", th.tr("Comment"), Tone::Secondary)
                            .on_press(State::comment_feedback),
                    ),
            ),
    )
}
