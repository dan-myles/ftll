//! How the Issues half of the screen draws: the list column (filters, search, two-line rows) and
//! the open issue's page: its header with Start a thread, close and reopen, labels and assignees,
//! the threads working on it, the description, the comments and a comment field. Every value
//! comes from the design tokens.

use crate::i18n::Translate;
use ftll_protocol::issues::{Filter, IssueState, Reason};
use rune::{El, ScrollSpec, Tx, col, el, row, text_input};

use super::view::{action, fact, line_field, note};
use crate::app::State;
use crate::theme::parts::{self, Tone};
use crate::theme::{Status, Theme, glass, icon, motion, radius, size, space, text};

const PAGE: f32 = 760.0;

fn query_seat(s: &mut State) -> &mut rune::TextEdit {
    &mut s.pulls.issues.query
}

fn reply_seat(s: &mut State) -> &mut rune::TextEdit {
    &mut s.pulls.issues.reply
}

fn label_seat(s: &mut State) -> &mut rune::TextEdit {
    &mut s.pulls.issues.label
}

fn assignee_seat(s: &mut State) -> &mut rune::TextEdit {
    &mut s.pulls.issues.assignee
}

fn state_word(state: IssueState) -> &'static str {
    match state {
        IssueState::Open => "Open",
        IssueState::Completed => "Closed",
        IssueState::NotPlanned => "Not planned",
    }
}

/// The issues half, filling the main column.
pub fn view(s: &State, th: &Theme) -> El {
    row()
        .key("issues")
        .role("main")
        .label(th.tr("Issues"))
        .grow(1.0)
        .shrink()
        .w_full()
        .h(0.0)
        .child(list(s, th))
        .child(page(s, th))
}

