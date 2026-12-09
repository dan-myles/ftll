//! Approval and question cards. Pending, a card offers its answers with their shortcuts; answered
//! or expired, it shrinks to what happened.

use ftll_protocol::{
    ApprovalDecision, ApprovalId, ApprovalKind, ItemStatus, Question, TurnItem, TurnItemBody,
};
use rune::{El, TextEdit, col, row, text_input};

use super::{Draft, keys};
use crate::app::State;
use crate::theme::parts::{Keys, Tone};
use crate::theme::{self, Status, Theme, glass, motion, parts, radius, space, text};

/// A web request that may change something, as the satellite names it.
const WEB_SEND: &str = "webfetch_send";

/// Lines of a diff shown before the rest is summarised.
const DIFF_LINES: usize = 16;

/// A card: waiting, the approval surface (rising in as it arrives); otherwise a plain card.
fn frame(key: String, th: &Theme, status: ItemStatus) -> El {
    let body = col().key(key).w_full().gap(space::X2).px(space::X4).py(space::X3);
    match status {
        ItemStatus::Running => motion::rise(glass::approval(th, body)),
        _ => glass::card(th, body),
    }
}

fn heading(th: &Theme, status: ItemStatus, title: String, subagent: Option<&str>) -> El {
    let mark = match status {
        ItemStatus::Running => Status::Waiting,
        ItemStatus::Completed => Status::Done,
        ItemStatus::Failed => Status::Idle,
    };
    row()
        .w_full()
        .gap(space::X2)
        .center_y()
        .child(parts::mark(th, mark))
        .child(text::clipped(th, title, text::UI_STRONG).color(th.ink).shrink())
        .child(row().grow(1.0))
        .children(
            subagent.map(|name| text::line(th, format!("from subagent {name}"), text::UI).color(th.ink3)),
        )
}

/// A pill button. With `keys` (it is what they answer), they show inside it, and a marker keyed
/// `<key>-hint` says so to tests.
fn button(
    th: &Theme,
    key: String,
    label: &str,
    keys: Option<Keys>,
    tone: Tone,
    on: impl Fn(&mut State) + 'static,
) -> El {
    match keys {
        Some(keys) => row()
            .key(format!("{key}-hint"))
            .child(theme::button_keys(th, &key, label, tone, keys).on_press(on)),
        None => theme::button(th, &key, label, tone).on_press(on),
    }
}

/// The lines of a unified diff worth reading: without OpenCode's `Index:` banners.
fn diff_lines(diff: &str) -> Vec<&str> {
    diff.lines()
        .filter(|line| !line.starts_with("Index: ") && !line.starts_with("====") && !line.starts_with('\\'))
        .collect()
}

/// Every file an edit touches: what the request names and every file its diff changes.
fn edited_files(resources: &[String], diff: Option<&str>) -> Vec<String> {
    let mut files: Vec<String> = resources.to_vec();
    for line in diff.map(diff_lines).unwrap_or_default() {
        if let Some(path) = line.strip_prefix("+++ ").or_else(|| line.strip_prefix("--- "))
            && path != "/dev/null"
            && !files.iter().any(|f| f == path)
        {
            files.push(path.to_owned());
        }
    }
    files
}

/// The diff, wrapped so no line is cut off. Folded to its first lines unless `expanded`.
fn diff_view(th: &Theme, id: &ApprovalId, diff: &str, expanded: bool) -> El {
    let lines = diff_lines(diff);
    let shown = if expanded {
        lines.len()
    } else {
        lines.len().min(DIFF_LINES)
    };
    let mut view = glass::well(
        th,
        col()
            .key(format!("diff-{id}"))
            .w_full()
            .px(space::X3)
            .py(space::X2),
        radius::CONTROL,
    );
    for (at, line) in lines.iter().take(shown).enumerate() {
        let color = match line.as_bytes().first() {
            Some(b'+') if !line.starts_with("+++") => th.ok,
            Some(b'-') if !line.starts_with("---") => th.fail,
            Some(b'@') => th.ink3,
            _ => th.ink,
        };
        view = view.child(
            text::para(th, (*line).to_owned(), text::CODE)
                .key(format!("diff-{id}-{at}"))
                .color(color)
                .selectable(true),
        );
    }
    if lines.len() > DIFF_LINES {
        let label = if expanded {
            "Show less".to_owned()
        } else {
            format!("Show all {} lines", lines.len())
        };
        let toggled = id.clone();
        view = view.child(
            row()
                .key(format!("diff-more-{id}"))
                .role("button")
                .label(label.clone())
                .focusable(true)
                .pt(space::X2)
                .child(text::line(th, label, text::UI).color(th.ink))
                .on_press(move |s: &mut State| s.toggle_diff(&toggled)),
        );
    }
    view
}

