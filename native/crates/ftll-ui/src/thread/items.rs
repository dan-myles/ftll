//! Every turn item that is drawn on its own: messages, reasoning, plans, subagents, dividers, and
//! the line that ends a turn.

use crate::i18n::Translate;
use ftll_client::ThreadView;
use ftll_design::theme::brand;
use ftll_protocol::{ItemStatus, Run, RunStatus, TodoStatus, TokenUsage, TurnItem, TurnItemBody};
use rune::{El, Tx, col, el, row};

use super::{diff, markdown, tools};
use crate::app::State;
use crate::sidebar::projects::chevron;
use crate::theme::{Status, Theme, glass, icon, motion, parts, radius, size, space, text};

/// The widest a user message runs before it wraps.
const USER_MESSAGE_MAX: f32 = size::MEASURE * 0.85;

/// A long filename pasted as its own last paragraph gets the full reading width.
/// Preserve the original bytes for selection and Copy, including any path.
fn filename_paragraph(message: &str) -> Option<(&str, &str)> {
    let (question, name) = message.rsplit_once("\n\n")?;
    if question.trim().is_empty()
        || name.len() < 64
        || name.contains(char::is_whitespace)
        || name.contains("://")
    {
        return None;
    }
    let (_, extension) = name.rsplit_once('.')?;
    (!extension.is_empty() && extension.chars().all(|c| c.is_ascii_alphanumeric()))
        .then_some((question, name))
}

fn filename_well(th: &Theme, item: &TurnItem, name: &str) -> El {
    let value = name.to_owned();
    row()
        .key(format!("filename-{}", item.id))
        .mt(24.)
        .w_full()
        .px(16.)
        .py(14.)
        .gap(space::X2)
        .fill(th.well)
        .border(1., brand::palette(th).border)
        .radius(brand::RADIUS_FIELD)
        .hover_group()
        .child(
            text::para(th, value.clone(), brand::CODE)
                .color(th.ink)
                .grow(1.)
                .shrink()
                .w(0.)
                .wrap_anywhere()
                .selectable(true),
        )
        .child(
            parts::icon_button_at(th, &icon::COPY, th.tr("Copy"), size::CHIP)
                .key(format!("copy-filename-{}", item.id))
                .group_opacity(0., 1.)
                .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(value.clone())),
        )
}

/// Reasoning shows this many lines while it streams collapsed.
const THINKING_TAIL: usize = 3;

/// The find query to mark in `item`, when it is a hit.
fn marks<'a>(s: &'a State, item: &TurnItem) -> Option<markdown::Marks<'a>> {
    let find = s.transcript.find.as_ref()?;
    find.is_hit(&item.id).then(|| markdown::Marks {
        query: find.query.text.as_str(),
        current: find.current_item() == Some(&item.id),
    })
}

/// A quiet text button inside the transcript: Copy, Open diff, Copy output.
pub fn quiet(th: &Theme, key: String, label: &str, words: &str) -> El {
    quiet_button(th, key, label).child(text::line(th, words, text::UI).color(th.ink3))
}

/// The connection banner and a failed turn share the same disclosure.
pub(crate) fn details_button(th: &Theme, key: &str, expanded: bool) -> El {
    let show = th.tr("Show details");
    let hide = th.tr("Hide details");
    let label = if expanded { hide } else { show };
    // Keep the hit target and its text box fixed when the verb changes.
    let width = |label| rune::text::measure(label, &[], th.text(text::UI), None).0;
    quiet_button(th, key.to_owned(), label).child(motion::screen(
        text::line(th, label, text::UI)
            .key(format!("{key}-{expanded}"))
            .w(width(show).max(width(hide)))
            .color(th.ink3),
    ))
}

fn quiet_button(th: &Theme, key: String, label: &str) -> El {
    motion::hover(
        row()
            .key(key)
            .role("button")
            .label(label.to_owned())
            .focusable(true)
            .hit()
            .px(space::X2)
            .h(size::CHIP)
            .center()
            .radius(radius::CHIP),
        th.hover,
    )
}

