//! Approval and question cards. Pending, a card offers its answers with their shortcuts; answered
//! or expired, it shrinks to what happened.

use crate::i18n::Translate;
use ftll_protocol::{
    ApprovalDecision, ApprovalId, ApprovalKind, ItemStatus, Question, TurnItem, TurnItemBody,
};
use rune::{El, TextEdit, col, row, text_input};

use super::{Draft, inbox, keys};
use crate::app::State;
use crate::theme::parts::{Keys, Tone};
use crate::theme::{self, Status, Theme, glass, icon, motion, parts, radius, size, space, text};

/// A web request that may change something, as the satellite names it.
const WEB_SEND: &str = "webfetch_send";

/// Lines of a diff shown before the rest is summarised.
const DIFF_LINES: usize = 16;

/// Keep a common frame while a new question and its actions take over.
pub(super) fn frame(key: String, s: &State, th: &Theme, answers_keys: bool, body: El, actions: El) -> El {
    if answers_keys && crate::queue::view::showing(s) {
        return col()
            .key("inbox-frame")
            .w_full()
            .motion(motion::SNAP)
            .gap(size::NEW_THREAD_GAP)
            .child(
                col()
                    .key("inbox-content")
                    .w_full()
                    .motion(motion::SNAP)
                    // A different heading can move this whole frame during the swap.
                    .child(motion::screen(body.w_full().key(key.clone()))),
            )
            .child(
                row()
                    .key("inbox-answers")
                    .w_full()
                    .motion(motion::SNAP)
                    .child(motion::screen(actions.key(format!("actions-{key}")))),
            );
    }
    motion::rise(waiting_frame(th, body.key(key).child(actions), answers_keys))
        .transition_motion(motion::SETTLE, rune::Anim::INSTANT)
        .motion_intent(rune::MotionIntent::CUT)
}

fn waiting_frame(th: &Theme, panel: El, answers_keys: bool) -> El {
    let card = glass::approval(
        th,
        panel
            .w_full()
            .px(space::X4 + 2.0)
            .pt(space::X3 + 2.0)
            .pb(space::X4),
    );
    if answers_keys {
        parts::ticks(card, th.signal, "approval")
    } else {
        card
    }
}

/// The card's head: the waiting mark and "Waiting on you" in amber, and who asked when a
/// subagent did.
fn head(th: &Theme, subagent: Option<&str>) -> El {
    row()
        .w_full()
        .h(size::TOOL_LINE - space::X1)
        .gap(space::X2)
        .center_y()
        .child(parts::mark(th, Status::Waiting))
        .child(text::line(th, th.tr("Waiting on you"), text::UI).color(th.signal))
        .child(row().grow(1.0))
        .children(subagent.map(|name| {
            row()
                .gap(space::X1 + 2.0)
                .center_y()
                .child(icon::small(&icon::BOT, th.ink3))
                .child(
                    text::line(th, localized!(th, "from {name}", "de {name}"), text::FIGURE).color(th.ink3),
                )
        }))
}

/// Tool requests in the Inbox share the waiting frame and heading with a question.
pub(crate) fn waiting_request(th: &Theme, key: String) -> El {
    let body = col().key(key).gap(space::X3).child(head(th, None));
    motion::rise(waiting_frame(th, body, true))
}

/// What it asks, in the transcript's own voice: `READ_STRONG`, never a title.
fn ask(th: &Theme, words: String) -> El {
    text::para(th, words, text::READ_STRONG).color(th.ink)
}

