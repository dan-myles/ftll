//! Thread search across machines: hits from the commander's index over every machine's mirror,
//! drawn with their matched words, in the sidebar's Search and in ⌘K; a hit opens its thread at
//! the message that matched.
//!
//! Nothing here walks threads: the commander's search is bounded, and a newer query on a channel
//! stops the older one there. Each surface keeps its own channel, and a reply counts only while
//! it answers that surface's latest request.

pub mod scenes;
#[cfg(test)]
mod tests;

use std::ops::Range;

use ftll_client::Update;
use ftll_protocol::{Command, Reply, RequestId, SearchField, SearchHit, ThreadId, TurnItemId};
use rune::{El, Span, Tx, col, row};

use crate::app::State;
use crate::theme::{Theme, glass, icon, motion, radius, size, space, text};

/// Keep the field mounted and ready for the next query. Escape still belongs to
/// the enclosing palette or find bar when it already closes that surface.
pub(crate) fn clear_button(
    th: &Theme,
    field: &'static str,
    edit: &rune::TextEdit,
    clear: fn(&mut State),
) -> Option<El> {
    use crate::i18n::Translate;
    (!edit.text.is_empty()).then(|| {
        crate::theme::parts::icon_button_at(th, &icon::X, th.tr("Clear search"), size::CHIP)
            .key(format!("{field}-clear"))
            .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                clear(s);
                tx.focus(field, false);
            })
    })
}

pub(crate) fn palette_input(th: &Theme, input: El, edit: &rune::TextEdit, clear: fn(&mut State)) -> El {
    row()
        .center_y()
        .child(input.grow(1.0).shrink().min_w(0.0))
        .children(clear_button(th, "palette-query", edit, clear))
}

pub(crate) fn palette_note(th: &Theme, message: &str) -> El {
    text::para(th, message, text::UI)
        .key("palette-note")
        .color(th.ink2)
        .wrap_anywhere()
        .px(space::X3)
        .py(space::X2)
}

/// The palette's message hits: few, under its own matches.
pub const PALETTE_LIMIT: u32 = 8;
/// The shortest query the palette asks the commander about.
const PALETTE_MIN: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lookup {
    #[default]
    Unanswered,
    Answered,
    Failed,
}

/// Search state beyond the sidebar's field: the palette's server results and a pending reveal.
#[derive(Debug, Default)]
pub struct SearchUi {
    /// The palette's query last sent, the request answering it, and what came back for it.
    pub palette_sent: String,
    pub palette_pending: Option<RequestId>,
    pub palette_result: Lookup,
    pub palette_hits: Vec<SearchHit>,
    palette_channel: Option<String>,
    /// Bumped when the palette's hits change, so its rows are built again.
    pub palette_revision: u64,
    /// A thread opened from a hit, waiting for its transcript to show the message.
    pub reveal: Option<Reveal>,
}

/// Where a hit opened: the thread, its message, and the word to find there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reveal {
    pub thread: ThreadId,
    pub item: TurnItemId,
    pub word: String,
}

/// `marks` as ranges that fall on character boundaries of `text`.
pub fn ranges(text: &str, marks: &[[u32; 2]]) -> Vec<Range<usize>> {
    marks
        .iter()
        .map(|[a, b]| (*a as usize)..(*b as usize))
        .filter(|r| r.start < r.end && r.end <= text.len())
        .filter(|r| text.is_char_boundary(r.start) && text.is_char_boundary(r.end))
        .collect()
}

/// `text` with its matched words marked.
pub fn marked(th: &Theme, text_: &str, marks: &[[u32; 2]], strong: bool) -> El {
    let spans: Vec<Span> = ranges(text_, marks)
        .into_iter()
        .map(|r| {
            Span::new(r.start, r.end)
                .color(th.ink)
                .weight(text::UI_STRONG.weight)
        })
        .collect();
    // A title stays in full ink, its matched words heavier; a passage is quieter, its matched
    // words in full ink.
    let ink = if strong { th.ink } else { th.ink2 };
    text::clipped(th, text_.to_owned(), text::UI)
        .color(ink)
        .spans(spans)
}

/// Where a hit lives: its project, and its machine when there is more than one.
pub fn place(s: &State, hit: &SearchHit) -> String {
    let project = s
        .store
        .shell
        .projects
        .iter()
        .find(|p| p.id == hit.project)
        .map(|p| p.name.clone())
        .unwrap_or_default();
    let machine = s.store.fleet.as_ref().and_then(|fleet| {
        (fleet.machines.len() > 1).then(|| {
            fleet
                .machines
                .iter()
                .find(|m| Some(&m.machine.id) == hit.machine.as_ref())
                .map(|m| m.machine.display_name().to_owned())
        })?
    });
    match machine {
        Some(machine) if !project.is_empty() => format!("{project} · {machine}"),
        Some(machine) => machine,
        None => project,
    }
}

/// One hit in the sidebar's results: its title with the matched words, where it lives, and the
/// passage that matched (a message, or the branch or pull request) under it.
pub fn hit_row(s: &State, th: &Theme, hit: &SearchHit, current: bool) -> El {
    let item = col()
        .key(format!("hit-{}", hit.thread))
        .role("option")
        .label(hit.title.clone())
        .a11y_selected(current)
        .focusable(true)
        .hit()
        .w_full()
        .min_h(size::ROW)
        .px(space::X2)
        .py(space::X1 + 1.0)
        .gap(1.0)
        .radius(radius::CONTROL);
    let item = if current {
        glass::lit(th, item)
    } else {
        motion::hover(item, th.hover)
    };
    let snippet = hit.snippet.as_ref().map(|snippet| {
        let glyph = match hit.field {
            SearchField::Branch => Some(&icon::GIT_BRANCH),
            SearchField::PullRequest => Some(&icon::GIT_PULL_REQUEST),
            SearchField::Title | SearchField::Message => None,
        };
        row()
            .w_full()
            .gap(space::X1)
            .center_y()
            .children(glyph.map(|g| icon::icon(g, th.ink3)))
            .child(
                marked(th, snippet, &hit.marks, false)
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            )
    });
    let hit_ = hit.clone();
    item.on_press(move |s: &mut State| s.open_hit(&hit_))
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .child(
                    marked(th, &hit.title, &hit.title_marks, true)
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(text::line(th, place(s, hit), text::UI).color(th.ink3)),
        )
        .children(snippet)
}

