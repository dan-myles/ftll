//! Find in the current thread (mod+F): every item whose text holds the query, and the one shown.

use crate::i18n::Translate;
use std::collections::HashSet;

use ftll_client::ThreadView;
use ftll_protocol::{TurnItem, TurnItemBody, TurnItemId};
use rune::{El, TextEdit, row, text_input};

use super::timeline::{self, ToolVisibility};
use super::{markdown, output};
use crate::app::State;
use crate::theme::parts::{Glyph, glyph};
use crate::theme::{self, Theme, motion, size, space, text};
use ftll_design::theme::brand;

#[derive(Debug, Default)]
pub struct Find {
    pub query: TextEdit,
    /// A jump from fleet search keeps its query in the sidebar. ⌘F opens the full editor.
    pub from_search: bool,
    /// Matching items, in transcript order, by id so new items never shift them.
    pub hits: Vec<TurnItemId>,
    hit_set: HashSet<TurnItemId>,
    pub current: usize,
    /// The query `hits` are for, and the transcript's content then. Typing doesn't search;
    /// Return or Next does, again whenever either has changed.
    pub searched: Option<(String, u64)>,
    /// Exactly where the hit being shown is, where that is finer than its item.
    pub at: Option<At>,
}

/// Where a match sits inside an item, for the part that draws it to mark and key it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum At {
    /// Byte `offset` of `item`'s output.
    Output { item: TurnItemId, offset: usize },
    /// Line `line` (as [`super::diff::lines`] numbers them) of patch `patch` of `item`.
    Patch {
        item: TurnItemId,
        patch: usize,
        line: usize,
    },
}

impl Find {
    pub fn current_item(&self) -> Option<&TurnItemId> {
        self.hits.get(self.current)
    }

    /// Where in `item`'s output the shown match is, if it is there.
    pub fn output_match(&self, item: &TurnItemId) -> Option<usize> {
        match &self.at {
            Some(At::Output { item: at, offset }) if at == item => Some(*offset),
            _ => None,
        }
    }

    /// Which line of patch `patch` of `item` the shown match is on, if it is there.
    pub fn patch_match(&self, item: &TurnItemId, patch: usize) -> Option<usize> {
        match &self.at {
            Some(At::Patch {
                item: at,
                patch: p,
                line,
            }) if at == item && *p == patch => Some(*line),
            _ => None,
        }
    }

    pub fn is_hit(&self, item: &TurnItemId) -> bool {
        self.hit_set.contains(item)
    }

    /// Takes new hits, staying on the item shown if it still matches.
    pub fn set_hits(&mut self, hits: Vec<TurnItemId>, searched: (String, u64)) {
        let shown = self.current_item().cloned();
        self.current = shown
            .and_then(|id| hits.iter().position(|h| *h == id))
            .unwrap_or(0);
        self.hit_set = hits.iter().cloned().collect();
        self.hits = hits;
        self.searched = Some(searched);
    }

    /// Whether the hits are for what's typed and the transcript as it is.
    pub fn is_fresh(&self, content: u64) -> bool {
        self.searched
            .as_ref()
            .is_some_and(|(query, at)| *query == self.query.text && *at == content)
    }
}

