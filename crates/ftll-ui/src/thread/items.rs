//! Every turn item that is drawn on its own: messages, reasoning, plans, subagents, dividers, and
//! the line that ends a turn.

use ftll_client::ThreadView;
use ftll_protocol::{ItemStatus, Run, RunStatus, TodoStatus, TokenUsage, TurnItem, TurnItemBody};
use rune::tok::{radius, type_};
use rune::{El, Tx, col, row, text};

use super::{diff, markdown, tools};
use crate::app::State;
use crate::theme::{self, Palette};

/// The tone an open subagent card and its work sit on together.
pub fn group_tone(p: &Palette) -> rune::Color {
    p.card.alpha(0.55)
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

pub fn view(s: &State, p: &Palette, view: &ThreadView, index: usize) -> El {
    let item = &view.items[index];
    let key = format!("item-{}", item.id);
    match &item.body {
        TurnItemBody::UserMessage { text: body } => {
            let current = s.transcript.find.as_ref().and_then(|f| f.current_item()) == Some(&item.id);
            let mut bubble = col()
                .max_w(560.0)
                .px(14.0)
                .py(10.0)
                .radius(radius::LG)
                .fill(p.card)
                .child(
                    text(body.clone())
                        .font(type_::BODY)
                        .color(p.text)
                        .wrap()
                        .selectable(true),
                );
            if marks(s, item).is_some() {
                bubble = bubble.border(if current { 2.0 } else { 1.0 }, p.accent);
            }
            row().key(key).w_full().child(row().grow(1.0)).child(bubble)
        }
        TurnItemBody::AssistantMessage {
            text: body,
            streaming,
        } => col().key(key).w_full().child(markdown::message(
            s,
            p,
            item.id.as_str(),
            body,
            *streaming,
            marks(s, item),
        )),
        TurnItemBody::Reasoning {
            text: body,
            streaming,
        } => reasoning(s, p, item, body, *streaming, marks(s, item)),
        TurnItemBody::FileChange { path, diffs } => diff::view(s, p, item, path, diffs),
        TurnItemBody::CommandExecution { .. } | TurnItemBody::Tool { .. } => tools::call(s, p, item),
        TurnItemBody::ApprovalRequest {
            action,
            resources,
            decision,
            ..
        } => {
            // The Approvals unit draws these with their buttons; this keeps them visible meanwhile.
            let label = match decision {
                None => "Wants to",
                Some(ftll_protocol::ApprovalDecision::Reject) => "Denied",
                Some(_) => "Allowed",
            };
            col().key(key).w_full().child(tools::line_row(
                s,
                p,
                item,
                label,
                &format!("{action} {}", resources.join(", ")),
                None,
            ))
        }
        TurnItemBody::Error { message } => banner(key, p, p.danger, "Error", message),
        TurnItemBody::SystemNotice { message } => banner(key, p, p.muted, "Note", message),
        TurnItemBody::TodoList { todos } => {
            let done = todos.iter().filter(|t| t.status == TodoStatus::Completed).count();
            let mut list = col()
                .key(key)
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(4.0)
                .radius(radius::MD)
                .border(1.0, p.border)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(text("Plan").font(type_::LABEL).color(p.text))
                        .child(
                            text(format!("{done} of {} done", todos.len()))
                                .font(type_::LABEL)
                                .color(p.muted),
                        ),
                );
            for (n, todo) in todos.iter().enumerate() {
                let (mark, color) = match todo.status {
                    TodoStatus::Completed => ("✓", p.muted),
                    TodoStatus::InProgress => ("●", p.text),
                    TodoStatus::Pending => ("○", p.text),
                    TodoStatus::Cancelled => ("✕", p.muted),
                };
                list = list.child(
                    row()
                        .key(format!("todo-{n}"))
                        .w_full()
                        .gap(8.0)
                        .child(
                            text(mark)
                                .font(type_::BODY)
                                .color(if todo.status == TodoStatus::InProgress {
                                    p.running
                                } else {
                                    p.muted
                                })
                                .w(14.0),
                        )
                        .child(
                            text(todo.content.clone())
                                .font(type_::BODY)
                                .color(color)
                                .wrap()
                                .grow(1.0)
                                .shrink(),
                        ),
                );
            }
            list
        }
        TurnItemBody::Subagent { .. } => subagent(s, p, view, index),
        TurnItemBody::Compaction { reason, summary } => {
            let label = match item.status {
                ItemStatus::Running => "Compacting the conversation…".to_owned(),
                ItemStatus::Failed => "Compaction failed".to_owned(),
                ItemStatus::Completed => format!("Conversation compacted ({reason})"),
            };
            let toggle = format!("compaction-{}", item.id);
            let open = s.transcript.is_expanded(&toggle);
            let mut el = col().key(key).w_full().gap(6.0).child(divider(
                p,
                &label,
                summary.is_some().then_some(toggle),
            ));
            if open && let Some(summary) = summary {
                el = el.child(markdown::view(p, summary, false, None));
            }
            el
        }
        TurnItemBody::Usage { .. } => col().key(key),
    }
}