/// An answered or expired card: one transcript line, as a tool's. Its mark, what happened, and
/// on what in mono.
fn settled(
    th: &Theme,
    key: String,
    outcome_key: String,
    ok: bool,
    outcome: String,
    detail: (String, bool),
) -> El {
    let (detail, mono) = detail;
    // Settled is history: a quiet check or cross, never the alarm of a failure.
    let lead = rune::el().size(icon::SMALL, icon::SMALL).center().child(if ok {
        icon::small(&icon::CHECK, th.ink3)
    } else {
        parts::glyph(parts::Glyph::Close, th.ink3)
    });
    motion::words(th, row().key(format!("{key}.settled")))
        .w_full()
        .h(size::TOOL_LINE)
        .gap(space::X2)
        .center_y()
        .child(lead)
        .child(text::line(th, outcome, text::UI).key(outcome_key).color(th.ink2))
        .child(
            text::clipped(th, detail, if mono { text::CODE } else { text::UI })
                .color(th.ink3)
                .shrink(),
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

/// Keep the reason on the control itself for both hover and assistive technology.
pub(crate) fn offline_button(th: &Theme, key: String, label: &str, tone: Tone) -> El {
    let reason = localized!(
        th,
        "Approvals can't be answered while offline.",
        "No puedes responder a las solicitudes de aprobación sin conexión."
    );
    parts::Button::new(label)
        .tone(tone)
        .look(parts::Look::Disabled)
        .build(th)
        .key(key)
        .label(format!("{label}. {reason}"))
        .help(reason)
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
            th.tr("Show less").to_owned()
        } else {
            localized!(th, "Show all {} lines", "Mostrar las {} líneas", lines.len())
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
pub(super) fn always_label(
    language: crate::theme::Language,
    action: &str,
    kind: ApprovalKind,
    always: &[String],
) -> String {
    if always.iter().all(|pattern| pattern == "*") {
        let what = match kind {
            ApprovalKind::Command => language.tr("commands").to_owned(),
            ApprovalKind::FileEdit => language.tr("edits").to_owned(),
            ApprovalKind::Other => localized!(language, "{action} requests", "solicitudes de {action}"),
        };
        localized!(
            language,
            "Always allow {what} in this thread",
            "Permitir siempre {what} en este hilo"
        )
    } else {
        localized!(
            language,
            "Always allow {} in this thread",
            "Permitir siempre {} en este hilo",
            always.join(", ")
        )
    }
}

/// What became of a request, and whether it went ahead.
fn outcome(status: ItemStatus, decision: Option<ApprovalDecision>) -> (&'static str, bool) {
    match (status, decision) {
        (_, Some(ApprovalDecision::Once)) => ("Allowed once", true),
        (_, Some(ApprovalDecision::Always)) => ("Always allowed here", true),
        (_, Some(ApprovalDecision::Reject)) => ("Denied", false),
        (ItemStatus::Failed, None) => ("Expired, the agent stopped waiting", false),
        _ => ("Closed", false),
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
    let target = match kind {
        ApprovalKind::Command => resources.join("\n"),
        ApprovalKind::FileEdit => files.join("\n"),
        ApprovalKind::Other => resources.join("\n"),
    };
    if !pending {
        let (said, ok) = outcome(item.status, *decision);
        let said = th.tr(said);
        let detail = match (kind, files.as_slice()) {
            (ApprovalKind::FileEdit, [one]) => one.clone(),
            (ApprovalKind::FileEdit, [first, rest @ ..]) => {
                localized!(th, "{first} and {} more", "{first} y {} más", rest.len())
            }
            _ => resources.first().cloned().unwrap_or_else(|| action.clone()),
        };
        return settled(
            th,
            format!("approval-{approval}"),
            format!("outcome-{approval}"),
            ok,
            said.to_owned(),
            (detail, true),
        );
    }
    if let Some(key) = s.queue_request(approval) {
        let diff = diff
            .as_deref()
            .map(|diff| diff_view(th, approval, diff, s.approvals.expanded.contains(approval)));
        return inbox::approval(s, th, item, key, diff);
    }
    let ask_words = match kind {
        ApprovalKind::Command if resources.len() > 1 => th.tr("Run these commands?").to_owned(),
        ApprovalKind::Command => th.tr("Run this command?").to_owned(),
        ApprovalKind::FileEdit => match files.as_slice() {
            [_] => th.tr("Make this edit?").to_owned(),
            _ => localized!(
                th,
                "Edit these {} files?",
                "¿Editar estos {} archivos?",
                files.len()
            ),
        },
        ApprovalKind::Other if action == WEB_SEND => th.tr("Send this web request?").to_owned(),
        ApprovalKind::Other => localized!(th, "Use {action}?", "¿Usar {action}?"),
    };
    // Shortcuts answer the oldest waiting request, so only its card shows them.
    let answers_keys = s.pending().next().is_some_and(|oldest| oldest.id == item.id);
    let mut card = col()
        .gap(space::X3)
        .child(head(th, subagent.as_deref()))
        .child(ask(th, ask_words));
    if !target.is_empty() {
        let shown = match kind {
            ApprovalKind::Command => target
                .lines()
                .map(|c| format!("$ {c}"))
                .collect::<Vec<_>>()
                .join("\n"),
            _ => target,
        };
        card = card.child(glass::well(
            th,
            col().w_full().px(space::X3).py(space::X2).child(
                text::para(th, shown, text::CODE)
                    .key(format!("target-{approval}"))
                    .color(th.ink)
                    .selectable(true),
            ),
            radius::CONTROL,
        ));
    }
    card = card.children(
        reason
            .as_ref()
            .map(|why| text::para(th, why.clone(), text::UI).color(th.ink2)),
    );
    let expanded = s.approvals.expanded.contains(approval);
    card = card.children(
        diff.as_deref()
            .map(|diff| diff_view(th, approval, diff, expanded)),
    );
    let choice = |name: &str, label: &str, shortcut, tone, decision| {
        let key = format!("{name}-{approval}");
        if !s.can_approve() {
            return offline_button(th, key, label, tone);
        }
        let id = approval.clone();
        let button = button(th, key, label, answers_keys.then_some(shortcut), tone, move |s| {
            s.respond_approval(id.clone(), decision)
        });
        if decision == ApprovalDecision::Always {
            button.help(localized!(
                th,
                "{}. * and ? match any text, quotes included.",
                "{}. * y ? coinciden con cualquier texto, incluidas las comillas.",
                always_label(th.language, action, *kind, always)
            ))
        } else {
            button
        }
    };
    // What "Always" lets through, when it is narrower than everything of its kind.
    let scope = (!always.is_empty() && !always.iter().all(|p| p == "*")).then(|| {
        text::clipped(
            th,
            localized!(th, "Always covers {}", "Siempre incluye {}", always.join(", ")),
            text::FIGURE,
        )
        .key(format!("glob-note-{approval}"))
        .color(th.ink3)
        .shrink()
    });
    let mut actions = row()
        .w_full()
        .min_h(32.0)
        .gap(space::X2)
        .center_y()
        .children(scope)
        .child(row().grow(1.0))
        .child(choice(
            "decline",
            th.tr("Deny"),
            keys::DENY,
            Tone::Quiet,
            ApprovalDecision::Reject,
        ));
    if !always.is_empty() {
        actions = actions.child(choice(
            "always",
            th.tr("Always in this thread"),
            keys::ALWAYS,
            Tone::Secondary,
            ApprovalDecision::Always,
        ));
    }
    let actions = actions.child(choice(
        "approve",
        th.tr("Allow once"),
        keys::ONCE,
        Tone::Primary,
        ApprovalDecision::Once,
    ));
    frame(format!("approval-{approval}"), s, th, answers_keys, card, actions)
}

/// A radio or a checkbox, drawn: a 16 pt ring with a dot, or a rounded square with a check.
pub(super) fn choice_mark(th: &Theme, multiple: bool, picked: bool) -> El {
    let side = icon::SIZE;
    let edge = if picked { th.ink } else { th.ink3 };
    if multiple {
        let mark = rune::el()
            .size(side, side)
            .radius(radius::CHIP)
            .center()
            .border(1.0, edge);
        if picked {
            mark.fill(th.ink)
                .child(rune::icon(&icon::CHECK, icon::KEY).color(th.base))
        } else {
            mark
        }
    } else {
        const DOT: f32 = 8.0;
        rune::el()
            .size(side, side)
            .radius(radius::pill(side))
            .center()
            .border(1.0, edge)
            .children(picked.then(|| rune::el().size(DOT, DOT).radius(radius::pill(DOT)).fill(th.ink)))
    }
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
    let line = row()
        .key(key)
        .role(if multiple { "checkbox" } else { "radio" })
        .label(label)
        .checked(picked)
        .focusable(true)
        .hit()
        .w_full()
        .min_h(32.0)
        .gap(space::X3)
        .px(space::X2)
        .ml(-space::X2)
        .center_y()
        .radius(radius::CONTROL)
        .child(choice_mark(th, multiple, picked))
        .child(text::line(th, label.to_owned(), text::UI).color(th.ink))
        .children(
            description
                .filter(|d| *d != label)
                .map(|d| text::clipped(th, d.to_owned(), text::UI).color(th.ink3).shrink()),
        )
        .child(row().grow(1.0))
        .children(highlighted.then(|| parts::key_cap(th, Keys::Return)));
    if highlighted {
        line.fill(th.hover)
    } else {
        motion::hover(line, th.hover)
    }
}

/// The Inbox already prints the title and waiting mark above a synthetic choice.
fn summarized_in_inbox(s: &State, id: &ApprovalId) -> bool {
    s.queue_request(id)
        .as_deref()
        .and_then(|key| crate::queue::entry(s, key))
        .is_some_and(|e| e.item.is_none())
}

fn pending_question(
    th: &Theme,
    s: &State,
    id: &ApprovalId,
    index: usize,
    question: &Question,
    draft: Option<&Draft>,
    highlight: Option<usize>,
) -> El {
    let asks = question.question != question.header;
    let summarized = summarized_in_inbox(s, id);
    let queued = s.queue_request(id).is_some();
    let mut block = col()
        .key(format!("question-{id}-{index}"))
        .w_full()
        .gap(if queued { 5. } else { space::X1 })
        .mt(if index > 0 { space::X2 } else { 0.0 })
        // The header names the question quietly; the question itself is what reads.
        .children((!summarized).then(|| {
            row()
                .gap(space::X2)
                .center_y()
                .child(if asks {
                    text::caption(th, question.header.clone())
                } else {
                    text::line(th, question.header.clone(), text::READ_STRONG).color(th.ink)
                })
                .children(question.multiple.then(|| text::caption(th, th.tr("pick any"))))
        }))
        .children(asks.then(|| ask(th, question.question.clone()).pb(space::X1)));
    for (at, option) in question.options.iter().enumerate() {
        let picked = draft.is_some_and(|d| d.is_picked(question, &option.value));
        let (request, owned) = (id.clone(), question.clone());
        let value = option.value.clone();
        let draw = if queued { inbox::choice } else { option_row };
        block = block.child(
            draw(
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
                // Spellcheck (U6)
                .spellcheck(crate::settings::spellcheck(s))
                .key(format!("typed-{id}-{index}"))
                .label(localized!(
                    th,
                    "Your answer to {}",
                    "Tu respuesta a {}",
                    question.header
                ))
                .placeholder(
                    if question.options.is_empty() {
                        th.tr("Type your answer")
                    } else {
                        th.tr("Or type your own")
                    },
                    th.ink3,
                )
                .color(th.ink)
                .w_full()
                .mt(space::X1)
                .min_h(size::CONTROL + 2.0)
                .px(space::X3)
                .py(space::X1 + 2.0)
                .radius(radius::CONTROL)
                .fill(th.well)
                .border(1.0, th.line)
                .on_edit(move |s: &mut State| s.typed_answer(&request, &key))
                .on_submit(move |s: &mut State, _| s.submit_answers(submit_request.clone())),
        );
        // Queue-only notices take text. Only a thread request can receive files.
        if summarized {
            return block;
        }
        let (request, key) = (id.clone(), question.key.clone());
        block = block
            .child(super::files::strip(th, s, id, index, question))
            .on_drop_files(move |s: &mut State, paths, _| s.attach_to_answer(&request, &key, paths));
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
    if item.status != ItemStatus::Running {
        let (said, ok, detail) = match (item.status, answers) {
            (_, Some(answers)) => {
                let given: Vec<String> = questions
                    .iter()
                    .map(|q| {
                        let v = answers.get(&q.key).map(|v| v.join(", ")).unwrap_or_default();
                        format!(
                            "{}: {}",
                            q.header,
                            if v.is_empty() {
                                th.tr("no answer").to_owned()
                            } else {
                                v
                            }
                        )
                    })
                    .collect();
                (th.tr("Answered"), true, given.join(" · "))
            }
            (ItemStatus::Failed, None) => (th.tr("Expired, the agent stopped waiting"), false, title.clone()),
            _ => (th.tr("Dismissed"), false, title.clone()),
        };
        return settled(
            th,
            format!("questions-{request}"),
            format!("outcome-{request}"),
            ok,
            said.to_owned(),
            (detail, false),
        );
    }
    // Shortcuts answer the oldest waiting request, so only its card shows them.
    let target = s.pending().next().is_some_and(|oldest| oldest.id == item.id);
    let summarized = summarized_in_inbox(s, request);
    let mut card = col()
        .gap(space::X3)
        .children((!summarized).then(|| head(th, subagent.as_deref())));
    let draft = s.approvals.drafts.get(request);
    if questions.is_empty() {
        card = card.child(
            text::para(
                th,
                th.tr(
                    "The agent asked for something FTLL can't show yet. Dismiss it to let the agent go on.",
                ),
                text::UI,
            )
            .color(th.ink2),
        );
    }
    let highlight = s.highlighted(request).filter(|_| target);
    for (index, question) in questions.iter().enumerate() {
        card = card.child(pending_question(
            th,
            s,
            request,
            index,
            question,
            draft,
            highlight.filter(|(q, _)| *q == index).map(|(_, o)| o),
        ));
    }
    let (submit, dismiss) = (request.clone(), request.clone());
    let queued = s.queue_request(request).is_some();
    let mut actions = if queued {
        inbox::actions(th, &localized!(th, "Later", "Más tarde"))
    } else {
        row()
            .w_full()
            .min_h(32.)
            .gap(space::X2)
            .center_y()
            .child(row().grow(1.))
    };
    actions = actions.child(button(
        th,
        format!("dismiss-{request}"),
        th.tr("Dismiss"),
        None,
        Tone::Quiet,
        move |s: &mut State| s.dismiss_questions(dismiss.clone()),
    ));
    if !questions.is_empty() {
        let key = format!("submit-{request}");
        // ↵ submits when no option is highlighted.
        let keys = (target && highlight.is_none()).then_some(keys::ONCE);
        let on = move |s: &mut State| s.submit_answers(submit.clone());
        let label = if queued {
            localized!(th, "Send answer", "Enviar respuesta")
        } else {
            th.tr("Submit").into()
        };
        let button = if !s.can_submit(request) {
            parts::Button::new(label)
                .tone(Tone::Primary)
                .look(parts::Look::Disabled)
                .build(th)
                .key(key.clone())
        } else {
            match keys {
                Some(keys) => theme::button_keys(th, &key, &label, Tone::Primary, keys),
                None => theme::button(th, &key, &label, Tone::Primary),
            }
            .on_press(on)
        };
        actions = actions.child(match keys {
            Some(_) => row().key(format!("{key}-hint")).child(button),
            None => button,
        });
    }
    frame(format!("questions-{request}"), s, th, target, card, actions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn always_says_what_it_allows_and_that_it_lasts_for_the_thread() {
        assert_eq!(
            always_label(
                crate::theme::Language::English,
                "edit",
                ApprovalKind::FileEdit,
                &["*".into()]
            ),
            "Always allow edits in this thread"
        );
        assert_eq!(
            always_label(
                crate::theme::Language::English,
                "shell",
                ApprovalKind::Command,
                &["git push *".into()]
            ),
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
