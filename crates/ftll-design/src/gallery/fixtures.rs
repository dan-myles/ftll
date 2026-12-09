use rune::{El, row};

use crate::parts::{
    self, Answer, Button, Composer, ComposerState, Glyph, Keys, Look, Machine, MachineState, Tone, chip,
    mark, menu_row, picker, send_button,
};
use crate::theme::text::{self, clipped};
use crate::theme::{Status, Theme, space};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Draft {
    Empty,
    Typing,
    Running,
    Disabled,
    Attachments,
    Queued,
    DragOver,
}

/// The dock surfaces' heights at text size 1.0, for the blur budget: the composer, and the
/// approval with its actions on one row or wrapped onto two in a dock narrower than
/// `APPROVAL_ONE_ROW`.
pub const COMPOSER_H: f32 = 92.0;
pub const APPROVAL_H: f32 = 150.0;
pub const APPROVAL_WRAPPED_H: f32 = 190.0;
pub const APPROVAL_ONE_ROW: f32 = 560.0;

pub fn composer(th: &Theme, placeholder: &str, value: &str, draft: Draft) -> El {
    let state = match draft {
        Draft::Typing => ComposerState::Typing,
        Draft::Running => ComposerState::Running,
        Draft::Disabled => ComposerState::Disabled,
        Draft::DragOver => ComposerState::DragOver,
        Draft::Empty | Draft::Attachments | Draft::Queued => ComposerState::Idle,
    };
    let placeholder = if draft == Draft::Disabled {
        "forge is offline. Messages wait until it returns."
    } else {
        placeholder
    };
    let above = match draft {
        Draft::Attachments => vec![
            row()
                .gap(space::X2)
                .child(chip(th, Some(Glyph::Paperclip), "outbox.rs", true, Look::Rest))
                .child(chip(
                    th,
                    Some(Glyph::Paperclip),
                    "fleet-dark.png",
                    true,
                    Look::Rest,
                )),
        ],
        Draft::Queued => vec![
            row()
                .w_full()
                .px(space::X1)
                .gap(space::X2)
                .center_y()
                .child(mark(th, Status::Idle))
                .child(
                    clipped(th, "Queued: then run the commander tests", text::UI)
                        .color(th.ink2)
                        .grow(1.0),
                )
                .child(Button::new("Send now").tone(Tone::Quiet).build(th)),
        ],
        _ => vec![],
    };
    let pickers = ["Opus 5.5", "High", "Build", "Ask before edits", "forge"]
        .map(|p| picker(th, p))
        .to_vec();
    let send = send_button(
        th,
        draft == Draft::Running,
        matches!(draft, Draft::Disabled | Draft::Empty | Draft::Attachments),
    );
    parts::composer(
        th,
        Composer {
            placeholder,
            value,
            state,
            editor: None,
            above,
            pickers,
            send,
        },
    )
}

pub fn approval(th: &Theme, title: &str, source: &str, command: &str, focused: bool, expired: bool) -> El {
    parts::approval_card(
        th,
        title,
        source,
        command,
        parts::approval_actions(th, focused),
        expired,
    )
}

pub const OPTIONS: &[(&str, &str)] = &[
    (
        "Split into two commits",
        "The effect change first, the migration second.",
    ),
    (
        "One commit",
        "Smaller history, harder to revert the migration alone.",
    ),
];

pub fn question(th: &Theme, answer: Answer) -> El {
    let submit = Button::new("Answer")
        .tone(Tone::Signal)
        .keys(Keys::Return)
        .build(th);
    parts::question_card(
        th,
        "How should the change land?",
        OPTIONS,
        answer,
        None,
        Some(submit),
        |_, option| option,
    )
}

pub fn machine(
    th: &Theme,
    state: MachineState,
    name: &str,
    kind: &str,
    threads: &[Status],
    cpu: f32,
    memory: (f32, &str),
) -> El {
    let (note, code, action) = match state {
        MachineState::Offline => (
            "Last seen Tuesday at 21:40. 2 messages are queued for when it returns.",
            None,
            None,
        ),
        MachineState::Mismatch => (
            "Runs ftlld 0.0.9, which speaks protocol 1. Update it to reach its threads.",
            None,
            Some(Button::new(format!("Update ftlld on {name}")).build(th)),
        ),
        MachineState::Pairing => (
            "Check that this machine shows the same code, then confirm.",
            Some("482 913"),
            Some(
                Button::new("They match, connect")
                    .tone(Tone::Signal)
                    .keys(Keys::Return)
                    .build(th),
            ),
        ),
        _ => ("", None, None),
    };
    parts::machine_tile(
        th,
        Machine {
            name,
            kind,
            state,
            threads,
            cpu,
            memory,
            note,
            code,
            action,
        },
    )
}

pub fn thread_menu_rows(th: &Theme, selected: usize) -> Vec<El> {
    let items: [(&str, bool, Option<Keys>); 5] = [
        ("Rename", false, Some(Keys::Text("R"))),
        ("Move to project", false, None),
        ("Route to another machine", false, None),
        ("Fork from here", false, Some(Keys::Text("F"))),
        ("Delete thread", true, None),
    ];
    let mut rows: Vec<El> = Vec::new();
    for (i, (label, danger, keys)) in items.into_iter().enumerate() {
        if danger {
            rows.push(rune::el().w_full().h(1.0).my(space::X1).fill(th.edge_lo));
        }
        rows.push(menu_row(th, label, i == selected, danger, keys));
    }
    rows
}
