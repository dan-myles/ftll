//! The choice about a project with OpenCode config of its own: trust the folder, so its config
//! runs, or run it without its config. Shown when the satellite held a new thread or a message for it.

use crate::i18n::Translate;
use crate::theme::font;
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::{Command, ProjectTrust};
use rune::{El, col, row};

use crate::app::State;
use crate::theme::parts::Tone;
use crate::theme::{self, Theme, glass, radius, text};

/// A project waiting for the user's choice.
#[derive(Debug, Clone)]
pub struct Ask {
    /// The satellite's words: where the config is, what it can run, and what FTLL's modes cover.
    pub message: String,
    /// What it held up, sent again once the user chose.
    pub retry: Command,
    /// A reviewed draft belongs only to the create that asked for trust.
    pub prompt: Option<String>,
}

fn button(th: &Theme, key: &str, label: &str, tone: Tone, choice: ProjectTrust) -> El {
    theme::button(th, key, label, tone).on_press(move |s: &mut State| s.decide_trust(choice))
}

impl State {
    pub(crate) fn cancel_trust(&mut self) {
        self.approvals.trust = None;
    }
}

/// Show the path separately for the standard notice. Other errors, including
/// project scripts with their own warning, must retain the satellite's wording.
fn config_path(message: &str) -> Option<&str> {
    let suffix = concat!(
        "), which can run plugins, MCP servers and formatter commands. ",
        "FTLL's modes cover the agent's tool actions, not what this config runs."
    );
    message
        .strip_prefix("This folder has its own OpenCode config (")?
        .strip_suffix(suffix)
}

fn choices(th: &Theme) -> El {
    let yes = localized!(th, "Trust and continue", "Confiar y continuar");
    let help = th.tr("Without its config, agents still get the project's AGENTS.md. Subagents get it shortly after they start.");
    let without = button(
        th,
        "trust-without",
        th.tr("Run without project config"),
        Tone::Quiet,
        ProjectTrust::WithoutProjectConfig,
    )
    .help(help);
    row()
        .w_full()
        .gap(9.)
        .flex_wrap()
        .center_y()
        .pt(18.)
        .border_sides(glass::TOP, palette(th).border)
        .child(without)
        .child(row().grow(1.))
        .child(theme::button(th, "trust-cancel", th.tr("Cancel"), Tone::Quiet).on_press(State::cancel_trust))
        .child(button(
            th,
            "trust-yes",
            &yes,
            Tone::Primary,
            ProjectTrust::Trusted,
        ))
}

pub fn card(s: &State, th: &Theme) -> El {
    crate::widgets::solid_sheet(
        th,
        "trust-sheet",
        "trust-panel",
        |th| {
            let ask = s.approvals.trust.as_ref()?;
            let path = config_path(&ask.message);
            let p = palette(th);
            let title = localized!(th, "Trust this project?", "¿Confiar en este proyecto?");
            let warning = if path.is_some() {
                localized!(
                    th,
                    "Local OpenCode settings can run plugins, MCP servers and formatters outside the agent’s permission controls.",
                    "La configuración local de OpenCode puede ejecutar complementos, servidores MCP y formateadores fuera de los controles de permisos del agente."
                )
            } else {
                ask.message.clone()
            };
            let note = localized!(
                th,
                "Only continue if you trust this folder.",
                "Continúa solo si confías en esta carpeta."
            );
            Some(
                col()
                    .key("trust-card")
                    .w(504.)
                    .gap(21.)
                    .role("dialog")
                    .label(title.clone())
                    .child(text::line(th, title, brand::geist(24., 480., 36.)).color(p.foreground))
                    .child(text::para(th, warning, brand::BODY).color(p.foreground))
                    .children(path.map(|path| {
                        col()
                            .w_full()
                            .px(16.)
                            .py(14.)
                            .radius(radius::CHOICE)
                            .fill(p.well)
                            .border(1., p.border)
                            .child(
                                text::para(th, path, brand::CODE)
                                    .color(p.foreground)
                                    .selectable(true),
                            )
                    }))
                    .child(
                        text::para(th, note, font::TEXT)
                            .key("trust-note")
                            .color(p.muted_foreground),
                    )
                    .child(choices(th)),
            )
        },
        State::cancel_trust,
    )
}