/// The text find looks in for one item.
fn haystack(item: &TurnItem) -> String {
    match &item.body {
        TurnItemBody::UserMessage { text, .. } => text.clone(),
        TurnItemBody::AssistantMessage { text, .. } | TurnItemBody::Reasoning { text, .. } => text.clone(),
        TurnItemBody::CommandExecution { command, output, .. } => {
            format!("{command}\n{}", output.as_deref().unwrap_or_default())
        }
        TurnItemBody::FileChange { path, diffs } => {
            let mut all = path.clone();
            for diff in diffs {
                all.push('\n');
                all.push_str(&diff.patch);
            }
            all
        }
        TurnItemBody::Tool {
            name, input, output, ..
        } => format!("{name}\n{input}\n{}", output.as_deref().unwrap_or_default()),
        // Approvals: a question's title and its questions.
        TurnItemBody::UserInputRequest { title, questions, .. } => {
            let mut all = title.clone();
            for question in questions {
                all.push('\n');
                all.push_str(&question.question);
            }
            all
        }
        TurnItemBody::ApprovalRequest {
            action, resources, ..
        } => format!("{action} {}", resources.join(" ")),
        TurnItemBody::Error { message } | TurnItemBody::SystemNotice { message } => message.clone(),
        TurnItemBody::TodoList { todos } => todos
            .iter()
            .map(|t| t.content.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        TurnItemBody::Subagent {
            description,
            prompt,
            result,
            ..
        } => format!(
            "{description}\n{prompt}\n{}",
            result.as_deref().unwrap_or_default()
        ),
        TurnItemBody::Compaction { summary, .. } => summary.clone().unwrap_or_default(),
        TurnItemBody::Usage { .. } => String::new(),
    }
}

/// Items whose text contains `query`, ignoring case. Runs on Return or Next, never per frame.
pub fn search(view: &ThreadView, query: &str) -> Vec<TurnItemId> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return Vec::new();
    }
    view.items
        .iter()
        .filter(|item| !matches!(item.body, TurnItemBody::Usage { .. }))
        .filter(|item| haystack(item).to_lowercase().contains(&query))
        .map(|item| item.id.clone())
        .collect()
}

impl State {
    pub fn open_find(&mut self) {
        self.transcript.find.get_or_insert_default().from_search = false;
        self.transcript.epoch += 1;
    }

    pub fn close_find(&mut self) {
        self.transcript.find = None;
        self.transcript.epoch += 1;
    }

    /// Moves to the next hit (or the previous with `back`), wrapping around. When the query or
    /// the transcript changed since the last search, searches again instead, staying on the item
    /// shown if it still matches.
    pub fn find_step(&mut self, back: bool, tx: &mut rune::Tx) {
        let view = self.selected.as_ref().and_then(|id| self.store.threads.get(id));
        let content = self.transcript.timeline.content;
        let Some(find) = &mut self.transcript.find else {
            return;
        };
        if !find.is_fresh(content) {
            let hits = view
                .map(|view| search(view, &find.query.text))
                .unwrap_or_default();
            find.set_hits(hits, (find.query.text.clone(), content));
        } else if !find.hits.is_empty() {
            let count = find.hits.len();
            find.current = if back {
                (find.current + count - 1) % count
            } else {
                (find.current + 1) % count
            };
        }
        self.transcript.epoch += 1;
        self.reveal_hit(tx);
    }

