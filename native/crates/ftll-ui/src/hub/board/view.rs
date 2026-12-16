//! The Board tab: a toolbar (Tasks or Posts, and the sort), the filters as pills with their counts
//! (status and labels for tasks, channels for posts), one page of rows, and a pager. Pressing a
//! task opens its detail in place: what it depends on and what waits on it, who holds it and until
//! when, and its review. Amber only for what waits on you: a review round past the cap, a question
//! no agent was asked.

use crate::i18n::Translate;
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

/// The tab's measure: rows read as a list, not a spreadsheet.
const WIDTH: f32 = 760.0;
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
    let sort = (b.tab == Tab::Tasks).then(|| {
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
        .pb(space::X3)
        .border_sides(glass::BOTTOM, th.line)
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
    board_row(
        th,
        &format!("board-post-{}", post.id),
        &first,
        post.waiting.then_some(Status::Waiting),
        text::caption(th, meta.join(" · ")).color(if post.waiting { th.ink2 } else { th.ink3 }),
        Some(ago(now, post.at)),
    )
    .label(format!("{}: {first}", post.author))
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
fn detail(th: &Theme, d: &TaskDetail, now: i64) -> El {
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
        text::para(th, format!("#{} {}", task.seq, task.title), text::TITLE)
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
    if let Some(review) = task.review.as_ref().filter(|r| r.waiting) {
        let ask = review.ask;
        body.push(
            // Waiting on you looks the same everywhere: the approval's bracketed card.
            motion::unfold(crate::approvals::waiting_request(th, "board-grant-card".into()))
            .child(
                text::para(
                    th,
                    localized!(th, "It has had {} review rounds, its cap. Its worker wants one more, and only you can grant it.", "Se alcanzó el límite de {} rondas de revisión. El agente pide una más y solo tú puedes autorizarla.",
                        review.round
                    ),
                    text::UI,
                )
                .color(th.ink),
            )
            .child(
                row().gap(space::X2).child(
                    theme::button(th, "board-grant", th.tr("Grant another round"), Tone::Primary)
                        .on_press(move |s: &mut State| s.board_grant(seq, ask)),
                ),
            ),
        );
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

/// The Board with nothing on it: what it is, and where work comes from.
fn empty(th: &Theme) -> El {
    crate::hub::overview::empty_tab(
        th,
        th.tr("No tasks yet"),
        th.tr("Ask the orchestrator to turn your goal into tasks."),
        "board-to-chat",
        |s| s.show_board(false),
    )
    .pt(space::X1)
    .px(space::X1)
    .key("board-empty")
}

/// The Board tab of `project`'s swarm.
pub fn view(s: &State, th: &Theme, _project: &ProjectId) -> El {
    let now = s.sidebar.now();
    // Keep the list visible until the requested detail arrives.
    let page_key = match (s.board_page().and_then(|p| p.detail.as_ref()), s.hub.board.open) {
        (Some(d), Some(open)) if d.task.seq == open => format!("board-column-task-{open}"),
        _ => "board-column".to_owned(),
    };
    let content: Vec<El> = match s.board_page() {
        None => vec![quiet(th, th.tr("Opening the Board."))],
        Some(page) if page.counts.is_empty() && page.view.tab == Tab::Tasks => vec![empty(th)],
        Some(page) => {
            match (&page.detail, s.hub.board.open) {
                (Some(d), Some(open)) if d.task.seq == open && page.view.tab == Tab::Tasks => {
                    vec![detail(th, d, now)]
                }
                _ => {
                    let rows: Vec<El> = match page.view.tab {
                        // Motion (A1): a task or post the commander adds rises in; one that leaves the
                        // view fades as the rest close up, and one that moves slides to its place.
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
                .max_w(WIDTH)
                .px(space::X5)
                .pt(space::X4)
                .pb(space::X6)
                .gap(space::X4)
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
