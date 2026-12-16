//! The Board tab: a toolbar (Tasks or Posts, and the sort), the filters as pills with their counts
//! (status and labels for tasks, channels for posts), one page of rows, and a pager. Pressing a
//! task opens its detail in place: what it depends on and what waits on it, who holds it and until
//! when, and its review. Amber only for what waits on you: a review round past the cap, a question
//! no agent was asked.

use crate::i18n::Translate;
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::ProjectId;
use ftll_protocol::hub::board::{
    BoardPage, LinkedArtifact, Post, PostKind, Sort, Tab, Task, TaskDetail, TaskRef, TaskStatus,
};
use rune::{El, ScrollSpec, col, el, row};

use crate::app::State;
use crate::hub::overview::{ago, heading, quiet};
use crate::theme::parts::Tone;
use crate::theme::{self, Status, Theme, glass, icon, motion, parts, size, space, text};

/// A Board row: the sidebar's two-line anatomy, aligned as a family of its own.
fn board_row(th: &Theme, key: &str, title: &str, mark: Option<Status>, meta: El, tail: Option<String>) -> El {
    parts::two_line_row(th, key, title, mark, meta, tail)
        .trace_name(ftll_design::audit::render::BOARD_ROW_TRACE)
}

/// The same reading width as the other workspace tabs.
const WIDTH: f32 = 940.;
/// Label pills shown before the rest are left to the agents' filters.
const FACETS: usize = 12;

/// Beside the page's tabs: a mark when something on the Board waits on you. The number is the
/// swarm's, in its row and the Inbox; this says where to look.
pub fn waiting(s: &State, th: &Theme) -> Option<El> {
    let project = s.hub.open.as_ref()?;
    let waiting = s.hub_of(project).map_or(0, |hub| hub.board.waiting);
    (waiting > 0).then(|| {
        row()
            .key("board-waiting")
            .role("status")
            .label(th.tr("Something on the Board waits on you"))
            .ml(space::X2)
            .center_y()
            .child(parts::mark(th, Status::Waiting))
    })
}

/// A task's status in one mark and word. A review past its cap waits on you.
pub fn status_of(task: &Task) -> (Status, &'static str) {
    if task.review.as_ref().is_some_and(|r| r.waiting) {
        return (Status::Waiting, "waits on your grant");
    }
    match task.status {
        TaskStatus::Todo if task.blocked => (Status::Offline, "blocked"),
        TaskStatus::Todo => (Status::Idle, "to do"),
        TaskStatus::InProgress => (Status::Running, "in progress"),
        TaskStatus::InReview => (Status::Idle, "in review"),
        TaskStatus::Done => (Status::Done, "done"),
        TaskStatus::Cancelled => (Status::Offline, "cancelled"),
    }
}

fn priority_word(p: u8) -> &'static str {
    match p {
        0 => "urgent",
        1 => "high",
        2 => "normal",
        _ => "low",
    }
}

fn status_word(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Todo => "To do",
        TaskStatus::InProgress => "In progress",
        TaskStatus::InReview => "In review",
        TaskStatus::Done => "Done",
        TaskStatus::Cancelled => "Cancelled",
    }
}

fn kind_word(kind: PostKind) -> &'static str {
    match kind {
        PostKind::Note => "Note",
        PostKind::Status => "Status",
        PostKind::Decision => "Decision",
        PostKind::Handoff => "Handoff",
        PostKind::Question => "Question",
        PostKind::Review => "Review",
    }
}

/// A filter pill: its name and count, filled when on.
fn pill(th: &Theme, key: String, name: &str, count: Option<u32>, on: bool) -> El {
    // A filter is a hairline key; one that is on stays down.
    let p = parts::hairline_key(th, row())
        .key(key)
        .role("checkbox")
        .label(name.to_owned())
        .checked(on)
        .focusable(true)
        .hit()
        .h(size::CONTROL)
        .px(space::X3)
        .gap(space::X2)
        .center();
    let p = if on {
        parts::key_open(th, p, true)
    } else {
        motion::hover(p, th.hover)
    };
    p.child(
        text::line(th, name, if on { text::UI_STRONG } else { text::UI }).color(if on {
            th.ink
        } else {
            th.ink2
        }),
    )
    .children(count.map(|n| text::figure(th, fmt_count(n)).color(th.ink3)))
}