fn list(s: &State, th: &Theme) -> El {
    let i = &s.pulls.issues;
    let on = Filter::ALL.iter().position(|f| *f == i.filter).unwrap_or(0);
    let names: Vec<&str> = Filter::ALL.iter().map(|f| th.tr(f.name())).collect();
    let head = col()
        .key("issues-list-head")
        .w_full()
        .mb(space::X2)
        .border_sides(glass::BOTTOM, th.line)
        .px(space::X4)
        .pt(space::X4)
        .pb(space::X3)
        .gap(space::X3)
        .child(parts::segmented_on(
            th,
            "issues-filter",
            &names,
            on,
            |s: &mut State, n| s.issues_filter(Filter::ALL[n]),
        ))
        .child(
            line_field(
                th,
                "issues-search",
                th.tr("Search issues"),
                &i.query,
                th.tr("Search, as on GitHub"),
                query_seat,
                State::issues_list,
            )
            .children(crate::search::clear_button(th, "issues-search", &i.query, |s| {
                s.pulls.issues.query = Default::default();
                s.pulls.issues.rows.clear();
                s.pulls.issues.listed = false;
                s.issues_list();
            })),
        );
    let now = s.sidebar.now();
    let body = if let Some(error) = &i.list_error {
        crate::widgets::retry(
            th,
            "issues-list-retry",
            th.tr("Couldn't read issues"),
            error,
            |s| {
                if s.pulls.issues.list_error.is_some() && s.pulls.issues.listing.is_none() {
                    s.pulls.issues.listed = false;
                    s.issues_list();
                }
            },
        )
        .key("issues-list-error")
        .padding(space::X5)
    } else if !i.listed {
        text::para(th, th.tr("Loading issues…"), text::UI)
            .key("issues-list-loading")
            .color(th.ink2)
            .padding(space::X5)
    } else if i.rows.is_empty() {
        let sentence = match i.filter {
            Filter::Open => th.tr("No open issues."),
            Filter::Assigned => th.tr("Nothing is assigned to you."),
            Filter::Created => th.tr("You have no open issues here."),
            Filter::Closed => th.tr("No closed issues."),
        };
        let sentence = if i.searched.is_empty() {
            sentence
        } else {
            th.tr("No issues match this search.")
        };
        text::para(th, sentence, text::UI)
            .key("issues-list-empty")
            .color(th.ink2)
            .padding(space::X5)
    } else {
        col()
            .key("issues-rows")
            .w_full()
            .px(space::X2)
            .pb(space::X4)
            .children(i.rows.iter().map(|r| {
                let number = r.number;
                let mut meta = format!("#{number}");
                if let Some(author) = &r.author {
                    meta.push_str(&format!(" · {author}"));
                }
                if let Some(label) = r.labels.first() {
                    meta.push_str(&format!(" · {}", label.name));
                }
                // Threads working on it are worth seeing from the list.
                match s.issue_threads(number).len() {
                    0 => {}
                    1 => meta.push_str(" · 1 thread"),
                    n => meta.push_str(&localized!(th, " · {n} threads", " · {n} hilos")),
                }
                let line = parts::two_line_row(
                    th,
                    &format!("issue-{number}"),
                    &r.title,
                    None,
                    text::clipped(th, meta, text::FIGURE).color(th.ink3),
                    Some(crate::sidebar::threads::ago(th.language, now, r.updated)),
                )
                .role("button")
                .focusable(true)
                .hit();
                let line = if i.number == Some(number) {
                    line.fill(th.select).border(1.0, th.line_strong)
                } else {
                    motion::hover(line, th.hover)
                };
                line.on_press(move |s: &mut State| s.issues_select(number))
            }))
    };
    col()
        .key("issues-list")
        .w(super::view::LIST)
        .h_full()
        .border_sides(glass::RIGHT, th.line)
        .child(head)
        .child(
            col()
                .key("issues-list-scroll")
                .w_full()
                .grow(1.0)
                .h(0.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(motion::screen(body)),
        )
}

fn page(s: &State, th: &Theme) -> El {
    let i = &s.pulls.issues;
    let inner = match (&i.page, &i.page_error) {
        (_, Some(error)) => note(th, "issues-page-error", th.tr("Couldn't read this issue"), error),
        (None, _) if i.number.is_some() => note(
            th,
            "issues-page-loading",
            th.tr("Loading"),
            th.tr("Reading it on GitHub."),
        ),
        (None, _) if i.list_error.is_some() || i.rows.is_empty() => el(),
        (None, _) => note(
            th,
            "issues-page-none",
            th.tr("No issue open"),
            th.tr("Pick one from the list."),
        ),
        (Some(_), _) => col()
            .key("issues-page-body")
            .w_full()
            .max_w(PAGE)
            .gap(space::X5)
            .child(header(s, th))
            .child(conversation(s, th)),
    };
    col()
        .key("issues-page")
        .grow(1.0)
        .shrink()
        .w(0.0)
        .h_full()
        .scroll(ScrollSpec { stick_bottom: false })
        .child(
            col()
                .w_full()
                .px(space::X8)
                .pt(space::X6)
                .pb(space::X12)
                .items_center()
                .child(inner),
        )
}

/// A name in a chip with its remove button while the issue is open.
fn removable(th: &Theme, key: String, name: &str, open: bool, remove: impl Fn(&mut State) + 'static) -> El {
    let mut chip = row()
        .key(key.clone())
        .min_h(size::CHIP)
        .pl(space::X2)
        .pr(if open { space::X1 } else { space::X2 })
        .gap(space::X1)
        .center_y()
        .radius(radius::CHIP)
        .border(1.0, th.line)
        .child(text::line(th, name.to_owned(), text::UI).color(th.ink2));
    if open {
        chip = chip.child(
            motion::hover(
                el().key(format!("{key}-remove"))
                    .role("button")
                    .label(localized!(th, "Remove {name}", "Quitar {name}"))
                    .hit()
                    .size(16.0, 16.0)
                    .center()
                    .radius(radius::CHIP),
                th.hover,
            )
            .child(icon::small(&icon::X, th.ink3))
            .on_press(remove),
        );
    }
    chip
}

fn header(s: &State, th: &Theme) -> El {
    let language = th.language;
    let i = &s.pulls.issues;
    let Some(view) = &i.page else { return el() };
    let r = &view.row;
    let open = r.state.is_open();
    let who = r.author.clone().unwrap_or_else(|| language.tr("Someone").into());
    let url = view.url.clone();
    let title = row()
        .key("issues-heading")
        .w_full()
        .gap(space::X3)
        .items_start()
        .child(
            text::para(th, r.title.clone(), text::TITLE)
                .key("issues-page-title")
                .color(th.ink)
                .grow(1.0)
                .shrink(),
        )
        .child(text::line(th, format!("#{}", r.number), text::CODE).color(th.ink2))
        .child(
            parts::icon_button(th, &icon::EXTERNAL_LINK, language.tr("Open on GitHub"))
                .key("issues-open-github")
                .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                    if tx.open_url(&url).is_err() {
                        s.pulls.issues.act_error = Some(language.tr("Couldn't open the browser.").into());
                    }
                }),
        );
    let state = row()
        .key("issues-state")
        .h(size::CHIP)
        .px(space::X2)
        .center_y()
        .radius(radius::CHIP)
        .border(1.0, th.line)
        .child(
            text::line(th, th.tr(state_word(r.state)), text::UI).color(if open { th.ok } else { th.ink3 }),
        );
    let held = i.busy();
    let mut actions = row()
        .key("issues-actions")
        .gap(space::X2)
        .center_y()
        .justify_end()
        .grow(1.0);
    // Motion (A1): held, not gone, while an act is on its way, so the header keeps its shape.
    if open {
        actions = actions
            .children((!i.closing).then(|| {
                action(
                    th,
                    "issues-close",
                    language.tr("Close…"),
                    Tone::Quiet,
                    held,
                    |s: &mut State| s.pulls.issues.closing = true,
                )
            }))
            .child(action(
                th,
                "issues-start",
                language.tr("Start a thread"),
                Tone::Primary,
                held,
                State::issues_start_thread,
            ));
    } else {
        actions = actions.child(action(
            th,
            "issues-reopen",
            language.tr("Reopen"),
            Tone::Secondary,
            held,
            |s: &mut State| s.issues_act(ftll_protocol::issues::Act::Reopen),
        ));
    }
    let summary = row()
        .key("issues-summary")
        .w_full()
        .gap(space::X2)
        .center_y()
        .child(state)
        .child(
            text::clipped(
                th,
                localized!(language, "{who} opened it", "{who} la abrió"),
                text::UI,
            )
            .color(th.ink2)
            .shrink(),
        )
        .child(actions);
    let mut labels = row()
        .key("issues-labels")
        .w_full()
        .gap(space::X2)
        .center_y()
        .flex_wrap();
    for label in &r.labels {
        let name = label.name.clone();
        labels = labels.child(removable(
            th,
            format!("issues-label-{}", label.name),
            &label.name,
            open,
            move |s: &mut State| s.issues_remove_label(name.clone()),
        ));
    }
    if open {
        labels = labels.child(el().w(180.0).child(line_field(
            th,
            "issues-add-label",
            language.tr("Add a label"),
            &i.label,
            language.tr("Add a label"),
            label_seat,
            State::issues_add_label,
        )));
    }
    let mut out = col()
        .key("issues-header")
        .w_full()
        .gap(space::X3)
        .child(title)
        .child(summary)
        .child(labels);
    // Motion (A1): the close card opens in place, pushing the page down.
    if i.closing && open {
        out = out.child(motion::unfold(close_card(s, th)));
    }
    out.children(said(s, th))
}

