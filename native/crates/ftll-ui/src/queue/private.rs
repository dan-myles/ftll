//! The private field has its own command. Neither the input nor the reference is an Inbox answer.

use crate::i18n::Translate;
use crate::theme::font;
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::{Command, config::SecretValue, queue::Entry, tool};
use rune::{El, TextEdit, col, row, text_input};

use super::entry;
use crate::app::State;
use crate::theme::{Theme, parts, radius, text};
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
    let p = palette(th);
    let input = &s.queue.private;
    let (save, submit, decline) = (e.key.clone(), e.key.clone(), e.key.clone());
    let waiting = s.queue.sent.iter().any(|(k, _)| k == &e.key);
    let label = if input.reference {
        th.tr("1Password reference")
    } else {
        name
    };
    let field = text_input(&input.value, th.text(font::CODE))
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
        .min_h(44.)
        .px(14.)
        .py(11.)
        .radius(radius::CHOICE)
        .fill(p.well)
        .color(p.foreground)
        .border(1.0, p.input)
        .on_edit(|s: &mut State| &mut s.queue.private.value)
        .on_submit(move |s: &mut State, _| s.save_private(&submit));
    let source = s
        .store
        .queue
        .as_ref()
        .is_some_and(|q| q.one_password_available)
        .then(|| {
            let key = e.key.clone();
            row().child(parts::segmented_with(
                th,
                "secret-source",
                &[
                    &localized!(th, "Enter a value", "Introducir un valor"),
                    "1Password",
                ],
                usize::from(input.reference),
                move |s: &mut State, index| {
                    let reference = index == 1;
                    if !waiting
                        && s.queue.open.as_deref() == Some(&key)
                        && s.queue.private.reference != reference
                    {
                        s.queue.private = Input {
                            reference,
                            ..Input::default()
                        };
                    }
                },
            ))
        });
    let actions = super::overview::actions(th)
        .children(super::view::open_thread(s, th, e))
        .child(
            Button::new(th.tr("Decline"))
                .tone(Tone::Quiet)
                .look(if waiting { Look::Disabled } else { Look::Rest })
                .build(th)
                .key("secret-decline")
                .on_press(move |s: &mut State| s.dismiss_entry(&decline)),
        )
        .child(
            Button::new(localized!(th, "Provide secret", "Proporcionar secreto"))
                .tone(Tone::Primary)
                .keys(parts::Keys::Return)
                .look(if waiting || input.value.text.is_empty() {
                    Look::Disabled
                } else {
                    Look::Rest
                })
                .build(th)
                .key("secret-save")
                .on_press(move |s: &mut State| s.save_private(&save)),
        );
    let explanation = localized!(
        th,
        "The secret stays out of the transcript. Your construct saves it in the encrypted vault for configurations that use {name}.",
        "El secreto no aparece en la conversación. Tu constructo lo guarda en la bóveda cifrada para las configuraciones que usan {name}."
    );
    col()
        .key(format!("private-{}", e.key))
        .w_full()
        .gap(27.)
        .child(text::para(th, &e.title, brand::BODY.lh(23.)).color(p.foreground))
        .children(source)
        .child(
            col()
                .w_full()
                .gap(8.)
                .child(text::line(th, label, brand::geist(14., 500., 21.)).color(p.foreground))
                .child(if waiting {
                    text::line(th, th.tr("Saving…"), text::UI).color(p.muted_foreground)
                } else {
                    field
                }),
        )
        .child(text::para(th, explanation, brand::geist(14., 400., 21.)).color(p.muted_foreground))
        .child(actions)
}