pub(super) fn view(
    s: &State,
    th: &Theme,
    view: &ThreadView,
    index: usize,
    current: Option<super::recovery::Current>,
) -> El {
    let item = &view.items[index];
    // Approvals: approval and question cards, with their answers.
    if let Some(card) = crate::approvals::item(item, s, th) {
        return card;
    }
    // Agents' visuals (V1): an `ftll_visual` call is its visual's card.
    if let Some(card) = crate::visual::item(item, s, th) {
        return card;
    }
    // Hub core: a swarm's wake reads as one quiet line in its orchestrator's chat.
    if let Some(line) = crate::hub::turn::item(item, s, th) {
        return line;
    }
    let key = format!("item-{}", item.id);
    match &item.body {
        TurnItemBody::UserMessage {
            text: body,
            attachments,
        } => {
            let current = s.transcript.find.as_ref().and_then(|f| f.current_item()) == Some(&item.id);
            // A quote chip arrives on the wire as a Markdown block quote. Only
            // split the complete prefix the composer writes, leaving pasted text alone.
            let quote = body.split_once("\n\n").filter(|(prefix, message)| {
                !message.is_empty()
                    && !prefix.is_empty()
                    && prefix.lines().all(|line| line == ">" || line.starts_with("> "))
            });
            let message = quote.map_or(body.as_str(), |(_, message)| message);
            let (message, filename) = filename_paragraph(message)
                .map_or((message, None), |(question, name)| (question, Some(name)));
            let chief = s.chief_thread() == Some(&view.thread.id) && item.parent.is_none();
            // The generative canvas (G1): your words on the canvas, beside "You" in the gutter
            // (the row's, `row_view`), no bubble.
            if chief && quote.is_none() {
                return col()
                    .key(key)
                    .w_full()
                    .hover_group()
                    .children(super::images::sent_strip(s, th, &item.id, attachments))
                    .child(
                        text::para(th, message.to_owned(), crate::chief::view::ASKED)
                            .key(format!("bubble-{}", item.id))
                            .color(th.ink2)
                            .wrap_anywhere()
                            .selectable(true),
                    )
                    .children(filename.map(|name| filename_well(th, item, name)))
                    .child(crate::composer::sent_footer(item, view, th).motion(motion::GLIDE));
            }
            let base = col()
                .key(format!("bubble-{}", item.id))
                .max_w(USER_MESSAGE_MAX)
                .shrink();
            let mut bubble = if chief {
                base.radius(crate::theme::radius::MESSAGE)
                    .py(14.)
                    .px(18.)
                    .fill(ftll_design::theme::brand::palette(th).card)
            } else {
                parts::message(th, base)
            }
            .child(
                // A pasted hash, URL or log line with no break opportunity breaks anywhere
                // rather than running out of the bubble.
                text::para(th, message.to_owned(), text::REPLY)
                    .color(th.ink)
                    .wrap_anywhere()
                    .selectable(true),
            );
            if marks(s, item).is_some() {
                bubble = bubble.border(if current { 2.0 } else { 1.0 }, th.ink);
            }
            col()
                .key(key)
                .w_full()
                .items_end()
                .hover_group()
                .children(super::images::sent_strip(s, th, &item.id, attachments))
                .children(quote.map(|(prefix, _)| {
                    let ink = ftll_design::theme::brand::palette(th).chart_3;
                    let lines = prefix
                        .lines()
                        .map(|line| line.strip_prefix("> ").unwrap_or(""))
                        .collect::<Vec<_>>()
                        .join("\n");
                    col()
                        .key(format!("quoted-{}", item.id))
                        .w_full()
                        .fill(ink.alpha(crate::theme::tint::REASONING))
                        .border_sides([0., 0., 0., 2.], ink)
                        .py(10.)
                        .px(15.)
                        .mb(18.)
                        .child(
                            text::para(th, lines, text::REPLY)
                                .color(th.ink)
                                .wrap_anywhere()
                                .selectable(true),
                        )
                }))
                .child(
                    row()
                        .motion(motion::GLIDE)
                        .w_full()
                        .child(el().grow(1.0))
                        .child(bubble),
                )
                .children(filename.map(|name| filename_well(th, item, name)))
                .children(item.started_at.filter(|_| chief).map(|at| {
                    let time = crate::chief::view::date(at, "%-I:%M %p");
                    text::line(
                        th,
                        localized!(th, "You · {time}", "Tú · {time}"),
                        ftll_design::theme::brand::geist(12., 400., 18.),
                    )
                    .pt(8.)
                    .color(th.ink3)
                }))
                // Composer: delivery status and "Edit from here".
                .child(crate::composer::sent_footer(item, view, th).motion(motion::GLIDE))
        }
        TurnItemBody::AssistantMessage {
            text: body,
            streaming,
        } => {
            let mut message = col().key(key).w_full();
            if s.transcript
                .find
                .as_ref()
                .is_some_and(|f| f.from_search && f.current_item() == Some(&item.id))
            {
                let signal = ftll_design::theme::brand::palette(th).signal;
                message = message
                    .px(18.)
                    .py(14.)
                    .fill(signal.alpha(crate::theme::tint::MATCH))
                    .border_sides([0., 0., 0., 2.], signal);
            }
            // The generative canvas (G1): Iris's drawing goes to the canvas; the transcript keeps
            // a marker where it was.
            if s.chief_selected() && body.contains("```canvas") {
                let parts = ftll_canvas::lang::parts(body);
                let last = parts.len().saturating_sub(1);
                return message
                    .gap(crate::theme::space::X2)
                    .children(parts.into_iter().enumerate().map(|(n, part)| {
                        match part {
                            ftll_canvas::lang::Part::Text(text) => col()
                                .key(format!("part-{n}"))
                                .w_full()
                                .child(markdown::voice(th, text, *streaming && n == last, marks(s, item))),
                            ftll_canvas::lang::Part::Drawing => {
                                text::line(th, th.tr("Drew on the canvas"), text::CAPTION)
                                    .key(format!("part-{n}"))
                                    .color(th.ink3)
                            }
                        }
                    }));
            }
            // The generative canvas (G1): Iris's own replies in its voice.
            if s.chief_thread() == Some(&view.thread.id)
                && item.parent.is_none()
                && !body.contains("<details")
            {
                return message.child(markdown::voice(th, body, *streaming, marks(s, item)));
            }
            message.child(markdown::message(
                s,
                th,
                item.id.as_str(),
                body,
                *streaming,
                marks(s, item),
            ))
        }
        TurnItemBody::Reasoning {
            text: body,
            streaming,
        } => reasoning(s, th, item, body, *streaming, marks(s, item)),
        TurnItemBody::FileChange { path, diffs } => diff::view(s, th, item, path, diffs),
        TurnItemBody::CommandExecution { .. } | TurnItemBody::Tool { .. } => tools::call(s, th, item),
        TurnItemBody::ApprovalRequest {
            action,
            resources,
            decision,
            ..
        } => {
            // Drawn as cards by `crate::approvals::item`; this is what a card falls back to.
            let label = match decision {
                None => th.tr("Wants to"),
                Some(ftll_protocol::ApprovalDecision::Reject) => th.tr("Denied"),
                Some(_) => th.tr("Allowed"),
            };
            col().key(key).w_full().child(tools::line_row(
                s,
                th,
                item,
                label,
                &format!("{action} {}", resources.join(", ")),
                None,
            ))
        }
        TurnItemBody::UserInputRequest { title, .. } => notice(key, th, Status::Idle, title),
        TurnItemBody::Error { message } => current
            .map(|current| super::recovery::view(s, th, item, message, current))
            .unwrap_or_else(|| notice(key, th, Status::Failed, message)),
        TurnItemBody::SystemNotice { message } => notice(key, th, Status::Idle, message)
            // Projects and scripts: a restore's notice undoes it.
            .children(crate::scripts::view::undo_restore(th, &view.thread.id, message)),
        TurnItemBody::TodoList { todos } => plan(key, th, todos),
        TurnItemBody::Subagent { .. } => subagent(s, th, view, index),
        TurnItemBody::Compaction { reason, summary } => {
            let label = match item.status {
                ItemStatus::Running => th.tr("Compacting the conversation…").to_owned(),
                ItemStatus::Failed => th.tr("Compaction failed").to_owned(),
                ItemStatus::Completed if reason == "idle" => {
                    th.tr("Conversation compacted after a pause").into()
                }
                ItemStatus::Completed => localized!(
                    th,
                    "Conversation compacted ({reason})",
                    "Conversación compactada ({reason})"
                ),
            };
            let toggle = format!("compaction-{}", item.id);
            let open = s.transcript.is_expanded(&toggle);
            let status = match item.status {
                ItemStatus::Running => Status::Running,
                ItemStatus::Completed => Status::Done,
                ItemStatus::Failed => Status::Failed,
            };
            let mut head = row()
                .w_full()
                .min_h(46.)
                .gap(14.)
                .center_y()
                .child(parts::mark(th, status))
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .gap(3.)
                        .child(text::para(th, label, text::TURN_TITLE).color(th.ink))
                        .children((item.status == ItemStatus::Completed).then(|| {
                            text::para(
                                th,
                                localized!(th, "Your files are unchanged.", "Tus archivos no han cambiado."),
                                text::ACTIVITY,
                            )
                            .color(th.ink3)
                        })),
                );
            if summary.is_some() {
                let action = if open {
                    localized!(th, "Hide summary", "Ocultar resumen")
                } else {
                    localized!(th, "Show summary", "Mostrar resumen")
                };
                head = head.child(
                    parts::Button::new(action)
                        .tone(parts::Tone::Secondary)
                        .build(th)
                        .key(toggle.clone())
                        .expanded(open)
                        .on_press(move |s: &mut State| s.toggle(&toggle)),
                );
            }
            let mut e = col()
                .key(key)
                .w_full()
                .gap(space::X2)
                .py(18.)
                .border_sides(glass::HORIZONTAL, th.line)
                .child(head);
            if open && let Some(summary) = summary {
                e = e.child(
                    col()
                        .key(format!("summary-{}", item.id))
                        .w_full()
                        .px(space::X4)
                        .gap(space::X1)
                        .child(parts::label(th, th.tr("Summary"), th.ink3))
                        .child(markdown::summary(th, summary, marks(s, item))),
                );
            }
            e
        }
        TurnItemBody::Usage { .. } => col().key(key),
    }
}