/// "Always allow" names what it allows and where it lasts: FTLL adds it to this thread's rules.
fn always_label(action: &str, kind: ApprovalKind, always: &[String]) -> String {
    if always.iter().all(|pattern| pattern == "*") {
        let what = match kind {
            ApprovalKind::Command => "commands".to_owned(),
            ApprovalKind::FileEdit => "edits".to_owned(),
            ApprovalKind::Other => format!("{action} requests"),
        };
        format!("Always allow {what} in this thread")
    } else {
        format!("Always allow {} in this thread", always.join(", "))
    }
}

fn outcome(status: ItemStatus, decision: Option<ApprovalDecision>) -> &'static str {
    match (status, decision) {
        (_, Some(ApprovalDecision::Once)) => "Approved once",
        (_, Some(ApprovalDecision::Always)) => "Always allowed in this thread",
        (_, Some(ApprovalDecision::Reject)) => "Declined",
        (ItemStatus::Failed, None) => "Expired: the agent stopped waiting",
        _ => "Closed",
    }
}

pub fn approval(item: &TurnItem, s: &State, th: &Theme) -> El {
    let TurnItemBody::ApprovalRequest {
        approval,
        action,
        resources,
        decision,
        kind,
        always,
        diff,
        reason,
        subagent,
    } = &item.body
    else {
        unreachable!("only approval requests come here")
    };
    let pending = item.status == ItemStatus::Running;
    let files = match kind {
        ApprovalKind::FileEdit => edited_files(resources, diff.as_deref()),
        _ => Vec::new(),
    };
    let title = match kind {
        ApprovalKind::Command => "Run a command".to_owned(),
        ApprovalKind::FileEdit => match files.as_slice() {
            [path] => format!("Edit {path}"),
            _ => format!("Edit {} files", files.len()),
        },
        ApprovalKind::Other if action == WEB_SEND => "Send a web request".to_owned(),
        ApprovalKind::Other => format!("Use {action}"),
    };
    let mut card = frame(format!("approval-{approval}"), th, item.status).child(heading(
        th,
        item.status,
        title,
        subagent.as_deref(),
    ));
    let target = match kind {
        ApprovalKind::Command => resources
            .iter()
            .map(|c| format!("$ {c}"))
            .collect::<Vec<_>>()
            .join("\n"),
        ApprovalKind::FileEdit => files.join("\n"),
        ApprovalKind::Other => resources.join("\n"),
    };
    if !target.is_empty() {
        card = card.child(
            text::para(th, target, text::CODE)
                .key(format!("target-{approval}"))
                .color(th.ink)
                .selectable(true),
        );
    }
    card = card.children(
        reason
            .as_ref()
            .map(|why| text::para(th, why.clone(), text::UI).color(th.ink2)),
    );
    if !pending {
        return card.child(
            text::line(th, outcome(item.status, *decision), text::UI)
                .key(format!("outcome-{approval}"))
                .color(th.ink3),
        );
    }
    let expanded = s.approvals.expanded.contains(approval);
    // Shortcuts answer the oldest waiting request, so only its card shows them.
    let target = s.pending().next().is_some_and(|oldest| oldest.id == item.id);
    card = card.children(
        diff.as_deref()
            .map(|diff| diff_view(th, approval, diff, expanded)),
    );
    let id = approval.clone();
    let on = move |decision: ApprovalDecision| {
        let id: ApprovalId = id.clone();
        move |s: &mut State| s.respond_approval(id.clone(), decision)
    };
    let mut actions = row().w_full().gap(space::X2).child(button(
        th,
        format!("approve-{approval}"),
        "Approve once",
        target.then_some(keys::ONCE),
        Tone::Primary,
        on(ApprovalDecision::Once),
    ));
    if !always.is_empty() {
        actions = actions.child(button(
            th,
            format!("always-{approval}"),
            &always_label(action, *kind, always),
            target.then_some(keys::ALWAYS),
            Tone::Secondary,
            on(ApprovalDecision::Always),
        ));
    }
    actions = actions.child(button(
        th,
        format!("decline-{approval}"),
        "Decline",
        target.then_some(keys::DENY),
        Tone::Secondary,
        on(ApprovalDecision::Reject),
    ));
    let globs = always.iter().any(|pattern| pattern.contains(['*', '?']));
    card.child(actions).children(globs.then(|| {
        text::para(
            th,
            "In \u{201c}Always allow\u{201d}, * and ? match any text, quotes included.",
            text::UI,
        )
        .key(format!("glob-note-{approval}"))
        .color(th.ink3)
    }))
}