fn toolbar(s: &State, th: &Theme) -> El {
    let b = &s.hub.board;
    let tab = parts::segmented_on(
        th,
        "board-view",
        &[th.tr("Tasks"), th.tr("Posts")],
        usize::from(b.tab == Tab::Posts),
        |s: &mut State, i| s.board_tab(if i == 1 { Tab::Posts } else { Tab::Tasks }),
    );
    let sort =
        (b.tab == Tab::Tasks && s.board_page().is_some_and(|page| !page.counts.is_empty())).then(|| {
            let at = Sort::ALL.iter().position(|x| *x == b.sort).unwrap_or(0);
            parts::segmented_on(
                th,
                "board-sort",
                &[th.tr("Priority"), th.tr("Newest"), th.tr("Updated")],
                at,
                |s: &mut State, i| s.board_sort(Sort::ALL[i]),
            )
        });
    row()
        .key("board-toolbar")
        .w_full()
        .gap(space::X3)
        .center_y()
        .child(row().child(tab))
        .child(el().grow(1.0))
        .children(sort.map(|sort| row().child(sort)))
}

fn filters(s: &State, th: &Theme, page: &BoardPage) -> El {
    let b = &s.hub.board;
    let mut pills: Vec<El> = Vec::new();
    match b.tab {
        Tab::Tasks => {
            let all: u32 = page.counts.iter().map(|(_, n)| n).sum();
            pills.push(
                pill(
                    th,
                    "board-status-all".into(),
                    th.tr("All"),
                    Some(all),
                    b.status.is_none(),
                )
                .on_press(|s: &mut State| s.board_status(None)),
            );
            for status in TaskStatus::ALL {
                let n = page
                    .counts
                    .iter()
                    .find(|(k, _)| *k == status)
                    .map_or(0, |(_, n)| *n);
                if n == 0 && b.status != Some(status) {
                    continue;
                }
                pills.push(
                    pill(
                        th,
                        format!("board-status-{}", status.name()),
                        th.tr(status_word(status)),
                        Some(n),
                        b.status == Some(status),
                    )
                    .on_press(move |s: &mut State| s.board_status(Some(status))),
                );
            }
        }
        Tab::Posts => {
            pills.push(
                pill(
                    th,
                    "board-channel-all".into(),
                    th.tr("All channels"),
                    None,
                    b.channel.is_none(),
                )
                .on_press(|s: &mut State| s.board_channel(None)),
            );
            for channel in &page.channels {
                let on = b.channel.as_ref() == Some(channel);
                let pick = channel.clone();
                pills.push(
                    pill(
                        th,
                        format!("board-channel-{channel}"),
                        &format!("#{channel}"),
                        None,
                        on,
                    )
                    .on_press(move |s: &mut State| s.board_channel(Some(pick.clone()))),
                );
            }
        }
    }
    let labels = (b.tab == Tab::Tasks && !page.labels.is_empty()).then(|| {
        row()
            .key("board-labels")
            .role("group")
            .label(th.tr("Labels"))
            .w_full()
            .gap(space::X2)
            .flex_wrap()
            .center_y()
            .child(text::figure(th, th.tr("Labels")).color(th.ink3).mr(space::X1))
            .children(page.labels.iter().take(FACETS).map(|facet| {
                let on = b.labels.contains(&facet.label);
                let label = facet.label.clone();
                pill(
                    th,
                    format!("board-label-{}", facet.label),
                    &facet.label,
                    Some(facet.count),
                    on,
                )
                .on_press(move |s: &mut State| s.board_label(label.clone()))
            }))
    });
    col()
        .key("board-filters")
        .w_full()
        .gap(space::X3)
        .child(
            row()
                .key("board-status")
                .role("group")
                .label(if b.tab == Tab::Tasks {
                    th.tr("Status")
                } else {
                    th.tr("Channels")
                })
                .w_full()
                .gap(space::X2)
                .flex_wrap()
                .children(pills),
        )
        .children(labels)
}

