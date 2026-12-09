use rune::{El, row};

use crate::parts::{
    self, Answer, Button, Composer, ComposerState, Keys, Look, Machine, MachineState, Tone, chip, mark,
    menu_row, picker, send_button,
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
                .child(chip(th, "outbox.rs", true, Look::Rest))
                .child(chip(th, "fleet-dark.png", true, Look::Rest)),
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
        focused,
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
        .tone(Tone::Primary)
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

/// A machine's last hour, oldest first: steady, busy and light.
pub const LOAD_STAPLER: [f32; 24] = [
    0.22, 0.3, 0.26, 0.41, 0.38, 0.33, 0.35, 0.52, 0.47, 0.4, 0.31, 0.29, 0.36, 0.44, 0.39, 0.42, 0.38, 0.35,
    0.33, 0.37, 0.41, 0.36, 0.4, 0.38,
];
pub const LOAD_FORGE: [f32; 24] = [
    0.55, 0.61, 0.72, 0.68, 0.8, 0.77, 0.85, 0.9, 0.88, 0.71, 0.66, 0.74, 0.83, 0.92, 0.95, 0.9, 0.86, 0.88,
    0.91, 0.93, 0.89, 0.9, 0.92, 0.91,
];
pub const LOAD_RELAY: [f32; 24] = [
    0.08, 0.1, 0.06, 0.12, 0.2, 0.15, 0.1, 0.08, 0.11, 0.14, 0.09, 0.07, 0.1, 0.18, 0.22, 0.16, 0.12, 0.1,
    0.09, 0.11, 0.13, 0.12, 0.1, 0.12,
];

pub fn machine(th: &Theme, id: u32, state: MachineState, name: &str, kind: &str) -> El {
    let (note, code, action) = match state {
        MachineState::Offline => ("Last seen Tuesday 21:40, 2 queued", None, None),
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
                    .tone(Tone::Primary)
                    .keys(Keys::Return)
                    .build(th),
            ),
        ),
        _ => ("", None, None),
    };
    let (load, figures): (&[f32], [&str; 3]) = match (state, name) {
        (MachineState::Busy, _) | (_, "forge") => (&LOAD_FORGE, ["CPU 91%", "MEM 44G", "7 threads"]),
        (_, "relay-1") => (&LOAD_RELAY, ["CPU 12%", "MEM 3G", "3 threads"]),
        _ => (&LOAD_STAPLER, ["CPU 38%", "MEM 21G", "4 threads"]),
    };
    parts::machine_tile(
        th,
        id,
        Machine {
            name,
            kind,
            state,
            load,
            figures,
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
            rows.push(rune::el().w_full().h(1.0).my(space::X1).fill(th.line));
        }
        rows.push(menu_row(th, label, i == selected, danger, keys));
    }
    rows
}
