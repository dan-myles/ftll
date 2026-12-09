//! One transcript entry per turn item. Deliberately plain: user messages, assistant markdown, and
//! a one-line summary for everything else. Richer rendering belongs to the transcript's own work.

use ftll_protocol::{ItemStatus, TurnItem, TurnItemBody};
use rune::tok::{radius, type_};
use rune::{El, col, row, text};
use rune_kit::{Kit, Markdown};

use crate::theme::{self, Palette};

pub fn view(item: &TurnItem, p: &Palette) -> El {
    let key = format!("item-{}", item.id);
    match &item.body {
        TurnItemBody::UserMessage { text: body } => row().key(key).w_full().child(row().grow(1.0)).child(
            col()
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
                ),
        ),
        TurnItemBody::AssistantMessage {
            text: body,
            streaming,
        } => {
            let kit = Kit::neutral(p.dark);
            col().key(key).w_full().child(
                Markdown::new(body.clone())
                    .streaming(*streaming)
                    .selectable(true)
                    .build(&kit),
            )
        }
        TurnItemBody::Reasoning { text: body, .. } => {
            summary(key, p, item.status, "Thinking", first_line(body))
        }
        TurnItemBody::CommandExecution {
            command, exit_code, ..
        } => {
            let detail = match exit_code {
                Some(code) if *code != 0 => format!("{command}  (exit {code})"),
                _ => command.clone(),
            };
            summary(key, p, item.status, "Ran", detail)
        }
        TurnItemBody::FileChange { path } => summary(key, p, item.status, "Edited", path.clone()),
        TurnItemBody::Tool { name, .. } => summary(key, p, item.status, "Used", name.clone()),
        TurnItemBody::ApprovalRequest {
            action,
            resources,
            decision,
            ..
        } => {
            let label = match decision {
                None => "Wants to",
                Some(ftll_protocol::ApprovalDecision::Reject) => "Denied",
                Some(_) => "Allowed",
            };
            summary(
                key,
                p,
                item.status,
                label,
                format!("{action} {}", resources.join(", ")),
            )
        }
        TurnItemBody::Error { message } => row()
            .key(key)
            .w_full()
            .child(text(message.clone()).font(type_::BODY).color(p.danger).wrap()),
        TurnItemBody::SystemNotice { message } => summary(key, p, item.status, "Note", message.clone()),
    }
}

/// The first line of a markdown body, without the heading or emphasis marks around it.
fn first_line(body: &str) -> String {
    body.lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or_default()
        .trim()
        .trim_start_matches('#')
        .trim_matches(|c: char| c == '*' || c == '_' || c.is_whitespace())
        .to_owned()
}

fn summary(key: String, p: &Palette, status: ItemStatus, verb: &str, detail: String) -> El {
    let color = match status {
        ItemStatus::Running => p.running,
        ItemStatus::Completed => p.control,
        ItemStatus::Failed => p.danger,
    };
    row()
        .key(key)
        .w_full()
        .gap(8.0)
        .center_y()
        .child(theme::dot(color))
        .child(text(verb.to_owned()).font(type_::LABEL).color(p.muted).nowrap())
        .child(text(detail).font(type_::BODY.mono()).color(p.muted).truncate())
}