/// The agent's plan: a hairline card, the steps as pixels in its head, each step with its mark.
fn plan(key: String, th: &Theme, todos: &[ftll_protocol::Todo]) -> El {
    let status = |t: TodoStatus| match t {
        TodoStatus::Completed => Status::Done,
        TodoStatus::InProgress => Status::Running,
        TodoStatus::Pending => Status::Idle,
        TodoStatus::Cancelled => Status::Offline,
    };
    let done = todos.iter().filter(|t| t.status == TodoStatus::Completed).count();
    let steps: Vec<Status> = todos.iter().map(|t| status(t.status)).collect();
    let mut list = glass::card(
        th,
        col().key(key).w_full().px(space::X4).pt(space::X1).pb(space::X3),
    )
    .child(
        row()
            .w_full()
            .h(size::ROW + space::X1)
            .gap(space::X3)
            .center_y()
            .child(parts::label(th, "Plan", th.ink2))
            .child(parts::plan_bar(th, &steps))
            .child(el().grow(1.0))
            .child(text::figure(
                th,
                localized!(th, "{done} of {}", "{done} de {}", todos.len()),
            )),
    );
    for (n, todo) in todos.iter().enumerate() {
        let active = todo.status == TodoStatus::InProgress;
        let gone = matches!(todo.status, TodoStatus::Completed | TodoStatus::Cancelled);
        list = list.child(
            row()
                .key(format!("todo-{n}"))
                .w_full()
                .min_h(size::TOOL_LINE)
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, status(todo.status)))
                .child(
                    text::para(
                        th,
                        todo.content.clone(),
                        if active { text::UI_STRONG } else { text::UI },
                    )
                    .color(if gone { th.ink3 } else { th.ink })
                    .grow(1.0)
                    .shrink(),
                ),
        );
    }
    list
}

