//! The return brief and a decision in Construct chat both point at the live
//! queue. Opening an option drafts a choice. Only Submit sends it.

use crate::theme::font;
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::{TurnItemBody, queue::Line};
use rune::{El, ScrollSpec, col, el, row};

use super::view::date;
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{self, Theme, glass, parts::Tone, text};

pub(crate) fn catch_up(s: &State, th: &Theme) -> Option<El> {
    let queue = s.store.queue.as_ref()?;
    let brief = queue.brief.as_ref()?;
    if s.chief.read_through == Some(brief.to) || s.transcript.find.is_some() {
        return None;
    }
    let p = palette(th);
    let end = brief.to;
    let elapsed = end.saturating_sub(brief.from) / 60_000;
    let start = date(brief.from, "%-I:%M %p");
    let finish = date(end, "%-I:%M %p");
    let span = match elapsed {
        60 => localized!(th, "Away for 1 hour", "Ausente durante 1 hora"),
        120.. if elapsed % 60 == 0 => {
            localized!(th, "Away for {} hours", "Ausente durante {} horas", elapsed / 60)
        }
        _ => localized!(th, "Away for {elapsed} min", "Ausente durante {elapsed} min"),
    };
    let span = localized!(th, "{span} · {start} to {finish}", "{span} · {start} a {finish}");
    let mut body = col()
        .w_full()
        .max_w(726.)
        .px(48.)
        .pt(58.)
        .pb(24.)
        .gap(24.)
        .child(
            col()
                .w_full()
                .gap(9.)
                .child(
                    text::line(th, th.tr("Since you left"), brand::geist(34., 450., 51.)).color(p.foreground),
                )
                .child(text::line(th, span, brand::geist(14., 400., 21.)).color(p.muted_foreground)),
        )
        .child(super::view::signature(th, Some(end)).key("chief-brief-signature"))
        .child(
            text::para(
                th,
                crate::queue::view::counts(th, brief, queue.total),
                brand::geist(16., 400., 26.),
            )
            .color(p.foreground),
        );
    if let Some(entry) = queue
        .entries
        .iter()
        .find(|e| e.decision_card.is_some() || !e.options.is_empty() || e.approval.is_some())
    {
        let key = entry.key.clone();
        body = body.child(fact(
            th,
            th.tr("Needs you"),
            &entry.title,
            true,
            theme::button(
                th,
                "chief-brief-request",
                th.tr("Review request"),
                Tone::Secondary,
            )
            .on_press(move |s: &mut State| s.open_entry(key.clone())),
        ));
    }
    if let Some(line) = brief.completed.first().or_else(|| brief.merged.first()) {
        body = body.child(line_item(th, "chief-brief-completed", th.tr("Finished"), line));
    }
    if let Some(line) = brief.failed.first().or_else(|| {
        brief
            .unread
            .iter()
            .find(|line| !queue.entries.iter().any(|e| e.title == line.text))
    }) {
        body = body.child(line_item(th, "chief-brief-reported", th.tr("Reported"), line));
    }
    body = body.child(
        row()
            .w_full()
            .gap(12.)
            .flex_wrap()
            .child(
                theme::button(th, "chief-brief-read", th.tr("Read full brief"), Tone::Secondary)
                    .on_press(State::open_brief),
            )
            .child(
                theme::button(th, "chief-brief-chat", th.tr("Open the chat"), Tone::Quiet)
                    .on_press(move |s: &mut State| s.chief.read_through = Some(end)),
            )
            .child(
                theme::button(th, "chief-brief-dismiss", th.tr("Dismiss"), Tone::Quiet)
                    .on_press(State::dismiss_brief),
            ),
    );
    Some(
        col()
            .key("chief-since")
            .grow(1.)
            .shrink()
            .h(0.)
            .w_full()
            .items_center()
            .scroll(ScrollSpec { stick_bottom: false })
            .child(body),
    )
}