    /// Opens everything hiding the current hit (its subagent cards, a fold, a visibility mode,
    /// folded reasoning or tool output, `<details>`), then scrolls to it.
    pub(crate) fn reveal_hit(&mut self, tx: &mut rune::Tx) {
        let Some(view) = self.selected.as_ref().and_then(|id| self.store.threads.get(id)) else {
            return;
        };
        let Some(find) = &self.transcript.find else { return };
        let Some(&index) = find
            .current_item()
            .and_then(|id| self.transcript.timeline.index_of.get(id))
        else {
            return;
        };
        let query = find.query.text.trim().to_lowercase();
        let item = &view.items[index];
        let transcript = &mut self.transcript;
        let mut open = vec![];
        // What to scroll to once the row is on screen: the match itself where it can be named.
        let mut target = None;
        let mut targets = Vec::new();
        let mut place = None;
        match &item.body {
            TurnItemBody::Reasoning { text, .. } => {
                open.push(format!("reasoning-{}", item.id));
                open.extend(details_with(item, text, &query));
                target = Some(markdown::CURRENT_MATCH.to_owned());
            }
            TurnItemBody::AssistantMessage { text, .. } => {
                open.extend(details_with(item, text, &query));
                target = Some(markdown::CURRENT_MATCH.to_owned());
            }
            TurnItemBody::Subagent { prompt, .. } if markdown::holds(prompt, &query) => {
                open.push(timeline::card_key(&item.id));
            }
            TurnItemBody::FileChange { diffs, .. } => {
                let found = diffs.iter().enumerate().find_map(|(n, d)| {
                    let line = super::diff::lines(&d.patch)
                        .iter()
                        .position(|l| markdown::holds(l.text, &query))?;
                    Some((n, line))
                });
                if let Some((patch, line)) = found {
                    open.push(format!("diff-{}-{patch}", item.id));
                    // In a finished turn the patch sits in the changes card, under its file row.
                    open.push(format!("file-{}-{patch}", item.id));
                    place = Some(At::Patch {
                        item: item.id.clone(),
                        patch,
                        line,
                    });
                    target = Some(markdown::CURRENT_MATCH.to_owned());
                }
            }
            body if timeline::is_tool(body) => {
                open.push(format!("tool-{}", item.id));
                if !transcript.timeline.mode().shows(item) {
                    transcript.set_visibility(ToolVisibility::All);
                }
                if let Some(text) = output::text_of(body)
                    && let Some(offset) = find_ignoring_case(text, &query)
                {
                    let (chunk, _) = transcript.outputs.chunk_of(&item.id, text, offset);
                    place = Some(At::Output {
                        item: item.id.clone(),
                        offset,
                    });
                    // The chunk first, so the box holding the line has it mounted, then the line.
                    targets.push(chunk);
                    target = Some(markdown::CURRENT_MATCH.to_owned());
                }
            }
            _ => {}
        }
        // Every card it sits in.
        let mut at = item.parent.clone();
        for _ in 0..64 {
            let Some(card) = at else { break };
            open.push(timeline::card_key(&card));
            at = transcript
                .timeline
                .index_of
                .get(&card)
                .and_then(|&i| view.items[i].parent.clone());
        }
        // The finished turn it sits in, folded behind its head, and that turn's changes card.
        let mut root = item;
        for _ in 0..64 {
            match root
                .parent
                .as_ref()
                .and_then(|p| transcript.timeline.index_of.get(p))
            {
                Some(&i) => root = &view.items[i],
                None => break,
            }
        }
        if let Some(run) = root.run.as_ref().filter(|run| {
            view.runs
                .iter()
                .any(|r| &r.id == *run && r.status != ftll_protocol::RunStatus::Running)
        }) {
            open.push(timeline::turn_key(run));
            let fold = format!("changes-fold-{run}");
            if transcript.is_expanded(&fold) {
                transcript.toggle(&fold);
            }
        }
        for key in open {
            if !transcript.is_expanded(&key) {
                transcript.toggle(&key);
            }
        }
        transcript.sync(Some(view));
        if let Some(&first) = transcript.timeline.folded_in.get(&index) {
            transcript.toggle(&timeline::fold_key(&view.items[first].id));
            transcript.sync(Some(view));
        }
        if let Some(find) = &mut transcript.find {
            find.at = place;
        }
        transcript.epoch += 1;
        if let Some(&row) = transcript.timeline.row_of.get(&index) {
            // A find jump lands at once: what it opened takes its full height in this commit,
            // so the match is where the scroll goes, not where a growing row will put it.
            tx.instant();
            let row = transcript.timeline.keys[row].clone();
            tx.scroll_into_view(row.clone());
            for key in targets {
                tx.scroll_into_view(key);
            }
            if let Some(target) = target {
                tx.scroll_center(target);
            }
        }
    }
}

/// Where `query` (already lowercase) first occurs in `text`, ignoring ASCII case.
fn find_ignoring_case(text: &str, query: &str) -> Option<usize> {
    if query.is_empty() {
        return None;
    }
    if !query.is_ascii() {
        return text
            .to_lowercase()
            .find(query)
            .filter(|&at| text.is_char_boundary(at));
    }
    let (text, query) = (text.as_bytes(), query.as_bytes());
    text.windows(query.len())
        .position(|w| w.eq_ignore_ascii_case(query))
}

/// The keys of the `<details>` blocks in `item`'s reply that hold `query`.
fn details_with(item: &TurnItem, text: &str, query: &str) -> Vec<String> {
    if !text.contains("<details") || query.is_empty() {
        return Vec::new();
    }
    markdown::segments(text)
        .into_iter()
        .enumerate()
        .filter_map(|(n, segment)| match segment {
            markdown::Segment::Details { summary, body } => {
                let holds = summary.to_lowercase().contains(query) || body.to_lowercase().contains(query);
                holds.then(|| format!("details-{}-{n}", item.id))
            }
            markdown::Segment::Markdown(_) => None,
        })
        .collect()
}