/// An error or a note from the backend: its mark and its words, in a hairline box.
fn notice(key: String, th: &Theme, status: Status, message: &str) -> El {
    row()
        .key(key)
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .gap(space::X3)
        .radius(radius::CONTROL)
        .border(1.0, th.line)
        .child(el().pt(space::X1 + 1.0).child(parts::mark(th, status)))
        .child(
            text::para(th, message.to_owned(), text::UI)
                .color(th.ink)
                .grow(1.0)
                .shrink()
                .selectable(true),
        )
}

fn reasoning(
    s: &State,
    th: &Theme,
    item: &TurnItem,
    body: &str,
    streaming: bool,
    marks: Option<markdown::Marks<'_>>,
) -> El {
    let toggle = format!("reasoning-{}", item.id);
    let open = s.transcript.is_expanded(&toggle);
    let label = match (streaming, tools::duration(item)) {
        (true, _) => th.tr("Thinking…").to_owned(),
        (false, Some(took)) => localized!(th, "Thought for {took}", "Pensó durante {took}"),
        (false, None) => th.tr("Thought").to_owned(),
    };
    let title = if streaming {
        th.tr("Thinking…")
    } else {
        th.tr("Thought")
    };
    let anchor = format!("reasoning-toggle-{}", item.id);
    let header = motion::hover(
        row()
            .key(anchor.clone())
            .role("button")
            .label(label)
            .expanded(open)
            .focusable(true)
            .hit()
            .w_full()
            .min_h(70.)
            .border_sides(glass::TOP, th.line)
            .gap(13.)
            .center_y(),
        th.hover,
    )
    .press_fill(th.select)
    .child(motion::swap("reasoning-chevron", open, chevron(th, open)))
    .child(
        col()
            .grow(1.)
            .shrink()
            .gap(3.)
            .child(motion::words(
                th,
                text::clipped(th, title, text::TURN_TITLE)
                    .key(format!("reasoning-title-{streaming}"))
                    .color(th.ink),
            ))
            .children(
                tools::duration(item).map(|took| text::line(th, took, text::TURN_DETAIL).color(th.ink3)),
            ),
    )
    .on_press_tx(move |s: &mut State, tx: &mut Tx| {
        tx.keep_on_screen(anchor.clone());
        s.toggle(&toggle);
    });
    let mut e = col()
        .key(format!("item-{}", item.id))
        .w_full()
        .gap(space::X1)
        .child(header);
    if open {
        // The virtual row already glides to the new height.
        e = e.child(motion::screen(
            col()
                .key("reasoning-body")
                .w_full()
                .px(15.)
                .py(10.)
                .fill(
                    ftll_design::theme::brand::palette(th)
                        .chart_3
                        .alpha(crate::theme::tint::REASONING),
                )
                .border_sides([0., 0., 0., 2.], ftll_design::theme::brand::palette(th).chart_3)
                .child(markdown::view(th, body, streaming, marks)),
        ));
    } else if streaming {
        let tail = tools::tail(body, THINKING_TAIL);
        e = e.child(
            text::para(th, tail, text::UI)
                .key("thinking-tail")
                .color(th.ink3)
                .pl(space::X5),
        );
    }
    e
}

