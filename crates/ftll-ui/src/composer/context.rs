//! Context chips (U6): text the user brought along for the next message, as a chip in the
//! composer's strip rather than pasted into the field. A terminal's selection is one; the diff's
//! review comments are another, kept by `scripts::review`. Each goes with the message as a fenced
//! block after its text, and can be removed before it goes.

use rune::{El, row};

use crate::app::State;
use crate::theme::{Theme, glass, motion, parts, radius, size, space, text};

/// The most context chips a draft holds; adding another drops the oldest.
pub const MAX_CONTEXTS: usize = 8;

/// Where a piece of context came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Terminal,
}

impl Source {
    fn label(self) -> &'static str {
        match self {
            Source::Terminal => "Terminal",
        }
    }

    /// How the message introduces it.
    fn heading(self) -> &'static str {
        match self {
            Source::Terminal => "Terminal output:",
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
    fn summary(&self) -> String {
        let lines = self.text.lines().count().max(1);
        if lines == 1 {
            "1 line".to_owned()
        } else {
            format!("{lines} lines")
        }
    }
}

/// `text` with each context after it, fenced.
pub fn with_contexts(text: String, contexts: &[Context]) -> String {
    let mut out = text;
    for context in contexts {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        // A fence longer than any run of backticks inside, so the excerpt can't close it.
        let longest = context.text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
        let fence = "`".repeat(longest.max(2) + 1);
        out.push_str(context.source.heading());
        out.push('\n');
        out.push_str(&fence);
        out.push('\n');
        out.push_str(context.text.trim_end());
        out.push('\n');
        out.push_str(&fence);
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

/// The draft's context chips.
pub fn chips(s: &State, th: &Theme) -> Vec<El> {
    s.composer
        .contexts
        .iter()
        .map(|context| {
            let id = context.id;
            let label = context.source.label();
            let summary = context.summary();
            glass::well(
                th,
                row()
                    .key(format!("context-{id}"))
                    .label(format!("{label}, {summary}"))
                    .h(size::PILL)
                    .pl(space::X2)
                    .gap(space::X1 + 2.0)
                    .center_y(),
                radius::CHIP,
            )
            .child(text::line(th, label, text::FIGURE).color(th.ink3))
            .child(text::line(th, summary, text::UI).color(th.ink))
            .child(
                motion::hover(
                    row()
                        .key(format!("remove-context-{id}"))
                        .role("button")
                        .label(format!("Remove the {} excerpt", label.to_lowercase()))
                        .hit()
                        .size(size::PILL, size::PILL)
                        .center()
                        .radius(radius::CHIP),
                    th.hover,
                )
                .child(parts::glyph(parts::Glyph::Close, th.ink3))
                .on_press(move |s: &mut State| s.remove_context(id)),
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
    }
}