fn option_row(
    th: &Theme,
    key: String,
    picked: bool,
    multiple: bool,
    label: &str,
    description: Option<&str>,
    highlighted: bool,
) -> El {
    let mark = match (multiple, picked) {
        (false, true) => "●",
        (false, false) => "○",
        (true, true) => "☑",
        (true, false) => "☐",
    };
    let line = row()
        .key(key)
        .role(if multiple { "checkbox" } else { "radio" })
        .label(label)
        .focusable(true)
        .w_full()
        .gap(space::X2)
        .px(space::X2)
        .py(space::X1)
        .center_y()
        .radius(radius::CONTROL)
        .border(1.0, if highlighted { th.line_strong } else { th.raised })
        .child(text::line(th, mark, text::UI).color(if picked { th.ink } else { th.ink3 }))
        .child(text::line(th, label.to_owned(), text::UI).color(th.ink))
        .children(
            description
                .filter(|d| *d != label)
                .map(|d| text::clipped(th, d.to_owned(), text::UI).color(th.ink3).shrink()),
        )
        .child(row().grow(1.0))
        .children(highlighted.then(|| parts::key_cap(th, Keys::Return)));
    if picked {
        glass::lit(th, line)
    } else {
        motion::hover(line, th.hover)
    }
}

fn pending_question(
    th: &Theme,
    id: &ApprovalId,
    index: usize,
    question: &Question,
    draft: Option<&Draft>,
    highlight: Option<usize>,
) -> El {
    let mut block = col()
        .key(format!("question-{id}-{index}"))
        .w_full()
        .gap(space::X1)
        .child(
            row()
                .gap(space::X2)
                .child(text::line(th, question.header.clone(), text::UI_STRONG).color(th.ink))
                .children(
                    question
                        .multiple
                        .then(|| text::line(th, "pick any", text::UI).color(th.ink3)),
                ),
        )
        .children(
            (question.question != question.header)
                .then(|| text::para(th, question.question.clone(), text::UI).color(th.ink)),
        );
    for (at, option) in question.options.iter().enumerate() {
        let picked = draft.is_some_and(|d| d.is_picked(question, &option.value));
        let (request, owned) = (id.clone(), question.clone());
        let value = option.value.clone();
        block = block.child(
            option_row(
                th,
                format!("option-{id}-{index}-{at}"),
                picked,
                question.multiple,
                &option.label,
                option.description.as_deref(),
                highlight == Some(at),
            )
            .on_press(move |s: &mut State| s.pick(&request, &owned, &value)),
        );
    }
    if question.custom {
        let empty = TextEdit::default();
        let typed = draft.and_then(|d| d.typed.get(&question.key)).unwrap_or(&empty);
        let (request, key, submit_request) = (id.clone(), question.key.clone(), id.clone());
        block = block.child(
            text_input(typed, th.text(text::UI))
                .key(format!("typed-{id}-{index}"))
                .label(format!("Your answer to {}", question.header))
                .placeholder(
                    if question.options.is_empty() {
                        "Type your answer"
                    } else {
                        "Or type your own answer"
                    },
                    th.ink3,
                )
                .color(th.ink)
                .w_full()
                .min_h(32.0)
                .padding(space::X2)
                .radius(radius::CONTROL)
                .fill(th.well)
                .border(1.0, th.line)
                .on_edit(move |s: &mut State| s.typed_answer(&request, &key))
                .on_submit(move |s: &mut State, _| s.submit_answers(submit_request.clone())),
        );
    }
    block
}