impl State {
    /// Opens `hit`'s thread; when a message matched, the transcript goes to it with the word
    /// found there marked.
    pub fn open_hit(&mut self, hit: &SearchHit) {
        self.clear_search();
        self.search_ui.reveal = hit.item.clone().map(|item| {
            let word = hit
                .snippet
                .as_deref()
                .and_then(|snippet| {
                    ranges(snippet, &hit.marks)
                        .first()
                        .map(|r| snippet[r.clone()].to_owned())
                })
                .unwrap_or_default();
            Reveal {
                thread: hit.thread.clone(),
                item,
                word,
            }
        });
        self.open_thread(hit.thread.clone());
    }

    /// Takes a reply to the palette's search.
    pub(crate) fn search_update(&mut self, update: &Update) {
        if let Update::Failed { request, .. } = update
            && self.search_ui.palette_pending.as_ref() == Some(request)
        {
            self.search_ui.palette_pending = None;
            self.search_ui.palette_result = Lookup::Failed;
        }
        if let Update::Replied {
            request,
            reply: Reply::SearchResults { query, hits },
        } = update
            && self.search_ui.palette_pending.as_ref() == Some(request)
        {
            self.search_ui.palette_pending = None;
            if *query == self.search_ui.palette_sent {
                self.search_ui.palette_result = Lookup::Answered;
                self.search_ui.palette_hits.clone_from(hits);
                self.search_ui.palette_revision += 1;
            }
        }
    }
}

/// The palette's query, when it asks the commander about messages: not `>` (actions), and long
/// enough to mean something.
fn palette_query(s: &State) -> String {
    let text = s.palette.query.text.trim();
    if !s.palette.open || text.starts_with('>') || text.chars().count() < PALETTE_MIN {
        return String::new();
    }
    text.to_owned()
}

/// Every frame: the palette's query to the commander when it changed, and a hit's message
/// once its thread's transcript has it. True when the state changed.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = false;
    let query = palette_query(s);
    if query != s.search_ui.palette_sent {
        s.search_ui.palette_sent.clone_from(&query);
        s.search_ui.palette_result = Lookup::Unanswered;
        s.search_ui.palette_hits.clear();
        s.search_ui.palette_revision += 1;
        s.search_ui.palette_pending = None;
        if !query.is_empty() {
            let channel = s
                .search_ui
                .palette_channel
                .get_or_insert_with(|| ftll_client::new_request_id().0)
                .clone();
            s.search_ui.palette_pending = s.outbox.as_ref().map(|outbox| {
                outbox.send(Command::ThreadSearch {
                    query,
                    limit: PALETTE_LIMIT,
                    channel: Some(channel),
                })
            });
        }
        changed = true;
    }
    changed | reveal(s, tx)
}

/// Shows a hit's message once its thread is open with it: the find bar opens on the word that
/// matched, at that message.
fn reveal(s: &mut State, tx: &mut Tx) -> bool {
    let Some(want) = &s.search_ui.reveal else {
        return false;
    };
    if s.selected.as_ref() != Some(&want.thread) {
        // The user went elsewhere before it arrived.
        if s.selected.is_some() {
            s.search_ui.reveal = None;
        }
        return false;
    }
    if s.thread().is_none() || !s.transcript.timeline.index_of.contains_key(&want.item) {
        return false;
    }
    let want = s.search_ui.reveal.take().expect("checked above");
    let mut hits = match s.thread() {
        Some(view) if !want.word.is_empty() => crate::thread::find::search(view, &want.word),
        _ => Vec::new(),
    };
    if !hits.contains(&want.item) {
        hits.push(want.item.clone());
    }
    let current = hits.iter().position(|i| *i == want.item).unwrap_or_default();
    let content = s.transcript.timeline.content;
    s.open_find();
    if let Some(find) = &mut s.transcript.find {
        find.query = rune::TextEdit::new(&want.word);
        find.set_hits(hits, (want.word.clone(), content));
        find.current = current;
    }
    s.reveal_hit(tx);
    true
}

/// The palette's rows for its message hits, after its own: one per hit, under Messages.
pub fn palette_items(s: &State) -> Vec<crate::palette::Item> {
    s.search_ui
        .palette_hits
        .iter()
        .enumerate()
        .map(|(n, hit)| crate::palette::Item {
            pick: crate::palette::Pick::Message(n),
            label: hit.snippet.clone().unwrap_or_else(|| hit.title.clone()),
            kind: hit.title.as_str().into(),
            status: None,
            section: crate::palette::Section::Messages,
        })
        .collect()
}

/// The matched words of the palette's message hit `n`, in its label.
pub fn palette_marks(s: &State, n: usize) -> Vec<Range<usize>> {
    let Some(hit) = s.search_ui.palette_hits.get(n) else {
        return Vec::new();
    };
    match &hit.snippet {
        Some(snippet) => ranges(snippet, &hit.marks),
        None => ranges(&hit.title, &hit.title_marks),
    }
}