fn close_card(s: &State, th: &Theme) -> El {
    let number = s.pulls.issues.number.unwrap_or_default();
    let held = s.pulls.issues.busy();
    glass::card(
        th,
        row()
            .key("issues-close-card")
            .w_full()
            .padding(space::X4)
            .gap(space::X2)
            .center_y(),
    )
    .child(
        text::para(
            th,
            localized!(th, "Close #{number}?", "¿Cerrar #{number}?"),
            text::UI,
        )
        .color(th.ink)
        .grow(1.0)
        .shrink(),
    )
    .child(action(
        th,
        "issues-close-keep",
        th.tr("Keep open"),
        Tone::Quiet,
        held,
        |s: &mut State| s.pulls.issues.closing = false,
    ))
    .child(action(
        th,
        "issues-close-not-planned",
        th.tr("Not planned"),
        Tone::Secondary,
        held,
        |s: &mut State| s.issues_close(Reason::NotPlanned),
    ))
    .child(action(
        th,
        "issues-close-done",
        th.tr("Close as done"),
        Tone::Primary,
        held,
        |s: &mut State| s.issues_close(Reason::Completed),
    ))
}

fn said(s: &State, th: &Theme) -> Option<El> {
    let i = &s.pulls.issues;
    let (status, words) = if let Some((_, _, acting)) = i.acting {
        (Status::Running, th.tr(acting.doing()).to_owned())
    } else if i.starting.is_some() {
        (Status::Running, th.tr("Starting a thread").to_owned())
    } else if let Some(error) = &i.act_error {
        (Status::Failed, error.clone())
    } else {
        (Status::Done, th.tr(i.done?).to_owned())
    };
    Some(
        row()
            .key("issues-said")
            .w_full()
            .gap(space::X2)
            .center_y()
            .child(parts::mark(th, status))
            .child(text::para(th, words, text::UI).color(th.ink2).grow(1.0).shrink()),
    )
}