fn task_row(th: &Theme, task: &Task, now: i64) -> El {
    let (status, word) = status_of(task);
    let word = th.tr(word);
    let mut meta = vec![word.to_owned()];
    if let Some(lease) = &task.lease {
        let holder = if lease.title.is_empty() {
            lease.thread.to_string()
        } else {
            lease.title.clone()
        };
        meta.push(holder);
    }
    if let Some(review) = &task.review
        && task.status == TaskStatus::InReview
    {
        meta.push(localized!(
            th,
            "round {} of {}",
            "ronda {} de {}",
            review.round,
            review.cap
        ));
    }
    if task.priority < 2 {
        meta.push(th.tr(priority_word(task.priority)).to_owned());
    }
    if !task.labels.is_empty() {
        meta.push(task.labels.join(", "));
    }
    let seq = task.seq;
    let title = format!("#{} {}", task.seq, task.title);
    motion::hover(
        board_row(
            th,
            &format!("board-task-{seq}"),
            &title,
            Some(status),
            motion::words(
                th,
                text::caption(th, meta.join(" · "))
                    .key(format!("board-task-{seq}-meta.{word}"))
                    .color(if status == Status::Waiting {
                        th.ink2
                    } else {
                        th.ink3
                    }),
            ),
            Some(ago(now, task.updated_at)),
        )
        .role("button")
        .label(format!("{title}, {word}"))
        .hit(),
        th.hover,
    )
    .on_press(move |s: &mut State| s.board_open(Some(seq)))
}

/// Columns cover the current page, in the order returned by the Construct.
/// A user-selected sort or status instead uses the compact list to preserve its order.
fn columns(th: &Theme, page: &BoardPage) -> El {
    let p = palette(th);
    let mut lanes: [Vec<El>; 6] = std::array::from_fn(|_| Vec::new());
    for task in &page.tasks {
        let seq = task.seq;
        let waiting = task.review.as_ref().is_some_and(|r| r.waiting);
        let lane = match task.status {
            TaskStatus::Done => 4,
            TaskStatus::Cancelled => 5,
            _ if waiting => 2,
            TaskStatus::InReview => 2,
            TaskStatus::InProgress => 1,
            TaskStatus::Todo if task.blocked => 3,
            TaskStatus::Todo => 0,
        };
        let meta = if waiting {
            th.tr("Waiting for your grant").to_owned()
        } else if let Some(lease) = &task.lease {
            format!(
                "{} · {}",
                if lease.title.is_empty() {
                    lease.thread.as_str()
                } else {
                    &lease.title
                },
                lease.machine
            )
        } else if let Some(review) = &task.review
            && lane == 2
        {
            localized!(th, "Round {} of {}", "Ronda {} de {}", review.round, review.cap)
        } else if task.blocked {
            task.depends_on
                .iter()
                .map(|id| format!("#{id}"))
                .collect::<Vec<_>>()
                .join(" · ")
        } else if task.status.settled() {
            th.tr(status_word(task.status)).to_owned()
        } else {
            th.tr("Unassigned").to_owned()
        };
        let title = format!("#{seq} {}", task.title);
        let card = col()
            .key(format!("board-task-{seq}"))
            .role("button")
            .label(title)
            .hit()
            .focusable(true)
            .w_full()
            .pt(14.)
            .pb(16.)
            .gap(10.)
            .border_sides(glass::TOP, p.border)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(10.)
                    .child(
                        text::line(th, format!("#{seq}"), brand::geist(12., 400., 18.))
                            .color(p.muted_foreground),
                    )
                    .child(el().grow(1.))
                    .children(waiting.then(|| parts::mark(th, Status::Waiting))),
            )
            .child(text::para(th, task.title.clone(), brand::geist(16., 400., 25.)).color(p.foreground))
            .child(text::para(th, meta, brand::geist(13., 400., 20.)).color(p.muted_foreground));
        // Changing lanes gives the task a new parent. Clear its old copy
        // at once and let the rows below make room for it.
        lanes[lane].push(motion::above_controls(
            th,
            motion::hover(card, th.hover).on_press(move |s: &mut State| s.board_open(Some(seq))),
        ));
    }
    let titles = ["Ready", "Running", "Review", "Blocked", "Done", "Cancelled"];
    let mut grid = col().key("board-rows").w_full().gap(24.);
    for (index, group) in lanes.chunks_mut(3).enumerate() {
        if index > 0 && group.iter().all(Vec::is_empty) {
            continue;
        }
        let mut line = row().w_full().gap(32.).flex_wrap();
        for (i, lane) in group.iter_mut().enumerate() {
            let title = titles[index * 3 + i];
            if index > 0 && lane.is_empty() {
                continue;
            }
            line = line.child(
                col()
                    .key(format!("board-lane-{title}"))
                    .w(198.)
                    .grow(1.)
                    .shrink()
                    .min_w(0.)
                    .gap(12.)
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .child(text::line(th, th.tr(title), brand::SECTION).color(p.foreground))
                            .child(el().grow(1.))
                            .child(motion::count(
                                th,
                                format!("board-count-{title}"),
                                lane.len(),
                                brand::geist(12., 400., 18.),
                                p.muted_foreground,
                            )),
                    )
                    .children(std::mem::take(lane)),
            );
        }
        grid = grid.child(line);
    }
    grid
}

