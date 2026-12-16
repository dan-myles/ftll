//! A single reading order for the morning brief and the open decision.
//! The original request below it still owns the answer and its keyboard focus.

use ftll_design::theme::brand::{self, palette};
use ftll_protocol::queue::{Diagram, Entry, Evidence};
use rune::{El, col, row};

use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{Status, Theme, glass, motion, parts, space, text};

fn evidence(s: &State, th: &Theme, entry: &Entry, index: usize, link: &Evidence) -> El {
    let label = match link {
        Evidence::Source { label } if label == "Source thread" => entry
            .thread
            .as_ref()
            .and_then(|id| s.store.shell.thread(id))
            .map(|thread| thread.title.clone())
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| th.tr("Open thread").to_owned()),
        _ => link.label().to_owned(),
    };
    let line = row()
        .key(format!("decision-link-{index}"))
        .role("link")
        .label(label.clone())
        .hit()
        .py(space::X1)
        .child(text::para(th, label, text::UI_STRONG).color(palette(th).primary));
    let row = motion::hover(line, palette(th).accent);
    match link {
        Evidence::Source { .. } if entry.key.starts_with("idea:") && entry.thread.is_none() => {
            row.on_press(State::show_idea_activity)
        }
        Evidence::Web { url, .. } => {
            let url = url.clone();
            row.on_press_tx(move |s: &mut State, tx: &mut rune::Tx| s.open_link(&url, tx))
        }
        _ => {
            let thread = match link {
                Evidence::Thread { thread, .. } => Some(thread.clone()),
                _ => entry.thread.clone(),
            };
            let project = entry.project.clone();
            row.on_press(move |s: &mut State| {
                s.close_entry();
                if let Some(thread) = &thread {
                    s.open_thread(thread.clone());
                } else if let Some(project) = &project {
                    s.open_hub(project.clone());
                }
            })
        }
    }
}

fn diagram(th: &Theme, index: usize, diagram: &Diagram) -> El {
    let key = format!("decision-diagram-{index}");
    match diagram {
        Diagram::Mermaid { source } => {
            let markdown = format!("```mermaid\n{source}\n```");
            crate::thread::markdown::view(th, &markdown, false, None).key(key)
        }
        Diagram::Chart { title, spec } => {
            let mut chart = col()
                .w_full()
                .gap(space::X1)
                .child(text::para(th, title, text::UI).color(palette(th).muted_foreground));
            if let Ok(spec) = ftll_chart::Spec::checked(spec) {
                chart = chart.child(crate::visual::chart::view(
                    th,
                    &key,
                    &ftll_chart::layout(&spec, 252.0),
                ));
            }
            chart.key(key)
        }
    }
}

/// Share the same label and index check between the summary and the form.
pub(crate) fn inline_choices(entry: &Entry) -> Option<&[ftll_protocol::queue::OptionChange]> {
    let card = entry.decision_card.as_ref()?;
    let same_options =
        !entry.options.is_empty() && entry.options.iter().eq(card.options.iter().map(|o| &o.label));
    let choices = match entry.item.as_ref().map(|i| &i.body) {
        None => {
            !entry.key.starts_with("autopilot:") && entry.push_hooks.is_none() && entry.secret_name.is_none()
        }
        Some(ftll_protocol::TurnItemBody::ApprovalRequest { always, .. }) => {
            entry.options.len() == if always.is_empty() { 2 } else { 3 }
        }
        _ => false,
    };
    (choices && same_options && card.options.iter().all(|o| o.diagram.is_none())).then_some(&card.options)
}

pub(super) fn summary(s: &State, th: &Theme, entry: &Entry) -> Option<El> {
    let card = entry.decision_card.as_ref()?;
    let brief = s.queue.open.as_deref() == Some(super::BRIEF);
    let inline = !brief && inline_choices(entry).is_some();
    // A command already names the thread and has an Open thread button.
    let linked_in_header = !brief
        && entry.kind == ftll_protocol::queue::Kind::Approval
        && !entry.swarm
        && !super::from_chief(s, entry)
        && entry
            .thread
            .as_ref()
            .is_some_and(|id| s.store.shell.thread(id).is_some());
    let mut links = card
        .links
        .iter()
        .enumerate()
        .filter(|(_, link)| {
            !(linked_in_header && matches!(link, Evidence::Source { label } if label == "Source thread"))
        })
        .peekable();
    let mut body = col()
        .key("decision-summary")
        .w_full()
        .gap(space::X3)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(space::X2)
                .child(parts::mark(th, Status::Waiting))
                .child(text::line(th, th.tr("Needs your call"), brand::CODE).color(palette(th).signal)),
        )
        .children(brief.then(|| text::para(th, &card.question, brand::TITLE).color(palette(th).foreground)))
        .children(
            (brief || card.context != card.question)
                .then(|| text::para(th, &card.context, brand::BODY).color(palette(th).muted_foreground)),
        )
        .children(links.peek().is_some().then(|| {
            row()
                .w_full()
                .wrap()
                .gap(space::X3)
                .children(links.map(|(i, link)| evidence(s, th, entry, i, link)))
        }));
    body = body.children(super::candidate::view(s, th, entry));
    for (i, option) in card.options.iter().enumerate().filter(|_| !inline) {
        let mut choice = row()
            .w_full()
            .gap(space::X5)
            .center_y()
            .wrap()
            .border_sides(glass::TOP, palette(th).border)
            .pt(space::X3);
        if let Some(source) = &option.diagram {
            choice = choice.child(col().w(312.0).shrink().child(diagram(th, i, source)));
        }
        body = body.child(
            choice.child(
                col()
                    .grow(1.)
                    .shrink()
                    .min_w(220.)
                    .gap(space::X1)
                    .child(
                        text::para(th, &option.label, brand::geist(18., 500., 26.))
                            .color(palette(th).foreground),
                    )
                    .child(
                        text::para(th, &option.consequence, brand::BODY).color(palette(th).muted_foreground),
                    ),
            ),
        );
    }
    let recommendation = card
        .recommendation
        .clone()
        .filter(|label| !entry.key.starts_with("autopilot:") || !entry.options.contains(label))
        .or_else(|| {
            if inline {
                return None;
            }
            let label = entry.options.get(entry.recommended? as usize)?;
            Some(if super::from_chief(s, entry) {
                localized!(
                    th,
                    "Your construct recommends “{label}”.",
                    "Tu constructo recomienda «{label}»."
                )
            } else {
                localized!(th, "I recommend “{label}”.", "Recomiendo «{label}».")
            })
        });
    Some(
        body.child(
            col()
                .w_full()
                .gap(space::X2)
                .border_sides(glass::TOP, palette(th).border)
                .pt(space::X3)
                .children(recommendation.map(|line| {
                    text::para(th, line, brand::geist(18., 500., 26.)).color(palette(th).foreground)
                }))
                .child(text::para(th, &card.why_human, brand::BODY).color(palette(th).muted_foreground)),
        ),
    )
}
