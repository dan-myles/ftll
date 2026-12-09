//! The selected thread: its header, transcript and composer.
//!
//! - [`timeline`]: which items are drawn, grouped and in what rows; rebuilt only on structural
//!   change. The transcript windows those rows with `virtual_rows`.
//! - [`items`]: messages, reasoning, plans, subagents, dividers, turn ends.
//! - [`tools`]: the activity log of tool calls. [`diff`]: file changes.
//! - [`markdown`]: replies, code blocks and file links. [`links`]: what a file reference is.
//! - [`images`], [`find`]: thumbnails and zoom; find in thread.
//! - [`state`]: what the transcript remembers, and the [`Intent`]s it raises for other panes.

pub mod diff;
pub mod find;
pub mod images;
pub mod items;
pub mod links;
pub mod markdown;
pub mod output;
pub mod scenes;
pub mod state;
pub mod timeline;
pub mod tools;

pub use state::{Intent, TranscriptState};
pub use timeline::ToolVisibility;

use ftll_protocol::ThreadStatus;
use rune::tok::{radius, type_};
use rune::{El, GrowthSpec, Key, KeyEvent, ScrollSpec, Tx, col, memo, row, text};

use crate::app::State;
use crate::composer;
use crate::theme::{self, Palette, Tone};
use timeline::Row;

/// A row's height before it is measured.
const ESTIMATED_ROW: f32 = 64.0;
/// How far a subagent's work sits in from the card above it.
const NEST_INDENT: f32 = 20.0;

pub fn view(s: &State, p: &Palette) -> El {
    let Some(id) = &s.selected else {
        return empty(s, p);
    };
    let title = s
        .thread()
        .map(|v| v.thread.title.clone())
        .or_else(|| s.store.shell.thread(id).map(|t| t.title.clone()))
        .unwrap_or_default();
    let status = if s.running() {
        ThreadStatus::Running
    } else {
        ThreadStatus::Idle
    };
    let header = row()
        .key("thread-header")
        .w_full()
        .h(44.0)
        .px(20.0)
        .gap(8.0)
        .center_y()
        .border(1.0, p.border)
        .child(
            text(title)
                .key("thread-title")
                .font(type_::TITLE)
                .color(p.text)
                .truncate()
                .shrink(),
        )
        .children((status == ThreadStatus::Running).then(|| {
            row()
                .gap(6.0)
                .center_y()
                .child(theme::dot(p.running))
                .child(text("Working").font(type_::LABEL).color(p.muted))
        }))
        .child(row().grow(1.0))
        .child(visibility(s, p))
        .child(theme::button(p, "find-open", "Find", Tone::Plain).on_press(|s: &mut State| s.open_find()));

    let mut thread = col()
        .key("thread")
        .grow(1.0)
        .shrink()
        .w_full()
        .on_key(|s: &mut State, key: &KeyEvent, tx: &mut Tx| on_key(s, key, tx))
        .child(header);
    if let Some(find) = &s.transcript.find {
        thread = thread.child(
            col()
                .w_full()
                .px(24.0)
                .pt(10.0)
                .items_center()
                .child(find::bar(find, p)),
        );
    }
    thread = thread.child(transcript(s, p)).child(footer(s, p));
    thread.children(images::zoomed(s, p))
}

/// The app's poll: redraws for finished image decodes.
pub fn poll(s: &mut State, _: f64, _: &mut Tx) -> bool {
    s.transcript.images.poll()
}

/// mod+F finds in the thread; Escape closes the find bar or the zoomed image.
pub fn on_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    if key.is_command('f') && s.selected.is_some() {
        s.open_find();
        return true;
    }
    if key.key == Key::Escape {
        if s.transcript.zoomed.is_some() {
            s.transcript.zoom(None);
            return true;
        }
        if s.transcript.find.is_some() {
            s.close_find();
            return true;
        }
    }
    false
}

impl State {
    /// Opens or closes what `key` names, and redraws the rows that changes.
    pub fn toggle(&mut self, key: &str) {
        self.transcript.toggle(key);
        let view = self.selected.as_ref().and_then(|id| self.store.threads.get(id));
        self.transcript.sync(view);
    }

    pub fn set_tool_visibility(&mut self, mode: ToolVisibility) {
        self.transcript.set_visibility(mode);
        let view = self.selected.as_ref().and_then(|id| self.store.threads.get(id));
        self.transcript.sync(view);
    }
}

/// Show all tool calls, hide the successful ones, or hide them all.
fn visibility(s: &State, p: &Palette) -> El {
    let current = s.transcript.timeline.mode();
    let mut group = row()
        .key("tool-visibility")
        .gap(2.0)
        .padding(2.0)
        .radius(radius::SM)
        .fill(p.control);
    for mode in ToolVisibility::ALL {
        let on = mode == current;
        group = group.child(
            row()
                .key(format!("tools-{mode:?}"))
                .role("radio")
                .label(mode.label())
                .a11y_selected(on)
                .focusable(true)
                .h(24.0)
                .px(8.0)
                .center()
                .radius(radius::SM)
                .fill(if on { p.card } else { p.control })
                .child(
                    text(mode.label())
                        .font(type_::LABEL)
                        .color(if on { p.text } else { p.muted })
                        .nowrap(),
                )
                .on_press(move |s: &mut State| s.set_tool_visibility(mode)),
        );
    }
    group
}

