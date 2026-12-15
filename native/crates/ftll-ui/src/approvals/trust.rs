//! The choice about a project with OpenCode config of its own: trust the folder, so its config
//! runs, or run it without its config. Shown when the satellite held a new thread or a message for it.

use crate::i18n::Translate;
use ftll_protocol::{Command, ProjectTrust};
use rune::{El, col, row};

use crate::app::State;
use crate::theme::parts::Tone;
use crate::theme::{self, Theme, glass, space, text};

/// A project waiting for the user's choice.
#[derive(Debug, Clone)]
pub struct Ask {
    /// The satellite's words: where the config is, what it can run, and what FTLL's modes cover.
    pub message: String,
    /// What it held up, sent again once the user chose.
    pub retry: Command,
}

fn button(th: &Theme, key: &str, label: &str, tone: Tone, choice: ProjectTrust) -> El {
    theme::button(th, key, label, tone).on_press(move |s: &mut State| s.decide_trust(choice))
}

/// The card, while a project waits for the choice.
pub fn card(s: &State, th: &Theme) -> Option<El> {
    let ask = s.approvals.trust.as_ref()?;
    let card = glass::approval(
        th,
        col()
            .key("trust-card")
            .w_full()
            .px(space::X4)
            .py(space::X3)
            .gap(space::X3),
    )
    .child(text::para(th, ask.message.clone(), text::UI).color(th.ink))
    .child(
        row()
            .gap(space::X2)
            .child(button(
                th,
                "trust-yes",
                th.tr("Trust this folder"),
                Tone::Primary,
                ProjectTrust::Trusted,
            ))
            .child(button(
                th,
                "trust-without",
                th.tr("Run without project config"),
                Tone::Secondary,
                ProjectTrust::WithoutProjectConfig,
            )),
    )
    .child(
        text::para(
            th,
            th.tr("Without its config, agents still get the project's AGENTS.md. Subagents get it shortly after they start."),
            text::UI,
        )
        .key("trust-note")
        .color(th.ink3),
    );
    Some(col().w_full().px(space::X4).pt(space::X3).child(card))
}
