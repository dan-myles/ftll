//! Thread search across machines: hits from the commander's index over every machine's mirror,
//! drawn with their matched words, in the sidebar's Search and in ⌘K; a hit opens its thread at
//! the message that matched.
//!
//! Each surface has a channel. A new query cancels its predecessor there, and
//! only the reply to the latest request can replace the results.

pub mod scenes;
#[cfg(test)]
mod tests;
pub(crate) mod view;

use std::ops::Range;

use ftll_client::Update;
use ftll_protocol::{Command, Reply, RequestId, SearchField, SearchHit, ThreadId, TurnItemId};
use rune::{El, Tx, row};

use crate::app::State;
use crate::theme::{Theme, icon, size, space, text};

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
    /// Last activity of each result's thread when the answer arrived.
    pub(crate) palette_times: Vec<Option<i64>>,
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

/// The store indexes a linked pull as "#number title". Never interpret a message or a
/// branch that happens to start with a number as a pull request.
fn pull(hit: &SearchHit) -> Option<(u64, &str)> {
    if hit.field != SearchField::PullRequest {
        return None;
    }
    let snippet = hit.snippet.as_deref()?.strip_prefix('#')?;
    let (number, title) = snippet.split_once(' ').unwrap_or((snippet, ""));
    Some((number.parse().ok()?, title))
}

/// Only the branch and pull replace the thread name. A message opens in its parent thread.
fn headline(hit: &SearchHit) -> (&str, Vec<Range<usize>>) {
    if matches!(hit.field, SearchField::Branch | SearchField::PullRequest)
        && let Some(snippet) = hit.snippet.as_deref()
    {
        let title = pull(hit)
            .map(|(_, title)| title)
            .filter(|t| !t.is_empty())
            .unwrap_or(snippet);
        let offset = snippet.len() - title.len();
        let marks = ranges(snippet, &hit.marks)
            .into_iter()
            .filter(|r| r.start >= offset)
            .map(|r| r.start - offset..r.end - offset)
            .collect();
        return (title, marks);
    }
    (&hit.title, ranges(&hit.title, &hit.title_marks))
}

/// Where a hit lives: its project, and its machine when there is more than one.
pub fn place(s: &State, hit: &SearchHit) -> String {
    let project = crate::sidebar::project_label(s, &hit.project).unwrap_or_default();
    with_machine(s, hit, project)
}

fn with_machine(s: &State, hit: &SearchHit, project: String) -> String {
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

impl State {
    /// Open the linked pull request, the thread, or the matching message in context.
    pub fn open_hit(&mut self, hit: &SearchHit) {
        if let Some((number, _)) = pull(hit) {
            self.search_ui.reveal = None;
            self.preview_pull(hit.project.clone(), number, view::detail(self, hit));
            return;
        }
        if hit.item.is_none() {
            self.clear_search();
        }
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
        self.open_search_thread(hit.thread.clone());
    }

    pub(crate) fn open_search_thread(&mut self, thread: ThreadId) {
        if self.selected.as_ref() == Some(&thread) {
            self.show_thread_pane();
        }
        self.open_thread(thread);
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
                // A result need not appear in the local title index. Resolve the
                // whole batch once, before scrolling or moving the selection.
                let times = &mut self.search_ui.palette_times;
                times.clear();
                times.resize(hits.len(), None);
                let mut wanted: std::collections::HashMap<_, _> =
                    hits.iter().enumerate().map(|(i, hit)| (&hit.thread, i)).collect();
                for thread in &self.store.shell.threads {
                    if wanted.is_empty() {
                        break;
                    }
                    if let Some(i) = wanted.remove(&thread.id) {
                        times[i] = Some(thread.updated_at);
                    }
                }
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
        s.search_ui.palette_times.clear();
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
        find.from_search = true;
        find.query = rune::TextEdit::new(&want.word);
        find.set_hits(hits, (want.word.clone(), content));
        find.current = current;
    }
    s.reveal_hit(tx);
    true
}

/// A title that matched locally already has a row. Keep its full-text message hits
/// because opening one of them also jumps to a specific passage.
pub fn palette_items(s: &State) -> Vec<crate::palette::Item> {
    use crate::palette::{Item, Pick, Section};
    if s.search_ui.palette_sent != s.palette.query.text.trim() {
        return Vec::new();
    }
    s.search_ui
        .palette_hits
        .iter()
        .enumerate()
        .filter(|(_, hit)| {
            hit.field != SearchField::Title || !s.palette.shown.iter().any(|&(_, i)| {
                matches!(&s.palette.items[i as usize].pick, Pick::Thread(id) if id == &hit.thread)
            })
        })
        .map(|(n, hit)| {
            let message = hit.field == SearchField::Message;
            let detail = if message {
                hit.snippet.clone().unwrap_or_else(|| place(s, hit))
            } else {
                view::detail(s, hit)
            };
            Item {
                pick: Pick::Message(n),
                label: headline(hit).0.to_owned(),
                kind: detail.into(),
                status: None,
                section: if message {
                    Section::Messages
                } else {
                    Section::Threads
                },
            }
        })
        .collect()
}

pub fn palette_marks(s: &State, n: usize) -> Vec<Range<usize>> {
    s.search_ui
        .palette_hits
        .get(n)
        .map(|hit| headline(hit).1)
        .unwrap_or_default()
}