fn subagent(s: &State, th: &Theme, view: &ThreadView, index: usize) -> El {
    let item = &view.items[index];
    let TurnItemBody::Subagent {
        agent,
        description,
        result,
        prompt,
        ..
    } = &item.body
    else {
        unreachable!("subagent() draws subagent items")
    };
    let children = s.transcript.timeline.children.get(&item.id);
    let count = children.map_or(0, Vec::len);
    let toggle = format!("subagent-{}", item.id);
    let open = s.transcript.is_expanded(&toggle);
    let (status, state) = match item.status {
        ItemStatus::Running => (Status::Running, th.tr("Working").to_owned()),
        ItemStatus::Failed => (Status::Failed, th.tr("Failed").to_owned()),
        ItemStatus::Completed => (
            Status::Done,
            tools::duration(item).map_or(th.tr("Done").to_owned(), |d| {
                localized!(th, "Done in {d}", "Listo en {d}")
            }),
        ),
    };
    let agent = if agent.is_empty() {
        "subagent".to_owned()
    } else {
        agent.clone()
    };
    let steps = if count == 0 {
        state
    } else {
        format!(
            "{state} · {count} {}",
            th.tr(if count == 1 { "step" } else { "steps" })
        )
    };
    let header = row()
        .key(format!("subagent-header-{}", item.id))
        .role("button")
        .label(localized!(
            th,
            "Subagent {description}",
            "Subagente {description}"
        ))
        .focusable(true)
        .hit()
        .w_full()
        .min_h(70.)
        .border_sides(glass::TOP, th.line)
        .gap(13.)
        .center_y()
        .expanded(open)
        .child(parts::mark(th, status))
        .child(
            col()
                .grow(1.)
                .shrink()
                .gap(3.)
                .child(text::clipped(th, description.clone(), text::TURN_TITLE).color(th.ink))
                .child(text::clipped(th, format!("{agent} · {steps}"), text::TURN_DETAIL).color(th.ink3)),
        )
        .child(chevron(th, open))
        .on_press(move |s: &mut State| s.toggle(&toggle));
    let card = col().key(format!("item-{}", item.id)).w_full();
    // Grow the prompt's slot above the result, including the gap. Clear the prompt
    // as the slot closes so the moving result never passes through fading text.
    let mut card = card.growth(rune::GrowthSpec::default()).child(header);
    if open && !prompt.is_empty() {
        card = card.child(motion::screen(
            text::para(th, prompt.clone(), text::UI)
                .key("subagent-prompt")
                .fold_glide(motion::SNAP)
                .pt(space::X2)
                .color(th.ink2),
        ));
    }
    // An open card shows its work below it: its result is left out only when one of those
    // replies already says it.
    let said = |result: &str| {
        let result = result.trim();
        children.into_iter().flatten().any(|&i| {
            matches!(&view.items[i].body, TurnItemBody::AssistantMessage { text, .. } if text.contains(result))
        })
    };
    if let Some(result) = result.as_ref().filter(|r| !(open && said(r))) {
        card = card.child(
            col()
                .key("subagent-result")
                .w_full()
                .py(14.)
                .px(space::X4)
                .fill(th.well)
                .border(1., th.line)
                .radius(ftll_design::theme::brand::RADIUS_FIELD)
                .child(markdown::view(th, result, false, None)),
        );
    }
    card
}

