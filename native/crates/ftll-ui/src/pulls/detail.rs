use super::{Tab, guide, list_state::button, ready, stack, view};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{Theme, glass, motion, parts, text};
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::git::{PrChecks, PrReview, PrState};
use ftll_protocol::pulls::{Mergeable, Verdict, View};
use rune::{El, TextEdit, Tx, col, el, row};

fn header(th: &Theme, page: &View) -> El {
    let p = palette(th);
    let r = &page.row;
    let by = r.author.as_deref().unwrap_or_else(|| th.tr("Someone"));
    let caption = if r.state.is_open() {
        localized!(
            th,
            "#{} · {by} wants to merge {} into {}",
            "#{} · {by} quiere fusionar {} en {}",
            r.number,
            r.head,
            r.base
        )
    } else {
        format!("#{} · {by} · {} → {}", r.number, r.head, r.base)
    };
    let url = page.url.clone();
    row()
        .w_full()
        .gap(16.)
        .center_y()
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(6.)
                .child(
                    text::para(th, &r.title, brand::PAGE_TITLE)
                        .wrap_anywhere()
                        .color(p.foreground),
                )
                .child(
                    text::para(th, caption, text::REPLY)
                        .wrap_anywhere()
                        .color(p.muted_foreground),
                ),
        )
        .children((!url.is_empty()).then(|| {
            button(th, "pulls-open-github".into(), th.tr("Open on GitHub").into()).on_press_tx(
                move |s: &mut State, tx: &mut Tx| {
                    if tx.open_url(&url).is_err() {
                        s.notice = Some(s.tr("Couldn't open the browser.").into());
                    }
                },
            )
        }))
}

fn tabs(th: &Theme, active: Tab) -> El {
    let p = palette(th);
    row()
        .w_full()
        .key("pulls-detail-tabs")
        .gap(24.)
        .border_sides(glass::BOTTOM, p.border)
        .children(
            [Tab::Conversation, Tab::Checks, Tab::Files, Tab::Guide, Tab::Stack].map(|tab| {
                let selected = tab == active;
                let label = match tab {
                    Tab::Conversation => th.tr("Overview").to_owned(),
                    Tab::Stack => localized!(th, "Stack", "Serie"),
                    _ => th.tr(tab.name()).to_owned(),
                };
                let item = row()
                    .key(format!("pulls-tab-{}", tab.name()))
                    .role("tab")
                    .label(label.clone())
                    .checked(selected)
                    .hit()
                    .focusable(true)
                    .h(54.)
                    .center_y()
                    .child(
                        text::line(
                            th,
                            label,
                            brand::geist(14., if selected { 550. } else { 400. }, 21.),
                        )
                        .color(if selected {
                            p.foreground
                        } else {
                            p.muted_foreground
                        }),
                    )
                    .children(selected.then(|| parts::selected_rule("pulls-detail-rule", p.foreground)))
                    .on_press(move |s: &mut State| s.pulls_tab(tab));
                motion::hover(item.press_fill(th.select), p.accent)
            }),
        )
}

pub(super) fn page(s: &State, th: &Theme, page: &View) -> El {
    let tab = s.pulls.tab;
    let content = col()
        .key("pulls-page-body")
        .w_full()
        .max_w(900.)
        .gap(20.)
        .child(header(th, page))
        .child(tabs(th, tab))
        .children(view::said(s, th))
        .children(
            page.notes
                .iter()
                .map(|n| text::para(th, n, text::TURN_DETAIL).color(th.ink2)),
        );
    let body = match tab {
        Tab::Conversation => overview(s, th, page),
        Tab::Checks => view::checks(s, th),
        Tab::Guide => guide::view(s, th),
        Tab::Stack => stack::view(th, page),
        Tab::Files => return content,
    };
    content.child(motion::screen(body.key(format!("pulls-detail-{tab:?}"))))
}

pub(super) fn footer(th: &Theme) -> El {
    row()
        .w_full()
        .flex_wrap()
        .gap(9.)
        .center_y()
        .pt(18.)
        .border_sides(glass::TOP, palette(th).border)
}

pub(super) enum Button {
    Quiet,
    Default,
    Compact,
}

