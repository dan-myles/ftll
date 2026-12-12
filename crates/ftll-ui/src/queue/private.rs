//! The private field has its own command. Neither the input nor the reference is an Inbox answer.

use crate::i18n::Translate;
use ftll_protocol::{Command, config::SecretValue, queue::Entry, tool};
use rune::{El, TextEdit, el, row, text_input};

use super::entry;
use crate::app::State;
use crate::theme::{Theme, parts, radius, space, text};
use parts::{Button, Look, Tone};

pub struct Input {
    pub value: TextEdit,
    pub reference: bool,
}

impl Default for Input {
    fn default() -> Self {
        Self {
            value: TextEdit::default().secure(),
            reference: false,
        }
    }
}

impl State {
    fn save_private(&mut self, key: &str) {
        if self.queue.open.as_deref() != Some(key)
            || entry(self, key).is_none_or(|e| e.secret_name.is_none())
            || self.queue.sent.iter().any(|(k, _)| k == key)
            || self.queue.private.value.text.is_empty()
        {
            return;
        }
        let Some(id) = key.strip_prefix("ask:") else {
            return;
        };
        let input = std::mem::take(&mut self.queue.private);
        let cmd = Command::Tool(tool::Command::SecretAnswer {
            question: id.into(),
            value: SecretValue(input.value.text.clone()),
            one_password: input.reference,
        });
        if let Some(request) = self.send(cmd) {
            self.queue.error = None;
            self.queue.sent.push((key.into(), request));
        } else {
            self.queue.error = Some((
                key.into(),
                self.tr("Disconnected. Reconnect and enter the value again.")
                    .into(),
            ));
        }
    }
}

pub(super) fn card(s: &State, th: &Theme, e: &Entry, name: &str) -> El {
    let input = &s.queue.private;
    let (save, submit, decline) = (e.key.clone(), e.key.clone(), e.key.clone());
    let waiting = s.queue.sent.iter().any(|(k, _)| k == &e.key);
    let label = if input.reference {
        th.tr("1Password reference")
    } else {
        th.tr("Secret value")
    };
    let field = text_input(&input.value, th.text(text::CODE))
        .key("secret-input")
        .label(label)
        .placeholder(
            if input.reference {
                "op://vault/item/field"
            } else {
                th.tr("Enter the secret")
            },
            th.ink3,
        )
        .secure()
        .single_line()
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .radius(radius::CONTROL)
        .fill(th.well)
        .color(th.ink)
        .border(1.0, th.line_strong)
        .on_edit(|s: &mut State| &mut s.queue.private.value)
        .on_submit(move |s: &mut State, _| s.save_private(&submit));
    let reference = s
        .store
        .queue
        .as_ref()
        .is_some_and(|q| q.one_password_available)
        .then(|| {
            let toggle = parts::switch(th, "secret-reference", input.reference)
                .label(th.tr("Read once from 1Password"))
                .checked(input.reference)
                .on_press(move |s: &mut State| {
                    if !waiting {
                        s.queue.private = Input {
                            reference: !s.queue.private.reference,
                            ..Input::default()
                        };
                    }
                });
            row()
                .gap(space::X2)
                .center_y()
                .child(toggle)
                .child(text::line(th, th.tr("Read once from 1Password"), text::UI).color(th.ink))
        });
    let actions = row()
        .w_full()
        .gap(space::X2)
        .center_y()
        .child(el().grow(1.0))
        .children(super::view::open_thread(s, th, e))
        .child(
            Button::new(th.tr("Decline"))
                .tone(Tone::Quiet)
                .build(th)
                .key("secret-decline")
                .on_press(move |s: &mut State| s.dismiss_entry(&decline)),
        )
        .child(
            Button::new(th.tr("Save to vault"))
                .tone(Tone::Primary)
                .look(if waiting || input.value.text.is_empty() {
                    Look::Disabled
                } else {
                    Look::Rest
                })
                .build(th)
                .key("secret-save")
                .on_press(move |s: &mut State| s.save_private(&save)),
        );
    let explanation = th.tr("FTLL encrypts this value on the commander. Configurations that use this name can access it. The agent receives only the outcome.");
    crate::approvals::waiting_request(th, format!("private-{}", e.key))
        .child(
            text::para(
                th,
                localized!(th, "Add {name} to the vault?", "¿Añadir {name} a la bóveda?"),
                text::READ_STRONG,
            )
            .color(th.ink),
        )
        .child(text::para(th, e.title.clone(), text::UI).color(th.ink))
        .child(text::para(th, explanation, text::UI).color(th.ink2))
        .children(reference)
        .child(if waiting {
            text::line(th, th.tr("Saving…"), text::UI).color(th.ink2)
        } else {
            field
        })
        .child(actions)
}