fn post_row(th: &Theme, post: &Post, now: i64) -> El {
    let first: String = post.body.lines().next().unwrap_or_default().to_owned();
    let mut meta = vec![
        th.tr(kind_word(post.kind)).to_owned(),
        post.author.clone(),
        format!("#{}", post.channel),
    ];
    if let Some(task) = post.task {
        meta.push(localized!(th, "task #{task}", "tarea #{task}"));
    }
    if post.waiting {
        meta.insert(0, th.tr("waits on you").into());
    }
    let id = post.id;
    let action = if post.waiting {
        th.tr("Reply")
    } else {
        th.tr("Open")
    };
    meta.push(ago(now, post.at));
    row()
        .w_full()
        .min_h(88.)
        .center_y()
        .gap(13.)
        .key(format!("board-post-{id}"))
        .border_sides(glass::TOP, palette(th).border)
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(3.)
                .child(text::clipped(th, first, brand::geist(15., 500., 23.)).color(th.ink))
                .child(text::clipped(th, meta.join(" · "), brand::geist(13., 400., 20.)).color(th.ink3)),
        )
        .children(post.waiting.then(|| parts::mark(th, Status::Waiting)))
        .child(
            theme::button(th, &format!("board-post-open-{id}"), action, Tone::Secondary)
                .on_press(move |s: &mut State| s.board_reply(id)),
        )
}

fn pager(th: &Theme, page: &BoardPage, shown: usize) -> El {
    let from = page.view.offset + 1;
    let to = page.view.offset + u32::try_from(shown).unwrap_or_default();
    let more = to < page.total;
    let back = page.view.offset > 0;
    let what = if page.view.tab == Tab::Tasks {
        th.tr("tasks")
    } else {
        th.tr("posts")
    };
    row()
        .key("board-pager")
        .w_full()
        .pt(space::X3)
        .gap(space::X2)
        .center_y()
        .child(
            text::figure(
                th,
                localized!(
                    th,
                    "{from}–{to} of {} {what}",
                    "{from}–{to} de {} {what}",
                    fmt_count(page.total)
                ),
            )
            .key("board-range")
            .color(th.ink3),
        )
        .child(el().grow(1.0))
        .children(back.then(|| {
            theme::button(th, "board-prev", th.tr("Previous"), Tone::Quiet)
                .on_press(|s: &mut State| s.board_page_step(false))
        }))
        .children(more.then(|| {
            theme::button(th, "board-next", th.tr("Next"), Tone::Secondary)
                .on_press(|s: &mut State| s.board_page_step(true))
        }))
}