pub(super) fn control(th: &Theme, key: &str, label: String, style: Button) -> El {
    let p = palette(th);
    let small = matches!(style, Button::Compact);
    let primary = !matches!(style, Button::Quiet);
    let ink = if primary {
        p.primary_foreground
    } else {
        p.foreground
    };
    let item = row()
        .key(key.to_owned())
        .role("button")
        .label(label.clone())
        .focusable(true)
        .hit()
        .center()
        .gap(10.)
        .radius(brand::RADIUS_CARD)
        .min_h(if small { 30. } else { 40. })
        .px(if small { 12. } else { 18. })
        .child(text::line(th, label, brand::geist(if small { 13. } else { 14. }, 500., 20.)).color(ink))
        .children((primary && !small).then(|| text::line(th, "↵", text::TURN_META).color(ink)));
    if primary {
        let item = if small { item } else { item.default_button() };
        motion::press(item.fill(p.primary))
    } else {
        motion::press(motion::hover(item, p.accent))
    }
}

fn status(th: &Theme, page: &View) -> (String, String) {
    let r = &page.row;
    if !r.state.is_open() {
        return (th.tr(view::state_word(r.state)).into(), String::new());
    }
    // Only the most recent decisive review by each author counts. GitHub
    // can truncate the history, so omit a count if the page is incomplete.
    let mut votes = std::collections::BTreeMap::new();
    for remark in &page.remarks {
        if let (Some(who), Some(vote @ (Verdict::Approve | Verdict::RequestChanges))) =
            (&remark.author, remark.verdict)
        {
            votes.insert(who, vote);
        }
    }
    if ready(page) {
        let n = votes.values().filter(|v| **v == Verdict::Approve).count();
        let passed = localized!(th, "All checks passed", "Todas las comprobaciones pasaron");
        let detail = if n == 0 || !page.notes.is_empty() || page.remarks.len() >= 100 {
            passed
        } else if n == 1 {
            localized!(th, "1 approval · {passed}", "1 aprobación · {passed}")
        } else {
            localized!(th, "{n} approvals · {passed}", "{n} aprobaciones · {passed}")
        };
        return (localized!(th, "Ready to merge", "Lista para fusionar"), detail);
    }
    let title = match (r.state, r.review) {
        (PrState::Draft, _) => th.tr("Draft"),
        (_, PrReview::ChangesRequested) => th.tr("Changes requested"),
        (_, PrReview::Approved) => th.tr("Approved"),
        _ => th.tr("Needs review"),
    };
    let mut details = Vec::new();
    if r.review == PrReview::ChangesRequested {
        for (who, vote) in votes {
            if vote == Verdict::RequestChanges {
                details.push(localized!(
                    th,
                    "{who} requested changes.",
                    "{who} solicitó cambios."
                ));
            }
        }
    }
    if !page.requested.is_empty() {
        details.push(localized!(
            th,
            "Waiting for {}.",
            "En espera de {}.",
            page.requested.join(", ")
        ));
    }
    if r.review == PrReview::Approved {
        details.push(match (r.checks, page.mergeable) {
            (PrChecks::Failing, _) => localized!(th, "Checks failed.", "Fallaron las comprobaciones."),
            (PrChecks::Pending, _) => localized!(th, "Checks are running.", "Comprobaciones en curso."),
            (PrChecks::None, _) => localized!(th, "No checks reported.", "No hay comprobaciones."),
            (_, Mergeable::Conflicting) => localized!(
                th,
                "Resolve merge conflicts first.",
                "Resuelve los conflictos primero."
            ),
            (_, Mergeable::Behind) => {
                localized!(th, "Update the branch first.", "Actualiza la rama primero.")
            }
            _ => localized!(
                th,
                "GitHub hasn’t cleared this merge.",
                "GitHub no ha autorizado la fusión."
            ),
        });
    }
    (title.into(), details.join(" "))
}

fn compose(s: &mut State, tx: &mut Tx) {
    s.pulls.composing = true;
    tx.focus("pulls-reply", false);
}

fn work(s: &mut State) {
    if let (Some(project), Some(number)) = (s.pulls.open.clone(), s.pulls.number) {
        let mut work = crate::git::actions::Work::new(project);
        work.field = TextEdit::new(number.to_string());
        s.git.actions.work = Some(work);
        s.find_pr();
    }
}