// Keep the controls mounted as the search moves to another result.
fn counter(th: &Theme, label: String, font: rune::TextStyle) -> El {
    motion::words(
        th,
        row().key(format!("match-{label}")).shrink().child(
            text::clipped(th, label, font)
                .key("find-count")
                .shrink()
                .color(th.ink3),
        ),
    )
}

/// The find bar above the transcript: a hairline card with the query, the count, and the keys.
pub fn bar(find: &Find, th: &Theme) -> El {
    if find.from_search {
        let count = find.hits.len();
        let label = if count == 0 {
            th.tr("No results").to_owned()
        } else {
            localized!(
                th,
                "Match {} of {count}",
                "Resultado {} de {count}",
                find.current + 1
            )
        };
        let step = |key: &str, name: &str, glyph: &str, back| {
            super::items::quiet(th, key.to_owned(), name, glyph)
                .on_press_tx(move |s: &mut State, tx| s.find_step(back, tx))
        };
        return row()
            .key("find-bar")
            .w_full()
            .max_w(size::MEASURE)
            .center_y()
            .child(counter(th, label, crate::search::view::TITLE))
            .child(step("find-prev", th.tr("Previous"), "↑", true))
            .child(step("find-next", th.tr("Next"), "↓", false))
            .child(
                theme::parts::icon_button_at(th, &theme::icon::X, th.tr("Close"), size::CHIP)
                    .key("find-close")
                    .on_press(State::close_find),
            );
    }
    let stale = find
        .searched
        .as_ref()
        .is_none_or(|(query, _)| *query != find.query.text);
    let count = match (find.hits.len(), find.query.text.trim().is_empty()) {
        (_, true) => String::new(),
        _ if stale => th.tr("Return to search").into(),
        (0, false) => th.tr("No results").into(),
        (n, false) => localized!(th, "{} of {n}", "{} de {n}", find.current + 1),
    };
    let field = text_input(&find.query, th.text(text::REPLY))
        .key("find-input")
        .label(th.tr("Find in thread"))
        .placeholder(th.tr("Find in thread"), th.ink3)
        .color(th.ink)
        .single_line()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(space::X1)
        .on_edit_opt(|s: &mut State| s.transcript.find.as_mut().map(|find| &mut find.query))
        .on_submit(|s: &mut State, tx| s.find_step(false, tx))
        .on_escape(|s: &mut State, _| s.close_find())
        .autofocus();
    let key = |key: &str, label: &str, hint: &str| {
        motion::hover(
            row()
                .key(key.to_owned())
                .role("button")
                .label(label.to_owned())
                .focusable(true)
                .hit()
                .min_w(size::CHIP)
                .h(size::ICON_BUTTON)
                .center(),
            th.hover,
        )
        .press_fill(th.select)
        .child(text::line(th, hint, text::TURN_META).color(th.ink2))
    };
    row()
        .key("find-bar")
        .w_full()
        .max_w(size::MEASURE)
        .h(46.)
        .px(14.)
        .gap(space::X3)
        .center_y()
        .fill(th.well)
        .border(1., brand::palette(th).input)
        .radius(brand::RADIUS_FIELD)
        .child(glyph(Glyph::Search, th.ink3))
        .child(field)
        .children(crate::search::clear_button(th, "find-input", &find.query, |s| {
            if let Some(find) = &mut s.transcript.find {
                *find = Default::default();
                s.transcript.epoch += 1;
            }
        }))
        .child(counter(th, count, text::TURN_META))
        .child(
            key("find-prev", th.tr("Previous"), "↑").on_press_tx(|s: &mut State, tx| s.find_step(true, tx)),
        )
        .child(key("find-next", th.tr("Next"), "↓").on_press_tx(|s: &mut State, tx| s.find_step(false, tx)))
        .child(key("find-close", th.tr("Done"), "Esc").on_press(|s: &mut State| s.close_find()))
}