/// `12.4k in · 1.3k out · $0.02`.
fn usage_label(language: crate::theme::Language, usage: &TokenUsage) -> String {
    use crate::hub::overview::tokens;
    let mut label = localized!(
        language,
        "{} in · {} out",
        "{} entrada · {} salida",
        tokens(usage.input + usage.cache_read),
        tokens(usage.output + usage.reasoning)
    );
    if usage.cost > 0.0 {
        label.push_str(&format!(" · ${:.2}", usage.cost));
    }
    label
}

/// What a finished run's head says: how long it worked, or how it stopped.
fn head_label(th: &Theme, run: &Run) -> String {
    let took = run.ended_at.map(|end| tools::format_ms(end - run.started_at));
    match (run.status, took) {
        (RunStatus::Interrupted, Some(t)) => {
            localized!(th, "You stopped after {t}", "Detuviste la respuesta tras {t}")
        }
        (RunStatus::Interrupted, None) => th.tr("You stopped this response").to_owned(),
        (RunStatus::Failed, Some(t)) => localized!(th, "Failed after {t}", "Error tras {t}"),
        (RunStatus::Failed, None) => th.tr("Failed").to_owned(),
        (_, Some(t)) => localized!(th, "Worked for {t}", "Trabajó durante {t}"),
        (_, None) => th.tr("Worked").to_owned(),
    }
}

/// The head of a finished run's work: its time and a chevron, on a hairline. A press opens the
/// tool calls, reasoning and interim replies it folds away.
pub fn turn_head(th: &Theme, run: &Run, open: bool, paused: bool, calls: usize) -> El {
    let key = super::timeline::turn_key(&run.id);
    let label = if paused {
        th.tr("Paused at usage limit").into()
    } else {
        head_label(th, run)
    };
    let mark = match run.status {
        RunStatus::Failed if paused => icon::small(&icon::CLOCK, th.ink2),
        RunStatus::Failed => parts::mark(th, Status::Failed),
        RunStatus::Interrupted => parts::mark(th, Status::Offline).label(th.tr("Interrupted")),
        RunStatus::Completed => parts::mark(th, Status::Done),
        RunStatus::Running => parts::mark(th, Status::Running),
    };
    let detail = match calls {
        0 => None,
        1 => Some(localized!(th, "1 tool call", "1 llamada a herramienta")),
        n => Some(localized!(th, "{n} tool calls", "{n} llamadas a herramientas")),
    };
    row().key(format!("head-{}", run.id)).w_full().child(
        motion::hover(
            row()
                .key(format!("toggle-{key}"))
                .role("button")
                .label(label.clone())
                .expanded(open)
                .focusable(true)
                .hit()
                .w_full()
                .min_h(70.)
                .border_sides(glass::TOP, th.line)
                .gap(13.)
                .center_y(),
            th.hover,
        )
        .child(mark)
        .child(
            col()
                .grow(1.)
                .shrink()
                .gap(3.)
                .child(text::clipped(th, label, text::TURN_TITLE).color(th.ink))
                .children(detail.map(|detail| text::clipped(th, detail, text::TURN_DETAIL).color(th.ink3))),
        )
        .press_fill(th.select)
        .child(motion::swap("turn-chevron", open, chevron(th, open)))
        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
            // Keep the disclosure under the pointer even when following the newest reply.
            tx.keep_on_screen(format!("toggle-{key}"));
            s.toggle(&key);
        }),
    )
}