fn banner(key: String, p: &Palette, color: rune::Color, label: &str, message: &str) -> El {
    row()
        .key(key)
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .radius(radius::MD)
        .fill(color.alpha(0.10))
        .child(text(label.to_owned()).font(type_::LABEL).color(color).nowrap())
        .child(
            text(message.to_owned())
                .font(type_::BODY)
                .color(p.text)
                .wrap()
                .grow(1.0)
                .shrink()
                .selectable(true),
        )
}

/// A thin rule with a label in it; with `toggle`, a press opens what it summarises.
fn divider(p: &Palette, label: &str, toggle: Option<String>) -> El {
    let rule = || rune::el().h(1.0).grow(1.0).fill(p.border);
    let mut el = row()
        .w_full()
        .h(24.0)
        .gap(10.0)
        .center_y()
        .child(rule())
        .child(text(label.to_owned()).font(type_::LABEL).color(p.muted).nowrap())
        .child(rule());
    if let Some(key) = toggle {
        el = el
            .role("button")
            .label(label.to_owned())
            .focusable(true)
            .on_press(move |s: &mut State| s.toggle(&key));
    }
    el
}

fn reasoning(
    s: &State,
    p: &Palette,
    item: &TurnItem,
    body: &str,
    streaming: bool,
    marks: Option<markdown::Marks<'_>>,
) -> El {
    let toggle = format!("reasoning-{}", item.id);
    let open = s.transcript.is_expanded(&toggle);
    let label = match (streaming, tools::duration(item)) {
        (true, _) => "Thinking…".to_owned(),
        (false, Some(took)) => format!("Thought for {took}"),
        (false, None) => "Thought".to_owned(),
    };
    let header = row()
        .key(format!("reasoning-toggle-{}", item.id))
        .role("button")
        .label(label.clone())
        .focusable(true)
        .h(24.0)
        .gap(6.0)
        .center_y()
        .child(text(label).font(type_::LABEL).color(p.muted))
        .child(
            text(if open { "▾" } else { "▸" })
                .font(type_::LABEL)
                .color(p.muted),
        )
        .on_press(move |s: &mut State| s.toggle(&toggle));
    let mut el = col()
        .key(format!("item-{}", item.id))
        .w_full()
        .gap(4.0)
        .child(header);
    if open {
        el = el.child(
            col()
                .w_full()
                .pl(12.0)
                .child(markdown::view(p, body, streaming, marks)),
        );
    } else if streaming {
        let lines: Vec<&str> = body.trim_end().lines().collect();
        let tail = lines[lines.len().saturating_sub(THINKING_TAIL)..].join("\n");
        el = el.child(
            text(tail)
                .key("thinking-tail")
                .font(type_::LABEL)
                .color(p.muted)
                .wrap()
                .pl(12.0),
        );
    }
    el
}