fn conversation(s: &State, th: &Theme) -> El {
    let i = &s.pulls.issues;
    let Some(view) = &i.page else { return el() };
    let r = &view.row;
    let open = r.state.is_open();
    let now = s.sidebar.now();
    let mut assignees = row().gap(space::X2).center_y().flex_wrap().justify_end();
    if r.assignees.is_empty() {
        assignees = assignees.child(text::line(th, th.tr("Nobody"), text::UI).color(th.ink3));
    }
    for who in &r.assignees {
        let name = who.clone();
        assignees = assignees.child(removable(
            th,
            format!("issues-assignee-{who}"),
            who,
            open,
            move |s: &mut State| s.issues_remove_assignee(name.clone()),
        ));
    }
    let threads = s.issue_threads(r.number);
    let mut facts = glass::card(th, col().key("issues-facts").w_full()).child(fact(
        th,
        "issues-fact-assignees",
        th.tr("Assigned"),
        assignees,
    ));
    facts = facts.child(
        col()
            .key("issues-threads")
            .w_full()
            .border_sides(glass::TOP, th.line)
            .child(fact(
                th,
                "issues-fact-threads",
                th.tr("Threads"),
                text::line(
                    th,
                    match threads.len() {
                        0 => th.tr("None yet").to_owned(),
                        n => n.to_string(),
                    },
                    text::UI,
                )
                .color(if threads.is_empty() { th.ink3 } else { th.ink }),
            ))
            .children(threads.into_iter().map(|(id, title)| {
                let open_id = id.clone();
                motion::hover(
                    row()
                        .key(format!("issues-thread-{id}"))
                        .role("link")
                        .label(title.clone())
                        .hit()
                        .w_full()
                        .min_h(size::ROW + space::X1)
                        .px(space::X3)
                        .gap(space::X2)
                        .center_y()
                        .border_sides(glass::TOP, th.line)
                        .child(text::clipped(th, title, text::UI).color(th.ink).shrink())
                        .child(el().grow(1.0))
                        .child(icon::small(&icon::CHEVRON_RIGHT, th.ink3)),
                    th.hover,
                )
                .on_press(move |s: &mut State| s.select(open_id.clone()))
            })),
    );
    let ask = open.then(|| {
        line_field(
            th,
            "issues-add-assignee",
            th.tr("Assign someone"),
            &i.assignee,
            th.tr("Assign someone: a login"),
            assignee_seat,
            State::issues_add_assignee,
        )
    });
    let body = if view.body.trim().is_empty() {
        text::para(th, th.tr("No description.").to_owned(), text::READ).color(th.ink3)
    } else {
        crate::thread::markdown::view(th, &view.body, false, None)
    };
    let comments = col()
        .key("issues-comments")
        .w_full()
        .gap(space::X4)
        .children(view.comments.iter().map(|c| {
            let who = c.author.clone().unwrap_or_else(|| th.tr("Someone").into());
            col()
                .key(format!("issues-comment-{}", c.id))
                .w_full()
                .gap(space::X2)
                .child(
                    row()
                        .w_full()
                        .gap(space::X2)
                        .center_y()
                        .child(text::line(th, who, text::UI_STRONG).color(th.ink))
                        .child(text::line(th, th.tr("commented"), text::UI).color(th.ink2))
                        .child(el().grow(1.0))
                        .child(
                            text::line(
                                th,
                                crate::sidebar::threads::ago(th.language, now, c.at),
                                text::FIGURE,
                            )
                            .color(th.ink3),
                        ),
                )
                .child(crate::thread::markdown::view(th, &c.body, false, None))
        }));
    col()
        .key("issues-conversation")
        .w_full()
        .gap(space::X6)
        .child(col().w_full().gap(space::X2).child(facts).children(ask))
        .child(body)
        .child(comments)
        .child(composer(s, th))
}

fn composer(s: &State, th: &Theme) -> El {
    let i = &s.pulls.issues;
    let input = text_input(&i.reply, th.text(text::READ))
        .key("issues-reply")
        .label(th.tr("Comment"))
        .placeholder(th.tr("Leave a comment"), th.ink3)
        .color(th.ink)
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .min_h(88.0)
        .max_h(280.0)
        .on_edit(reply_seat)
        .on_submit(|s: &mut State, tx: &mut Tx| {
            if tx.mods().cmd {
                s.issues_comment();
            }
        });
    col()
        .key("issues-composer")
        .w_full()
        .gap(space::X2)
        .child(glass::well(th, row().key("issues-reply-well").w_full(), radius::CONTROL).child(input))
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(el().grow(1.0))
                .child(action(
                    th,
                    "issues-comment",
                    th.tr("Comment"),
                    Tone::Secondary,
                    i.busy(),
                    State::issues_comment,
                )),
        )
}