/// `n` with thousands separated: 10,412.
pub(crate) fn fmt_count(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn related(th: &Theme, key: &str, tasks: &[TaskRef]) -> Vec<El> {
    tasks
        .iter()
        .map(|t| {
            let seq = t.seq;
            let title = format!("#{} {}", t.seq, t.title);
            let status = match t.status {
                TaskStatus::Done => Status::Done,
                TaskStatus::InProgress => Status::Running,
                TaskStatus::Cancelled => Status::Offline,
                _ => Status::Idle,
            };
            motion::hover(
                board_row(
                    th,
                    &format!("{key}-{seq}"),
                    &title,
                    Some(status),
                    text::caption(th, th.tr(status_word(t.status))).color(th.ink3),
                    None,
                )
                .role("button")
                .label(title.clone())
                .hit(),
                th.hover,
            )
            .on_press(move |s: &mut State| s.board_open(Some(seq)))
        })
        .collect()
}

/// An artifact a task links: its title and slug, opening it once it is published.
fn linked_artifact(th: &Theme, a: &LinkedArtifact) -> El {
    let key = format!("board-artifact-{}", a.slug);
    match &a.title {
        Some(title) => {
            let slug = a.slug.clone();
            motion::hover(
                board_row(
                    th,
                    &key,
                    title,
                    None,
                    text::caption(th, a.slug.clone()).color(th.ink3),
                    None,
                )
                .role("button")
                .label(localized!(
                    th,
                    "Open the artifact {title}",
                    "Abrir el artefacto {title}"
                ))
                .hit(),
                th.hover,
            )
            .on_press(move |s: &mut State| s.board_open_artifact(slug.clone()))
        }
        None => fact(th, &key, &a.slug, th.tr("Not published yet").into()),
    }
}

/// A review's pull request: "#61" with its repository, opening the link on press. A link that
/// isn't a pull request URL shows as it is.
fn pr_row(th: &Theme, url: &str) -> El {
    let (title, place) = pr_parts(url).map_or_else(
        || (th.tr("Pull request").to_owned(), url.to_owned()),
        |(repo, number)| (format!("#{number}"), repo),
    );
    let link = url.to_owned();
    motion::hover(
        fact(th, "board-review-pr", &title, place)
            .role("link")
            .focusable(true)
            .hit(),
        th.hover,
    )
    .on_press_tx(move |s: &mut State, tx: &mut rune::Tx| s.open_link(&link, tx))
}

/// `owner/repo` and the number of a `…/owner/repo/pull/N` URL.
fn pr_parts(url: &str) -> Option<(String, u64)> {
    let path = url.split("://").nth(1)?.split_once('/')?.1;
    let mut parts = path.trim_end_matches('/').split('/');
    let (owner, repo, pull, number) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    (pull == "pull" && parts.next().is_none())
        .then(|| number.parse().ok().map(|n| (format!("{owner}/{repo}"), n)))
        .flatten()
}

fn fact(th: &Theme, key: &str, title: &str, meta: String) -> El {
    let caption = motion::words(
        th,
        text::caption(th, &meta)
            .key(format!("{key}-meta.{meta}"))
            .color(th.ink3),
    );
    board_row(th, key, title, None, caption, None)
}

/// One task's detail, in place of the list.
fn detail(s: &State, th: &Theme, d: &TaskDetail, now: i64) -> El {
    let task = &d.task;
    let (status, word) = status_of(task);
    let word = th.tr(word);
    let seq = task.seq;
    let mut facts = vec![
        word.to_owned(),
        localized!(
            th,
            "{} priority",
            "prioridad {}",
            th.tr(priority_word(task.priority))
        ),
        localized!(th, "added by {}", "añadido por {}", d.creator),
    ];
    if !task.labels.is_empty() {
        facts.push(task.labels.join(", "));
    }
    let mut body: Vec<El> = vec![
        row().child(
            theme::button(th, "board-back", th.tr("All tasks"), Tone::Quiet)
                .on_press(|s: &mut State| s.board_open(None)),
        ),
        text::para(
            th,
            format!("#{} {}", task.seq, task.title),
            brand::geist(24., 480., 36.),
        )
        .key("board-detail-title")
        .color(th.ink),
        row()
            .key("board-detail-facts")
            .gap(space::X2)
            .center_y()
            // Not started draws no mark, as in the rows (`parts::two_line_row`).
            .children((status != Status::Idle).then(|| parts::mark(th, status)))
            .child(motion::words(
                th,
                text::caption(th, facts.join(" · "))
                    .key(format!("board-status.{word}"))
                    .color(th.ink2)
                    .shrink(),
            )),
    ];
    // Clear the review actions together before the description moves up.
    let mut review_area = col().key("board-review-area").w_full().gap(space::X3);
    if let Some(review) = task.review.as_ref().filter(|r| r.waiting) {
        let ask = review.ask;
        let round = review.round + 1;
        review_area = review_area.child(
            row()
                .w_full()
                .gap(14.)
                .center_y()
                .py(18.)
                .border_sides([1., 0., 1., 0.], palette(th).border)
                .key("board-grant-card")
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .min_w(0.)
                        .gap(3.)
                        .child(
                            text::line(
                                th,
                                localized!(
                                    th,
                                    "Round {round} needs your grant",
                                    "La ronda {round} necesita autorización"
                                ),
                                brand::geist(15., 510., 23.),
                            )
                            .color(th.ink),
                        )
                        .child(
                            text::para(
                                th,
                                d.result
                                    .as_deref()
                                    .and_then(|text| text.lines().next())
                                    .filter(|line| !line.trim().is_empty())
                                    .map(|line| line.chars().take(140).collect::<String>())
                                    .unwrap_or_else(|| {
                                        th.tr("The worker needs permission for one more review round.")
                                            .to_owned()
                                    }),
                                brand::geist(14., 400., 21.),
                            )
                            .color(th.ink3),
                        ),
                )
                .child(
                    theme::button(th, "board-grant", th.tr("Grant"), Tone::Primary)
                        .disabled(super::write::busy(s))
                        .on_press(move |s: &mut State| s.board_grant(seq, ask)),
                ),
        );
    }
    if let Some(compose) = super::write::review(s, th, task) {
        let project = s
            .hub
            .board
            .project
            .as_ref()
            .map(|id| crate::hub::project_name(s, id))
            .unwrap_or_default();
        let mut summary = col().w_full();
        for (title, value) in [
            (
                th.tr("Holder"),
                task.lease
                    .as_ref()
                    .map(|l| {
                        if l.title.is_empty() {
                            l.thread.to_string()
                        } else {
                            l.title.clone()
                        }
                    })
                    .unwrap_or_else(|| th.tr("Unassigned").to_owned()),
            ),
            (th.tr("Project"), project),
            (
                th.tr("Changes"),
                task.review
                    .as_ref()
                    .and_then(|r| r.head.clone().or_else(|| r.branch.clone()))
                    .unwrap_or_else(|| th.tr("No linked branch").to_owned()),
            ),
        ] {
            summary = summary.child(
                row()
                    .w_full()
                    .gap(12.)
                    .min_h(46.)
                    .center_y()
                    .border_sides(glass::TOP, palette(th).border)
                    .child(text::line(th, title, brand::geist(14., 400., 21.)).color(th.ink3))
                    .child(el().grow(1.))
                    .child(
                        text::clipped(th, value, brand::geist(13., 400., 20.))
                            .shrink()
                            .color(th.ink),
                    ),
            );
        }
        body.push(motion::above_controls(
            th,
            review_area.child(summary).child(compose),
        ));
    }
    body.push(if d.body.trim().is_empty() {
        text::para(th, th.tr("No description."), text::READ)
            .key("board-detail-body")
            .color(th.ink3)
    } else {
        // Agents write Markdown: the transcript's renderer, memoized on the text and the theme.
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (theme::key(th), seq, &d.body).hash(&mut hasher);
        let (theme, src) = (*th, d.body.clone());
        col().key("board-detail-body").w_full().child(rune::memo(
            "board-detail-md",
            hasher.finish(),
            move || crate::thread::markdown::view(&theme, &src, false, None),
        ))
    });
    let mut sections: Vec<El> = Vec::new();
    sections.push(heading(th, "board-holder", &icon::BOT, th.tr("Lease"), None));
    sections.push(match &task.lease {
        Some(lease) => {
            let holder = if lease.title.is_empty() {
                localized!(th, "Thread {}", "Hilo {}", lease.thread)
            } else {
                lease.title.clone()
            };
            let left = (lease.until - now).max(0) / 60_000;
            fact(
                th,
                "board-lease",
                &holder,
                localized!(
                    th,
                    "on {} · {left}m left on its lease",
                    "en {} · quedan {left} min de reserva",
                    lease.machine
                ),
            )
        }
        None => quiet(th, th.tr("No one holds it.")),
    });
    if let Some(review) = &task.review {
        sections.push(heading(
            th,
            "board-review",
            &icon::FILE_DIFF,
            th.tr("Review"),
            None,
        ));
        sections.push(fact(
            th,
            "board-review-round",
            &localized!(th, "Round {} of {}", "Ronda {} de {}", review.round, review.cap),
            [
                review.branch.clone(),
                review.head.as_ref().map(|h| h.chars().take(10).collect()),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · "),
        ));
        if let Some(pr) = &review.pr {
            sections.push(pr_row(th, pr));
        }
    }
    sections.push(heading(
        th,
        "board-deps",
        &icon::CLOCK,
        th.tr("Depends on"),
        Some(d.depends_on.len()),
    ));
    if d.depends_on.is_empty() {
        sections.push(quiet(th, th.tr("Nothing.")));
    }
    sections.extend(related(th, "board-dep", &d.depends_on));
    if !d.dependents.is_empty() {
        sections.push(heading(
            th,
            "board-blocks",
            &icon::CLOCK,
            th.tr("Waiting on it"),
            Some(d.dependents.len()),
        ));
        sections.extend(related(th, "board-dependent", &d.dependents));
    }
    // S5: the artifacts it links; a published one opens in the Artifacts tab.
    if !d.artifacts.is_empty() {
        sections.push(heading(
            th,
            "board-artifacts",
            &icon::FILE_TEXT,
            th.tr("Artifacts"),
            Some(d.artifacts.len()),
        ));
        sections.extend(d.artifacts.iter().map(|a| linked_artifact(th, a)));
    }
    if let Some(result) = d.result.as_ref().filter(|r| !r.trim().is_empty()) {
        sections.push(heading(
            th,
            "board-result",
            &icon::BOT,
            th.tr("Last report"),
            None,
        ));
        sections.push(
            text::para(th, result.clone(), text::READ)
                .key("board-result-text")
                .color(th.ink2)
                .px(space::X2),
        );
    }
    // A person moves it by hand: cancel what is open, reopen what settled.
    let actions = match task.status {
        TaskStatus::Done | TaskStatus::Cancelled => Some(
            theme::button(th, "board-reopen", th.tr("Reopen"), Tone::Secondary)
                .on_press(move |s: &mut State| s.board_set_status(seq, TaskStatus::Todo)),
        ),
        _ => Some(
            theme::button(th, "board-cancel", th.tr("Cancel task"), Tone::Quiet)
                .on_press(move |s: &mut State| s.board_set_status(seq, TaskStatus::Cancelled)),
        ),
    };
    col()
        .key("board-detail")
        .w_full()
        .gap(space::X3)
        .children(body)
        .child(col().key("board-sections").w_full().children(sections))
        .children(actions.map(|a| row().pt(space::X3).child(a)))
}

fn new_task(th: &Theme) -> El {
    theme::button(th, "board-new-task", th.tr("New task"), Tone::Primary).on_press(State::board_new_task)
}

fn empty(th: &Theme, active: bool) -> El {
    col()
        .key("board-empty")
        .w_full()
        .grow(1.)
        .h(0.)
        .center()
        .gap(16.)
        .pb(40.)
        .child(text::line(th, th.tr("No tasks on the board"), brand::geist(30., 480., 45.)).color(th.ink))
        .child(
            text::para(
                th,
                if active {
                    th.tr("Create a task or ask the swarm to split up the work.")
                } else {
                    th.tr("Create a task to track work in this project.")
                },
                brand::geist(15., 400., 23.),
            )
            .color(th.ink3),
        )
        .child(row().gap(12.).child(new_task(th)).children(active.then(|| {
            theme::button(th, "board-to-chat", th.tr("Ask the swarm"), Tone::Quiet).on_press(
                |s: &mut State| {
                    if s.open_captain_page().is_some() {
                        s.captain_tab(crate::captains::Tab::Chat);
                    } else {
                        s.show_board(false);
                        s.open_chat();
                    }
                },
            )
        })))
}

fn header(s: &State, th: &Theme, project: &ProjectId) -> El {
    let mut name = crate::hub::project_name(s, project);
    if let Some(swarm) = s.open_captain_page() {
        name.push_str(" / ");
        name.push_str(&swarm.name);
    }
    let action = if s.hub.board.tab == Tab::Tasks {
        new_task(th)
    } else {
        theme::button(th, "board-new-post", th.tr("New post"), Tone::Primary).on_press(State::board_new_post)
    };
    crate::hub::memory::reader_head(th, th.tr("Board"), name, Some(action))
}

/// The Board tab of `project`'s swarm.
pub fn view(s: &State, th: &Theme, project: &ProjectId) -> El {
    let now = s.sidebar.now();
    if s.board_page()
        .is_some_and(|p| p.counts.is_empty() && p.view.tab == Tab::Tasks && s.hub.board.tab == Tab::Tasks)
    {
        return col()
            .key("board")
            .w_full()
            .grow(1.)
            .h(0.)
            .px(38.)
            .pt(16.)
            .child(toolbar(s, th))
            .child(empty(
                th,
                s.open_captain_page().is_some() || s.hub_of(project).is_some_and(|h| h.enabled),
            ));
    }
    // Keep the list visible until the requested detail arrives.
    let page_key = match (s.board_page().and_then(|p| p.detail.as_ref()), s.hub.board.open) {
        (Some(d), Some(open)) if d.task.seq == open => format!("board-column-task-{open}"),
        _ => "board-column".to_owned(),
    };
    let content: Vec<El> = match s.board_page() {
        None => vec![quiet(th, th.tr("Opening the Board."))],
        Some(page) => {
            match (&page.detail, s.hub.board.open) {
                (Some(d), Some(open)) if d.task.seq == open && page.view.tab == Tab::Tasks => {
                    vec![detail(s, th, d, now)]
                }
                _ if page.view.tab == Tab::Tasks
                    && !page.tasks.is_empty()
                    && page.view.sort == Sort::Priority
                    && page.view.status.is_none() =>
                {
                    vec![
                        toolbar(s, th),
                        filters(s, th, page),
                        columns(th, page),
                        pager(th, page, page.tasks.len()),
                    ]
                }
                _ => {
                    let rows: Vec<El> = match page.view.tab {
                        // New rows rise in as the others move into place.
                        Tab::Tasks => page
                            .tasks
                            .iter()
                            .map(|t| motion::enter(task_row(th, t, now)))
                            .collect(),
                        Tab::Posts => page
                            .posts
                            .iter()
                            .map(|p| motion::enter(post_row(th, p, now)))
                            .collect(),
                    };
                    let shown = rows.len();
                    let list = if rows.is_empty() {
                        quiet(
                            th,
                            if page.view.tab == Tab::Tasks {
                                th.tr("No task matches these filters.")
                            } else {
                                th.tr("No posts yet. Agents post notes, decisions and questions here as they work.")
                            },
                        )
                    } else {
                        col().key("board-rows").w_full().children(rows)
                    };
                    vec![
                        toolbar(s, th),
                        filters(s, th, page),
                        list,
                        if shown > 0 { pager(th, page, shown) } else { el() },
                    ]
                }
            }
        }
    };
    col()
        .key("board")
        .role("region")
        .label(th.tr("Board"))
        .w_full()
        .grow(1.0)
        .shrink()
        .h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            motion::page(th, col())
                .key(page_key)
                .w_full()
                .max_w(WIDTH + 76.)
                .px(38.)
                .pb(space::X6)
                .gap(space::X4)
                .child(header(s, th, project))
                .children(content),
        )
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_pull_request_link_reads_as_its_number_and_repository() {
        assert_eq!(
            super::pr_parts("https://github.com/dan-myles/ftll/pull/61"),
            Some(("dan-myles/ftll".into(), 61))
        );
        assert_eq!(
            super::pr_parts("https://github.com/dan-myles/ftll/issues/61"),
            None
        );
        assert_eq!(super::pr_parts("not a link"), None);
    }
}