/// Under a finished run's reply: Copy, Fork from here when the thread can fork, and the run's
/// facts in mono. A run whose head already says how long it took leaves the time out here.
pub fn turn_end(s: &State, th: &Theme, view: &ThreadView, at: usize, paused: bool) -> El {
    let language = th.language;
    let run = &view.runs[at];
    let headed = s.transcript.timeline.headed.contains(&at);
    let usage = s
        .transcript
        .timeline
        .usage
        .get(&run.id)
        .and_then(|&i| match &view.items[i].body {
            TurnItemBody::Usage { usage } => Some(usage_label(th.language, usage)),
            _ => None,
        });
    let mut facts: Vec<String> = Vec::new();
    let how = match run.status {
        RunStatus::Interrupted => Some(language.tr("Interrupted")),
        RunStatus::Failed if paused => Some(language.tr("Paused")),
        RunStatus::Failed => Some(language.tr("Failed")),
        _ => None,
    };
    facts.extend(how.filter(|_| !headed).map(str::to_owned));

    facts.extend(usage);
    // The reply is gathered when Copy is pressed, so drawing a turn's end never scans the thread.
    let run_id = run.id.clone();
    let copy = parts::icon_button_at(th, &icon::COPY, language.tr("Copy reply"), size::CHIP)
        .key(format!("copy-{}", run.id))
        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
            let Some(view) = s.thread() else { return };
            let reply = view
                .items
                .iter()
                .filter(|i| i.run.as_ref() == Some(&run_id) && i.parent.is_none())
                .filter_map(|i| match &i.body {
                    TurnItemBody::AssistantMessage { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n\n");
            if reply.is_empty() {
                s.transcript.toast = Some(language.tr("This turn has no reply to copy").into());
                return;
            }
            tx.copy(reply);
            s.transcript.toast = Some(language.tr("Copied the reply").into());
        });
    let can_fork = s
        .store
        .shell
        .thread(&view.thread.id)
        .is_some_and(|t| t.sidebar.can.fork);
    let last = view
        .items
        .iter()
        .rev()
        .find(|i| {
            i.run.as_ref() == Some(&run.id)
                && i.parent.is_none()
                && !matches!(i.body, TurnItemBody::Usage { .. })
        })
        .map(|i| i.id.clone());
    // Thread extras (U4): a turn from before the session was cleared can't be forked.
    let before_clear = |item: &ftll_protocol::TurnItemId| {
        view.session_from
            .is_some_and(|from| view.items.iter().any(|i| &i.id == item && i.ordinal < from))
    };
    let last = last.filter(|item| !before_clear(item));
    let fork = can_fork.then_some(last).flatten().map(|item| {
        let thread = view.thread.id.clone();
        parts::icon_button_at(th, &icon::GIT_FORK, language.tr("Fork from here"), size::CHIP)
            .key(format!("fork-{}", run.id))
            .on_press(move |s: &mut State| s.fork_thread(thread.clone(), Some(item.clone())))
    });
    row()
        .key(format!("end-{}", run.id))
        .w_full()
        .h(size::TOOL_LINE)
        .ml(-space::X1)
        .gap(space::X1)
        .center_y()
        .child(copy)
        // N2: the reply read aloud, through the host's speech.
        .children(crate::speech::read_button(s, th, &run.id))
        .children(fork)
        // Projects and scripts: the turn's files put back, after a confirmation.
        .children(
            (!s.transcript.timeline.changes.contains_key(&at))
                .then(|| crate::scripts::view::restore_button(th, run)),
        )
        .children((!facts.is_empty()).then(|| {
            text::caption(th, facts.join(" · "))
                .key("turn-facts")
                .shrink()
                .ml(space::X2)
        }))
}