fn line_item(th: &Theme, key: &str, label: &str, line: &Line) -> El {
    let button = if let Some(thread) = line.thread.clone() {
        theme::button(th, key, th.tr("Open thread"), Tone::Secondary)
            .on_press(move |s: &mut State| s.open_thread(thread.clone()))
    } else if let Some(project) = line.project.clone() {
        theme::button(th, key, th.tr("Open project"), Tone::Secondary)
            .on_press(move |s: &mut State| s.open_hub(project.clone()))
    } else {
        el()
    };
    fact(th, label, &line.text, false, button)
}

fn fact(th: &Theme, label: &str, value: &str, waiting: bool, action: El) -> El {
    let p = palette(th);
    row()
        .w_full()
        .gap(12.)
        .pt(16.)
        .center_y()
        .flex_wrap()
        .border_sides(glass::TOP, p.border)
        .child(
            col()
                .min_w(170.)
                .grow(1.)
                .shrink()
                .gap(6.)
                .child(
                    text::line(th, label, brand::geist(14., 500., 21.)).color(if waiting {
                        p.signal
                    } else {
                        p.muted_foreground
                    }),
                )
                .child(text::para(th, value, brand::geist(15., 400., 23.)).color(p.foreground)),
        )
        .child(action)
}

/// Only the exact options of a single synthetic question can be picked here.
/// Approvals, private prompts and multi-part requests always open for review.
pub(crate) fn request(s: &State, th: &Theme) -> Option<El> {
    let entry = s
        .store
        .queue
        .as_ref()?
        .entries
        .iter()
        .find(|e| e.decision_card.is_some() || e.swarm && !e.options.is_empty())?;
    let p = palette(th);
    let mut actions = row().w_full().gap(12.).flex_wrap();
    let key = entry.key.clone();
    if entry.item.is_none()
        && entry.approval.is_none()
        && entry.secret_name.is_none()
        && entry.push_hooks.is_none()
        && entry.options.len() == 2
        && entry.options.iter().all(|v| v.chars().count() <= 25)
    {
        for (i, label) in entry.options.iter().enumerate() {
            let key = key.clone();
            let value = label.clone();
            let caption = if entry.recommended == Some(i as u32) {
                format!("{label} · {}", th.tr("Recommended"))
            } else {
                label.clone()
            };
            actions = actions.child(
                theme::button(th, &format!("chief-choice-{i}"), &caption, Tone::Secondary).on_press(
                    move |s: &mut State| {
                        if crate::queue::entry(s, &key).is_none_or(|e| e.options.get(i) != Some(&value)) {
                            return;
                        }
                        s.open_entry(key.clone());
                        if let Some(TurnItemBody::UserInputRequest {
                            request, questions, ..
                        }) = s.queue.item.as_ref().map(|t| t.body.clone())
                            && let [question] = questions.as_slice()
                        {
                            s.draft_choice(&request, question, &value);
                        }
                    },
                ),
            );
        }
    }
    actions = actions.child(
        theme::button(th, "chief-review", th.tr("Review decision"), Tone::Secondary)
            .on_press(move |s: &mut State| s.open_entry(key.clone())),
    );
    if let Some(thread) = entry.thread.clone().filter(|id| Some(id) != s.chief_thread()) {
        actions = actions.child(
            theme::button(th, "chief-request-source", th.tr("Open thread"), Tone::Quiet)
                .on_press(move |s: &mut State| s.open_thread(thread.clone())),
        );
    }
    Some(
        col()
            .key("chief-request")
            .w_full()
            .py(4.)
            .pl(20.)
            .gap(12.)
            .child(el().absolute(0., 0.).w(2.).h_full().fill(p.signal))
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(12.)
                    .child(
                        text::clipped(th, crate::queue::asker(s, entry), brand::geist(14., 520., 21.))
                            .color(p.signal)
                            .grow(1.)
                            .shrink(),
                    )
                    .child(
                        text::clipped(th, crate::queue::place(s, entry), font::META)
                            .color(p.muted_foreground)
                            .shrink(),
                    ),
            )
            .child(text::para(th, &entry.title, brand::geist(17., 500., 26.)).color(p.foreground))
            .child(actions),
    )
}