fn transcript(s: &State, p: &Palette) -> El {
    let scroller = col()
        .key("transcript")
        .grow(1.0)
        .shrink()
        .w_full()
        .px(24.0)
        .py(20.0)
        .items_center()
        .scroll(ScrollSpec { stick_bottom: true })
        .scroll_anchor()
        .on_at_bottom(|s: &mut State, at| s.transcript.at_bottom = at);
    let placeholder = |label: &str| {
        text(label.to_owned())
            .key("transcript-empty")
            .font(type_::BODY)
            .color(p.muted)
    };
    let Some(view) = s.thread() else {
        return scroller.child(placeholder("Loading…"));
    };
    if view.items.is_empty() {
        return scroller.child(placeholder("Send a message to start."));
    }
    let timeline = &s.transcript.timeline;
    let palette = *p;
    scroller.child(
        col()
            .key("transcript-items")
            .w_full()
            .max_w(theme::TRANSCRIPT_WIDTH)
            .growth(GrowthSpec::default())
            .virtual_rows(
                timeline.rows.len(),
                ESTIMATED_ROW,
                |s: &State, i| s.transcript.timeline.keys[i].as_str().into(),
                move |s: &State, i| row_view(s, &palette, i),
            )
            .virtual_rows_version(timeline.version)
            .virtual_rows_append_only(),
    )
}

/// One row, rebuilt only when what it shows changed.
fn row_view(s: &State, p: &Palette, i: usize) -> El {
    let Some(view) = s.thread() else { return col() };
    let timeline = &s.transcript.timeline;
    let (Some(row_), Some(key)) = (timeline.rows.get(i), timeline.keys.get(i)) else {
        return col();
    };
    let shows = match *row_ {
        Row::Item { index, .. } | Row::Tool { index, .. } => images::of(&view.items[index].body),
        _ => &[],
    };
    let version = (
        timeline.row_revision(view, row_),
        s.transcript.epoch,
        p.dark,
        s.transcript.images.ready(shows),
    );
    memo(key.clone(), version, || {
        s.transcript.row_builds.set(s.transcript.row_builds.get() + 1);
        let (content, depth, tight) = match *row_ {
            Row::Item { index, depth } => (items::view(s, p, view, index), depth, false),
            Row::Tool { index, depth, last } => (tools::call(s, p, &view.items[index]), depth, !last),
            Row::Fold { first, hidden, depth } => {
                (tools::fold(p, &view.items[first].id, hidden), depth, true)
            }
            Row::TurnEnd(run) => (items::turn_end(s, p, view, &view.runs[run]), 0, false),
        };
        let gap = if tight { 2.0 } else { 14.0 };
        let open_card = match *row_ {
            Row::Item { index, .. } => {
                let item = &view.items[index];
                matches!(item.body, ftll_protocol::TurnItemBody::Subagent { .. })
                    && s.transcript.is_expanded(&timeline::card_key(&item.id))
            }
            _ => false,
        };
        match depth {
            // An open card runs straight into its work below.
            0 if open_card => col().w_full().child(content),
            0 => col().w_full().pb(gap).child(content),
            // A subagent's work carries its card's tone, its content aligned with the card's.
            depth => col()
                .w_full()
                .fill(items::group_tone(p))
                .pl(12.0 + f32::from(depth - 1) * NEST_INDENT)
                .pr(12.0)
                .pb(gap)
                .child(content),
        }
    })
}

/// Jump to latest, the last confirmation, and the composer.
fn footer(s: &State, p: &Palette) -> El {
    let mut footer = col()
        .key("thread-footer")
        .w_full()
        .px(24.0)
        .pb(20.0)
        .gap(8.0)
        .items_center();
    let mut notes = row().key("transcript-notes").gap(8.0).center_y();
    let mut any = false;
    if !s.transcript.at_bottom && s.thread().is_some_and(|v| !v.items.is_empty()) {
        any = true;
        notes = notes.child(
            theme::button(p, "jump-latest", "Jump to latest ↓", Tone::Plain).on_press_tx(
                |s: &mut State, tx: &mut Tx| {
                    s.transcript.at_bottom = true;
                    tx.scroll_to_bottom("transcript");
                },
            ),
        );
    }
    if let Some(toast) = &s.transcript.toast {
        any = true;
        notes = notes.child(
            row()
                .key("toast")
                .role("status")
                .h(28.0)
                .px(12.0)
                .center_y()
                .radius(radius::SM)
                .fill(p.card)
                .border(1.0, p.border)
                .child(text(toast.clone()).font(type_::LABEL).color(p.text).nowrap())
                .on_press(|s: &mut State| s.transcript.toast = None),
        );
    }
    if any {
        footer = footer.child(notes);
    }
    footer.child(composer::view(s, p))
}

fn empty(s: &State, p: &Palette) -> El {
    let detail = if s.store.shell.projects.is_empty() {
        "Add a project folder in the sidebar, then start a thread in it."
    } else {
        "Pick a thread, or press New beside a project."
    };
    col()
        .key("empty")
        .grow(1.0)
        .w_full()
        .center()
        .gap(8.0)
        .child(
            text(crate::APP_NAME)
                .key("title")
                .font(type_::TITLE)
                .color(p.text),
        )
        .child(text(detail).key("detail").font(type_::BODY).color(p.muted))
}

#[cfg(test)]
mod tests;
