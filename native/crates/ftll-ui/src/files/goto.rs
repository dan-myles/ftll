//! Go to file (⌘P): the thread's files, fuzzy, over the window in the palette's glass.
//!
//! Each keystroke asks the machine's index (`files.find`), which answers in a few milliseconds
//! over 100,000 files; only the answer to the query as typed now is shown, so a slow answer to
//! an older query never replaces a newer one. Return opens the file in the Files tab.

use crate::i18n::Translate;
use ftll_protocol::files::FileMatch;
use rune::{El, Key, KeyEvent, TextEdit, Tx};

use crate::app::State;
use crate::theme::Theme;
use crate::theme::glass::{self, Admission, BlurSlot};
use crate::theme::parts::{self, Keys};

/// How many matches it asks for.
pub const RESULTS: u32 = 50;
/// The query field's key.
pub const FIELD: &str = "palette-query";
/// The glass's key, as the blur slot knows it.
pub const GLASS: &str = "goto";

#[derive(Default)]
pub struct Goto {
    pub open: bool,
    pub query: TextEdit,
    pub cursor: usize,
    /// The query last asked of the machine.
    pub asked: Option<String>,
    /// The query `found` answers.
    pub answered: Option<String>,
    pub found: Vec<FileMatch>,
    pub indexed: u32,
    pub complete: bool,
    pub error: Option<String>,
    pub admission: Admission,
}

impl Goto {
    /// An answer: shown only when it is for the query as typed now.
    pub fn answered(&mut self, query: String, found: Vec<FileMatch>, indexed: u32, complete: bool) {
        if query != self.query.text.trim() {
            return;
        }
        if self.answered.as_ref() != Some(&query) {
            self.cursor = 0;
        }
        self.answered = Some(query);
        self.found = found;
        self.indexed = indexed;
        self.complete = complete;
        self.error = None;
        self.cursor = self.cursor.min(self.found.len().saturating_sub(1));
    }

    pub fn failed(&mut self, query: String, error: String) {
        if query == self.query.text.trim() {
            self.answered = Some(query);
            self.found.clear();
            self.error = Some(error);
        }
    }
}

impl State {
    pub fn open_goto(&mut self, tx: &mut Tx) {
        if self.selected.is_none() {
            return;
        }
        self.close_palette();
        let admission = self.files.goto.admission;
        self.files.goto = Goto {
            open: true,
            admission,
            ..Goto::default()
        };
        tx.focus(FIELD, false);
    }

    pub fn close_goto(&mut self) {
        self.files.goto.open = false;
    }

    pub fn toggle_goto(&mut self, tx: &mut Tx) {
        if self.files.goto.open {
            self.close_goto();
        } else {
            self.open_goto(tx);
        }
    }

    /// Opens the highlighted match, or match `at`.
    pub fn goto_pick(&mut self, at: Option<usize>) {
        if self.files.goto.answered.as_deref() != Some(self.files.goto.query.text.trim()) {
            return;
        }
        let at = at.unwrap_or(self.files.goto.cursor);
        let Some(found) = self.files.goto.found.get(at) else {
            return;
        };
        let (path, directory) = (found.path.clone(), found.directory);
        self.close_goto();
        if directory {
            self.files.viewer = None;
            self.git.open = true;
            self.git.tab = crate::git::Tab::Files;
            // Open each folder on the way down.
            let mut at = String::new();
            for part in path.split('/') {
                if !at.is_empty() {
                    at.push('/');
                }
                at.push_str(part);
                if !self.files.expanded.contains(&at) {
                    self.files_toggle_dir(&at.clone());
                }
            }
        } else {
            self.files_open(&path, None);
        }
    }

    fn admit_goto(&mut self) {
        BlurSlot::admit(self, GLASS, |s: &mut State| {
            (&mut s.appearance.blur, &mut s.files.goto.admission)
        });
    }
}

/// The query field's keys: arrows choose, return opens, escape closes.
pub fn on_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    let goto = &mut s.files.goto;
    match key.key {
        Key::Down => goto.cursor = (goto.cursor + 1).min(goto.found.len().saturating_sub(1)),
        Key::Up => goto.cursor = goto.cursor.saturating_sub(1),
        Key::Enter => s.goto_pick(None),
        Key::Escape => s.close_goto(),
        _ => return false,
    }
    true
}

/// The byte ranges of `path` at character `positions`, merged where they touch.
fn ranges(path: &str, positions: &[u32]) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    let bytes: Vec<(usize, char)> = path.char_indices().collect();
    for &at in positions {
        let Some(&(start, c)) = bytes.get(at as usize) else {
            continue;
        };
        let end = start + c.len_utf8();
        match out.last_mut() {
            Some(last) if last.end == start => last.end = end,
            _ => out.push(start..end),
        }
    }
    out
}

/// Go to file's layer: always mounted, so its glass leaves whole; the panel while open.
pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let g = &s.files.goto;
    let leaving = s.appearance.blur.holder() == Some(GLASS);
    let th_glass = glass::admitted(th, g.admission);
    let panel = g.open.then(|| {
        let th = &th_glass;
        let mut items = Vec::with_capacity(g.found.len() + 1);
        let current = g.answered.as_deref() == Some(g.query.text.trim());
        let matches = if current { g.found.as_slice() } else { &[] };
        for (at, found) in matches.iter().enumerate() {
            let (dir, name) = match found.path.rsplit_once('/') {
                Some((dir, name)) => (dir, name),
                None => ("", found.path.as_str()),
            };
            // The name, its matched letters strong; the folder beside it, quiet.
            let offset = found.path.len() - name.len();
            let matched: Vec<_> = ranges(&found.path, &found.positions)
                .into_iter()
                .filter(|r| r.start >= offset)
                .map(|r| r.start - offset..r.end - offset)
                .collect();
            let path = found.path.clone();
            items.push(
                parts::palette_item_with(th, at == g.cursor, None, name, dir, None, &matched)
                    .key(format!("goto-{path}"))
                    .on_press(move |s: &mut State| {
                        if let Some(at) = s.files.goto.found.iter().position(|f| f.path == path) {
                            s.goto_pick(Some(at));
                        }
                    }),
            );
        }
        if items.is_empty() {
            let message = if current {
                g.error.as_deref().unwrap_or_else(|| th.tr("No matches"))
            } else {
                th.tr("Searching…")
            };
            items.push(crate::search::palette_note(th, message));
        }
        let count = matches.len();
        let input = parts::palette_field(th, &g.query)
            .on_edit(|s: &mut State| &mut s.files.goto.query)
            .on_input_key(on_key);
        let input = crate::search::palette_input(th, input, &g.query, |s| {
            s.files.goto.query = Default::default();
            s.files.goto.cursor = 0;
        });
        let hints: &[(Keys, &str)] = if count == 0 {
            &[(Keys::Text("esc"), th.tr("Close"))]
        } else {
            &[
                (Keys::Return, th.tr("Open")),
                (Keys::Text("↑ ↓"), th.tr("Choose")),
            ]
        };
        parts::palette_with(th, input, items, count, window, hints)
            .key("goto")
            .on_mount(|s: &mut State, _: &mut Tx| s.admit_goto())
    });
    if panel.is_none() && !leaving {
        return rune::el().key("goto-closed");
    }
    parts::palette_layer(&th_glass, panel, window, |s: &mut State, _: &mut Tx| {
        s.close_goto()
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn matched_letters_become_byte_ranges() {
        assert_eq!(super::ranges("src/é.rs", &[0, 1, 4, 5]), vec![0..2, 4..7]);
    }
}
