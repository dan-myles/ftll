//! An Inbox approval is a draft until the user confirms it. The queue entry
//! includes the thread too, so switching requests cannot carry over consent.

use ftll_design::theme::brand::{self, palette};
use ftll_protocol::{ApprovalDecision, ApprovalId, ApprovalKind, TurnItem, TurnItemBody};
use rune::{El, col, row};

use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::{Keys, Tone};
use crate::theme::{self, Theme, glass, motion, parts, radius, size, text};

impl State {
    pub(super) fn confirm_permission(&mut self, key: &str, id: &ApprovalId) {
        if self.queue_request(id).as_deref() != Some(key) || !self.can_approve() {
            return;
        }
        let Some(decision) = self.queue.permission else {
            return;
        };
        self.answer_entry(key, ftll_protocol::queue::Answer::Approval { decision });
    }
}

pub(super) fn choice(
    th: &Theme,
    key: String,
    picked: bool,
    multiple: bool,
    label: &str,
    detail: Option<&str>,
    highlighted: bool,
) -> El {
    let p = palette(th);
    let line = row()
        .key(key)
        .role(if multiple { "checkbox" } else { "radio" })
        .label(label)
        .checked(picked)
        .focusable(true)
        .hit()
        .w_full()
        .gap(12.)
        .px(15.)
        .py(14.)
        .center_y()
        .radius(radius::CHOICE)
        .border(
            1.,
            if picked || highlighted {
                p.muted_foreground
            } else {
                p.border
            },
        )
        .child(super::card::choice_mark(th, multiple, picked))
        .child(
            col()
                .grow(1.)
                .shrink()
                .w(0.)
                .gap(3.)
                .child(text::para(th, label, text::NEW_THREAD_TITLE).color(p.foreground))
                .children(
                    detail
                        .filter(|d| *d != label)
                        .map(|d| text::para(th, d, text::NEW_THREAD_META).color(p.muted_foreground)),
                ),
        )
        .children(highlighted.then(|| parts::key_cap(th, Keys::Return)));
    if picked {
        line.fill(p.card)
    } else {
        motion::hover(line, p.accent)
    }
}

pub(super) fn actions(th: &Theme, label: &str) -> El {
    row()
        .w_full()
        .gap(9.)
        .center_y()
        .border_sides(glass::TOP, palette(th).border)
        .pt(18.)
        .child(row().grow(1.))
        .child(theme::button(th, "queue-later", label, Tone::Quiet).on_press(State::next_request))
}

pub(super) fn approval(s: &State, th: &Theme, item: &TurnItem, key: String, diff: Option<El>) -> El {
    let TurnItemBody::ApprovalRequest {
        approval,
        kind,
        action,
        resources,
        reason,
        always,
        subagent,
        ..
    } = &item.body
    else {
        unreachable!("only pending approvals have a permission choice")
    };
    let p = palette(th);
    let thread = s.store.shell.thread(&item.thread);
    let by = subagent
        .as_deref()
        .or_else(|| thread.map(|t| t.backend.as_str()))
        .filter(|name| !name.is_empty());
    let who = by.map_or_else(
        || localized!(th, "Permission requested", "Se solicita permiso"),
        |name| localized!(th, "{name} needs permission", "{name} necesita permiso"),
    );
    let place = thread.and_then(|t| t.workspace.as_ref().map(|w| w.path.as_str()));
    let target = if resources.is_empty() {
        action.clone()
    } else {
        resources.join("\n")
    };
    let mut body = col()
        .w_full()
        .gap(size::NEW_THREAD_GAP)
        .child(
            col().w_full().border_sides(glass::TOP, p.border).child(
                col()
                    .w_full()
                    .gap(3.)
                    .py(18.)
                    .border_sides(glass::BOTTOM, p.border)
                    .child(text::para(th, who, text::HOME_ROW).color(p.foreground))
                    .children(reason.as_ref().map(|why| {
                        text::para(th, why, brand::geist(14., 400., 21.)).color(p.muted_foreground)
                    })),
            ),
        )
        .child(
            col()
                .w_full()
                .gap(3.)
                .py(14.)
                .px(16.)
                .fill(p.well)
                .border(1., p.border)
                .radius(radius::CHOICE)
                .children(place.map(|path| text::para(th, path, brand::CODE).color(p.muted_foreground)))
                .child(
                    text::para(th, target, brand::CODE)
                        .color(p.foreground)
                        .selectable(true)
                        .key(format!("target-{approval}")),
                ),
        )
        .children(diff);
    let mut changes = crate::queue::entry(s, &key)
        .and_then(crate::queue::decision::inline_choices)
        .unwrap_or_default()
        .iter();
    let selected = s.queue.permission;
    let waiting = s.queue.sent.iter().any(|(k, _)| k == &key);
    let online = s.can_approve();
    let once = th.tr("Allow once");
    let matching = match kind {
        ApprovalKind::Command => localized!(th, "Allow matching commands", "Permitir comandos coincidentes"),
        ApprovalKind::FileEdit => localized!(th, "Allow matching edits", "Permitir ediciones coincidentes"),
        ApprovalKind::Other => localized!(th, "Allow matching requests", "Permitir solicitudes coincidentes"),
    };
    let deny = th.tr("Deny");
    let options = [
        (
            ApprovalDecision::Once,
            "approve",
            once,
            localized!(th, "Allow just this request.", "Permitir solo esta solicitud."),
        ),
        (
            ApprovalDecision::Always,
            "always",
            matching.as_str(),
            super::card::always_label(th.language, action, *kind, always),
        ),
        (
            ApprovalDecision::Reject,
            "decline",
            deny,
            localized!(th, "Stop this action.", "Detener esta acción."),
        ),
    ];
    let mut choices = col().w_full().gap(5.);
    let mut confirm = th.tr("Confirm");
    for (decision, name, label, description) in options {
        if decision == ApprovalDecision::Always && always.is_empty() {
            continue;
        }
        if selected == Some(decision) {
            confirm = label;
        }
        let detail = match (changes.next(), decision) {
            // Keep the exact thread scope and rule from the agent's request.
            (_, ApprovalDecision::Always) | (None, _) => description.as_str(),
            (Some(change), _) => change.consequence.as_str(),
        };
        let entry = key.clone();
        let id = approval.clone();
        choices = choices.child(
            choice(
                th,
                format!("{name}-{id}"),
                selected == Some(decision),
                false,
                label,
                Some(detail),
                false,
            )
            .disabled(waiting || !online)
            .on_press(move |s: &mut State| {
                if s.can_approve()
                    && s.queue_request(&id).as_deref() == Some(&entry)
                    && !s.queue.sent.iter().any(|(k, _)| k == &entry)
                {
                    s.queue.permission = Some(decision);
                }
            }),
        );
    }
    body = body.child(choices);
    let id = approval.clone();
    let submit = format!("permission-send-{id}");
    let send = if !online {
        super::offline_button(th, submit, confirm, Tone::Primary)
    } else if waiting || selected.is_none() {
        parts::Button::new(confirm)
            .tone(Tone::Primary)
            .look(parts::Look::Disabled)
            .build(th)
            .key(submit)
    } else {
        theme::button_keys(th, &submit, confirm, Tone::Primary, Keys::Return)
            .on_press(move |s: &mut State| s.confirm_permission(&key, &id))
    };
    super::card::frame(
        format!("approval-{approval}"),
        s,
        th,
        true,
        body,
        actions(th, &localized!(th, "Skip for now", "Saltar por ahora")).child(send),
    )
}