pub fn question(item: &TurnItem, s: &State, th: &Theme) -> El {
    let TurnItemBody::UserInputRequest {
        request,
        title,
        questions,
        answers,
        subagent,
    } = &item.body
    else {
        unreachable!("only questions come here")
    };
    let mut card = frame(format!("questions-{request}"), th, item.status).child(heading(
        th,
        item.status,
        title.clone(),
        subagent.as_deref(),
    ));
    if item.status != ItemStatus::Running {
        let summary = match (item.status, answers) {
            (_, Some(answers)) => {
                for question in questions {
                    let given = answers
                        .get(&question.key)
                        .map(|v| v.join(", "))
                        .unwrap_or_default();
                    let given = if given.is_empty() {
                        "No answer".to_owned()
                    } else {
                        given
                    };
                    card = card.child(
                        row()
                            .w_full()
                            .gap(space::X2)
                            .child(text::line(th, question.header.clone(), text::UI).color(th.ink3))
                            .child(text::para(th, given, text::UI).color(th.ink).grow(1.0).shrink()),
                    );
                }
                "Answered"
            }
            (ItemStatus::Failed, None) => "Expired: the agent stopped waiting",
            _ => "Dismissed",
        };
        return card.child(
            text::line(th, summary, text::UI)
                .key(format!("outcome-{request}"))
                .color(th.ink3),
        );
    }
    let draft = s.approvals.drafts.get(request);
    if questions.is_empty() {
        card = card.child(
            text::para(
                th,
                "The agent asked for something FTLL can't show yet. Dismiss it to let the agent go on.",
                text::UI,
            )
            .color(th.ink2),
        );
    }
    // Shortcuts answer the oldest waiting request, so only its card shows them.
    let target = s.pending().next().is_some_and(|oldest| oldest.id == item.id);
    let highlight = s.highlighted(request).filter(|_| target);
    for (index, question) in questions.iter().enumerate() {
        card = card.child(pending_question(
            th,
            request,
            index,
            question,
            draft,
            highlight.filter(|(q, _)| *q == index).map(|(_, o)| o),
        ));
    }
    let (submit, dismiss) = (request.clone(), request.clone());
    let mut actions = row().w_full().gap(space::X2);
    if !questions.is_empty() {
        let key = format!("submit-{request}");
        // ↵ submits when no option is highlighted.
        let keys = (target && highlight.is_none()).then_some(keys::ONCE);
        let on = move |s: &mut State| s.submit_answers(submit.clone());
        let button = match keys {
            Some(keys) => theme::button_keys(th, &key, "Submit", Tone::Primary, keys),
            None => theme::button(th, &key, "Submit", Tone::Primary),
        }
        .disabled(!s.can_submit(request))
        .on_press(on);
        actions = actions.child(match keys {
            Some(_) => row().key(format!("{key}-hint")).child(button),
            None => button,
        });
    }
    actions = actions.child(button(
        th,
        format!("dismiss-{request}"),
        "Dismiss",
        None,
        Tone::Secondary,
        move |s: &mut State| s.dismiss_questions(dismiss.clone()),
    ));
    card.child(actions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn always_says_what_it_allows_and_that_it_lasts_for_the_thread() {
        assert_eq!(
            always_label("edit", ApprovalKind::FileEdit, &["*".into()]),
            "Always allow edits in this thread"
        );
        assert_eq!(
            always_label("shell", ApprovalKind::Command, &["git push *".into()]),
            "Always allow git push * in this thread"
        );
    }
}

#[cfg(test)]
mod files {
    use super::*;

    #[test]
    fn every_file_a_multi_file_edit_touches_is_listed() {
        let diff = "--- a.rs\n+++ a.rs\n@@ -1 +1 @@\n-x\n+y\n--- /dev/null\n+++ b.rs\n@@ -0,0 +1 @@\n+z\n";
        assert_eq!(edited_files(&["a.rs".into()], Some(diff)), ["a.rs", "b.rs"]);
    }
}