fn subagent(s: &State, p: &Palette, view: &ThreadView, index: usize) -> El {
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
    let status = match item.status {
        ItemStatus::Running => "Working".to_owned(),
        ItemStatus::Failed => "Failed".to_owned(),
        ItemStatus::Completed => tools::duration(item).map_or("Done".to_owned(), |d| format!("Done in {d}")),
    };
    let header = row()
        .key(format!("subagent-header-{}", item.id))
        .role("button")
        .label(format!("Subagent {description}"))
        .focusable(true)
        .w_full()
        .gap(8.0)
        .center_y()
        .child(theme::dot(match item.status {
            ItemStatus::Running => p.running,
            ItemStatus::Failed => p.danger,
            ItemStatus::Completed => p.control,
        }))
        .child(
            text(if agent.is_empty() {
                "subagent".to_owned()
            } else {
                agent.clone()
            })
            .font(type_::LABEL.mono())
            .color(p.muted)
            .nowrap(),
        )
        .child(
            text(description.clone())
                .font(type_::BODY)
                .color(p.text)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .child(
            text(format!(
                "{status} · {count} {}",
                if count == 1 { "step" } else { "steps" }
            ))
            .font(type_::LABEL)
            .color(p.muted)
            .nowrap(),
        )
        .child(
            text(if open { "▾" } else { "▸" })
                .font(type_::LABEL)
                .color(p.muted),
        )
        .on_press(move |s: &mut State| s.toggle(&toggle));
    // Open, the card and its work share one tone, so they read as one group without a box
    // inside a box; closed, it is a bordered card.
    let mut card = col()
        .key(format!("item-{}", item.id))
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .radius(radius::MD);
    card = match open {
        true => card.fill(group_tone(p)),
        false => card.border(1.0, p.border),
    }
    .child(header);
    if open && !prompt.is_empty() {
        card = card.child(
            text(prompt.clone())
                .key("subagent-prompt")
                .font(type_::LABEL)
                .color(p.muted)
                .wrap(),
        );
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
                .child(markdown::view(p, result, false, None)),
        );
    }
    card
}

/// `12.4k in · 1.3k out · $0.02`.
pub fn usage_label(usage: &TokenUsage) -> String {
    let k = |n: u64| {
        if n >= 1000 {
            format!("{:.1}k", n as f64 / 1000.0)
        } else {
            n.to_string()
        }
    };
    let mut label = format!(
        "{} in · {} out",
        k(usage.input + usage.cache_read),
        k(usage.output + usage.reasoning)
    );
    if usage.cost > 0.0 {
        label.push_str(&format!(" · ${:.2}", usage.cost));
    }
    label
}

/// Where a turn ended: how, after how long, at what cost, and Copy for its reply.
pub fn turn_end(s: &State, p: &Palette, view: &ThreadView, run: &Run) -> El {
    let elapsed = run.ended_at.map(|end| tools::format_ms(end - run.started_at));
    let usage = s
        .transcript
        .timeline
        .usage
        .get(&run.id)
        .and_then(|&i| match &view.items[i].body {
            TurnItemBody::Usage { usage } => Some(usage_label(usage)),
            _ => None,
        });
    let mut facts: Vec<String> = Vec::new();
    let how = match run.status {
        RunStatus::Interrupted => Some("Interrupted"),
        RunStatus::Failed => Some("Failed"),
        _ => None,
    };
    facts.extend(how.map(str::to_owned));
    facts.extend(elapsed);
    facts.extend(usage);
    let color = if how.is_some() { p.danger } else { p.muted };
    let mut el = row()
        .key(format!("end-{}", run.id))
        .w_full()
        .h(26.0)
        .gap(10.0)
        .center_y()
        .child(
            text(facts.join(" · "))
                .key("turn-facts")
                .font(type_::LABEL)
                .color(color)
                .nowrap(),
        );
    // The reply is gathered when Copy is pressed, so drawing a turn's end never scans the thread.
    {
        let run_id = run.id.clone();
        el = el.child(
            row()
                .key(format!("copy-{}", run.id))
                .role("button")
                .label("Copy reply")
                .focusable(true)
                .px(8.0)
                .h(22.0)
                .center()
                .radius(radius::SM)
                .hover_fill(p.hover)
                .child(text("Copy").font(type_::LABEL).color(p.muted))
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
                        s.transcript.toast = Some("This turn has no reply to copy".into());
                        return;
                    }
                    tx.copy(reply);
                    s.transcript.toast = Some("Copied the reply".into());
                }),
        );
    }
    if how.is_some() {
        return col()
            .key(format!("end-{}", run.id))
            .w_full()
            .child(divider(p, &facts.join(" · "), None).key("turn-facts"));
    }
    el
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_reads_in_thousands_and_dollars() {
        let usage = TokenUsage {
            input: 5_712,
            output: 869,
            reasoning: 230,
            cache_read: 40_832,
            cache_write: 0,
            cost: 0.0,
        };
        assert_eq!(usage_label(&usage), "46.5k in · 1.1k out");
        assert_eq!(
            usage_label(&TokenUsage { cost: 0.25, ..usage }),
            "46.5k in · 1.1k out · $0.25"
        );
    }
}
