//! Context chips (U6): text the user brought along for the next message, as a chip in the
//! composer's strip rather than pasted into the field. A terminal's selection is one; the diff's
//! review comments are another, kept by `scripts::review`. Each goes with the message as a fenced
//! block after its text, and can be removed before it goes.

use crate::i18n::Translate;
use rune::{El, row};

use crate::app::State;
use crate::theme::{Theme, motion, parts, radius, size, space, text};

/// The most context chips a draft holds; adding another drops the oldest.
pub const MAX_CONTEXTS: usize = 8;

/// N2: how many characters of a quote its chip shows.
const QUOTE_PREVIEW: usize = 40;

/// Where a piece of context came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Terminal,
    // N2: a passage of the transcript, sent as a block quote.
    Quote,
}

impl Source {
    fn label(self) -> &'static str {
        match self {
            Source::Terminal => "Terminal",
            Source::Quote => "Quote",
        }
    }

    /// How the message introduces it.
    fn heading(self) -> &'static str {
        match self {
            Source::Terminal => "Terminal output:",
            Source::Quote => "Quoted:",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    pub id: u64,
    pub source: Source,
    pub text: String,
}

impl Context {
    /// "3 lines", what the chip says of it.
    fn summary(&self, th: &Theme) -> String {
        // N2: a quote previews its own words, the start of them when long.
        if self.source == Source::Quote {
            let words = self.text.split_whitespace().collect::<Vec<_>>().join(" ");
            return match words.char_indices().nth(QUOTE_PREVIEW) {
                Some((at, _)) => format!("{}…", words[..at].trim_end()),
                None => words,
            };
        }
        let lines = self.text.lines().count().max(1);
        if lines == 1 {
            th.tr("1 line").to_owned()
        } else {
            localized!(th, "{lines} lines", "{lines} líneas")
        }
    }
}

/// `text` with each context after it, fenced. N2: quotes come first, as block quotes, so the
/// message reads as a reply to them.
pub fn with_contexts(text: String, contexts: &[Context]) -> String {
    let mut out = String::new();
    let push = |out: &mut String, part: &str| {
        if !out.is_empty() && !part.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(part);
    };
    for context in contexts.iter().filter(|c| c.source == Source::Quote) {
        let quoted: Vec<&str> = context.text.trim_end().lines().collect();
        let quoted = quoted
            .iter()
            .map(|line| {
                if line.trim().is_empty() {
                    ">".to_owned()
                } else {
                    format!("> {line}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        push(&mut out, &quoted);
    }
    push(&mut out, &text);
    for context in contexts.iter().filter(|c| c.source != Source::Quote) {
        // A fence longer than any run of backticks inside, so the excerpt can't close it.
        let longest = context.text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
        let fence = "`".repeat(longest.max(2) + 1);
        let block = format!(
            "{}\n{fence}\n{}\n{fence}",
            context.source.heading(),
            context.text.trim_end()
        );
        push(&mut out, &block);
    }
    out
}

impl State {
    /// Brings `text` along with the next message as a chip.
    pub fn add_context(&mut self, source: Source, text: String) {
        if text.trim().is_empty() {
            return;
        }
        let id = self.composer.next_id();
        let contexts = &mut self.composer.contexts;
        contexts.push(Context { id, source, text });
        if contexts.len() > MAX_CONTEXTS {
            contexts.remove(0);
        }
    }

    pub fn remove_context(&mut self, id: u64) {
        self.composer.contexts.retain(|c| c.id != id);
    }
}

/// The latest terminal selection sits above the chips. Only the preview is clipped.
pub fn terminal_preview(s: &State, th: &Theme) -> Option<El> {
    let excerpt = s
        .composer
        .contexts
        .iter()
        .rev()
        .find(|c| c.source == Source::Terminal)?;
    let label = format!("{} · {}", th.tr("Terminal"), excerpt.summary(th));
    let last = excerpt.text.lines().rev().find(|line| !line.trim().is_empty())?;
    Some(
        rune::col()
            .key("composer-terminal-preview")
            .w_full()
            .gap(3.)
            .px(space::X4)
            .py(14.)
            .fill(th.well)
            .border(1., th.line)
            .radius(ftll_design::theme::brand::RADIUS_FIELD)
            .child(text::clipped(th, label, ftll_design::theme::brand::CODE).color(th.ink3))
            .child(text::clipped(th, last, ftll_design::theme::brand::CODE).color(th.ink)),
    )
}

/// The draft's context chips.
pub fn chips(s: &State, th: &Theme) -> Vec<El> {
    s.composer
        .contexts
        .iter()
        .map(|context| {
            let id = context.id;
            let label = th.tr(context.source.label());
            let summary = context.summary(th);
            let preview = if context.source == Source::Quote {
                format!("“{summary}”")
            } else {
                localized!(th, "Terminal excerpt", "Fragmento de terminal")
            };
            motion::above_controls(
                th,
                row()
                    .key(format!("context-{id}"))
                    .label(format!("{label}, {summary}"))
                    .min_h(30.)
                    .max_w(360.)
                    .pl(9.)
                    .gap(space::X2)
                    .center_y()
                    .fill(th.raised)
                    .border(1., th.line)
                    .radius(radius::EXCERPT)
                    .child(
                        text::clipped(th, preview, text::TURN_DETAIL)
                            .color(th.ink)
                            .shrink(),
                    )
                    .child(
                        motion::hover(
                            row()
                                .key(format!("remove-context-{id}"))
                                .role("button")
                                .label(localized!(
                                    th,
                                    "Remove the {} excerpt",
                                    "Quitar el fragmento de {}",
                                    label.to_lowercase()
                                ))
                                .hit()
                                .size(size::PILL, size::PILL)
                                .center()
                                .radius(radius::CHIP),
                            th.hover,
                        )
                        .press_fill(th.select)
                        .child(parts::glyph(parts::Glyph::Close, th.ink3))
                        .on_press(move |s: &mut State| s.remove_context(id)),
                    ),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contexts_follow_the_text_fenced_past_any_backticks_inside() {
        let terminal = |text: &str| Context {
            id: 1,
            source: Source::Terminal,
            text: text.into(),
        };
        assert_eq!(
            with_contexts("Why?".into(), &[terminal("ok\n")]),
            "Why?\n\nTerminal output:\n```\nok\n```"
        );
        assert_eq!(
            with_contexts(String::new(), &[terminal("a ```` b")]),
            "Terminal output:\n`````\na ```` b\n`````"
        );
        // N2: a quote leads, line by line, before the question and any excerpt.
        let quote = Context {
            id: 2,
            source: Source::Quote,
            text: "Use a lane.\n\nIt keeps chat fast.".into(),
        };
        assert_eq!(
            with_contexts("Why a lane?".into(), &[terminal("ok"), quote]),
            "> Use a lane.\n>\n> It keeps chat fast.\n\nWhy a lane?\n\nTerminal output:\n```\nok\n```"
        );
    }
}