fn decision(s: &State, th: &Theme, page: &View) -> El {
    use parts::Lamp;
    let p = palette(th);
    let (title, detail) = status(th, page);
    let lamp = if ready(page) {
        Lamp::Live
    } else if page.row.review == PrReview::ChangesRequested && page.row.state.is_open() {
        Lamp::Signal
    } else {
        Lamp::Offline
    };
    row()
        .key("pulls-decision")
        .w_full()
        .center_y()
        .gap(14.)
        .py(18.)
        .border_sides([1., 0., 1., 0.], p.border)
        .child(parts::lamp(th, lamp, 7.))
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(3.)
                .child(text::line(th, title, text::SCRIPT_TITLE).color(p.foreground))
                .children((!detail.is_empty()).then(|| {
                    text::para(th, detail, text::ACTIVITY)
                        .wrap_anywhere()
                        .color(p.muted_foreground)
                })),
        )
        .children(if ready(page) {
            (!s.pulls.busy() && s.pulls.merge.is_none()).then(|| {
                control(th, "pulls-merge", th.tr("Merge").into(), Button::Compact)
                    .on_press(|s: &mut State| s.pulls_ask_merge(true))
            })
        } else {
            page.row.state.is_open().then(|| {
                button(
                    th,
                    "pulls-review".into(),
                    localized!(th, "Review changes", "Revisar cambios"),
                )
                .on_press_tx(compose)
            })
        })
}

fn overview(s: &State, th: &Theme, page: &View) -> El {
    let p = palette(th);
    let now = s.sidebar.now();
    let approved = ready(page);
    let composing = s.pulls.composing || !s.pulls.reply.text.is_empty();
    let remarks = page.remarks.iter().map(|remark| {
        let who = remark.author.as_deref().unwrap_or_else(|| th.tr("Someone"));
        let when = crate::sidebar::threads::ago(th.language, now, remark.at);
        let title = if let Some(vote) = remark.verdict.filter(|_| approved || remark.body.is_empty()) {
            format!("{who} {}", th.tr(view::verdict_word(vote)))
        } else {
            format!("{who} · {when}")
        };
        col()
            .key(format!("pulls-remark-{}", remark.id))
            .w_full()
            .min_h(68.)
            .py(10.)
            .gap(3.)
            .justify_center()
            .border_sides(glass::TOP, p.border)
            .child(
                text::para(th, title, text::HOME_ROW)
                    .wrap_anywhere()
                    .color(p.foreground),
            )
            .children((!remark.body.is_empty()).then(|| {
                text::para(th, &remark.body, text::TURN_DETAIL)
                    .wrap_anywhere()
                    .color(p.muted_foreground)
            }))
    });
    col()
        .w_full()
        .gap(20.)
        .children((!page.body.is_empty()).then(|| {
            text::para(th, &page.body, text::REPLY)
                .wrap_anywhere()
                .color(p.foreground)
        }))
        .child(decision(s, th, page))
        .children(s.pulls.merge.map(|ask| view::merge_card(s, th, ask)))
        .children(composing.then(|| view::composer(s, th)))
        .children((!page.remarks.is_empty()).then(|| {
            col()
                .w_full()
                .gap(13.)
                .children(
                    (!approved)
                        .then(|| text::line(th, th.tr("Conversation"), brand::SECTION).color(p.foreground)),
                )
                .child(col().w_full().children(remarks))
        }))
        .children(approved.then(|| {
            col().w_full().children(
                [
                    (th.tr("Head"), page.row.head.clone()),
                    (th.tr("Base"), page.row.base.clone()),
                    (th.tr("Files"), page.files.len().to_string()),
                ]
                .map(|(label, value)| {
                    row()
                        .w_full()
                        .min_h(46.)
                        .center_y()
                        .gap(12.)
                        .border_sides(glass::TOP, p.border)
                        .child(text::line(th, label, text::ACTIVITY).color(p.muted_foreground))
                        .child(el().grow(1.))
                        .child(
                            text::clipped(th, value, brand::mono(13., 400., 20.))
                                .shrink()
                                .color(p.foreground),
                        )
                }),
            )
        }))
        .children((!approved && !composing).then(|| {
            footer(th)
                .child(el().grow(1.))
                .child(
                    control(th, "pulls-add-comment", th.tr("Comment").into(), Button::Quiet)
                        .on_press_tx(compose),
                )
                .children(page.row.state.is_open().then(|| {
                    control(
                        th,
                        "pulls-work",
                        localized!(th, "Work on this PR", "Trabajar en esta solicitud"),
                        Button::Default,
                    )
                    .on_press(work)
                }))
        }))
}
