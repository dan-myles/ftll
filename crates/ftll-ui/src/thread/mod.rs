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

use ftll_protocol::TurnItemBody;
use rune::{El, FileDialogOptions, GrowthSpec, Key, KeyEvent, ScrollSpec, Tx, col, el, memo, row};

use crate::app::State;
use crate::composer;
use crate::theme::parts::{Keys, Look, Tone};
use crate::theme::{self, Theme, dither, glass, motion, parts, radius, size, space, text};
use timeline::Row;

/// A row's height before it is measured.
const ESTIMATED_ROW: f32 = 64.0;
/// How far a subagent's work sits in from the card above it.
const NEST_INDENT: f32 = space::X5;
/// Below this main column width the bar drops the model chip.
const BAR_FULL: f32 = 1040.0;
/// git: room for the model chip beside the branch.
const BAR_ROOMY: f32 = 1400.0;

pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let Some(id) = &s.selected else {
        return empty(s, th, window);
    };
    let shell_thread = s.store.shell.thread(id);
    let title = s
        .thread()
        .map(|v| v.thread.title.clone())
        .or_else(|| shell_thread.map(|t| t.title.clone()))
        .unwrap_or_default();
    let project = shell_thread
        .and_then(|t| s.store.shell.projects.iter().find(|p| p.id == t.project))
        .filter(|p| !p.sidebar.scratch)
        .map(|p| p.name.clone());
    let model = shell_thread.and_then(|t| t.model.clone());
    // git: an open right panel takes from the bar's room.
    let wide = window.0 - size::SIDEBAR - s.git_panel_width(window) >= BAR_FULL;
    let label = s.state_label();
    let bar_of = Bar {
        title,
        project,
        // git: the branch takes the model's place unless there is room for both.
        model: model.filter(|_| {
            wide && (s.git_bar().is_none()
                || window.0 - size::SIDEBAR - s.git_panel_width(window) >= BAR_ROOMY)
        }),
        label,
        step: s.appearance.decode.step(),
        mode: s.transcript.timeline.mode(),
        theme: theme::key(th),
        // git
        git: s.git_bar().map(|mut g| {
            g.compact = !wide;
            g
        }),
    };
    // The bar changes only with what it shows, so typing and streaming don't rebuild it.
    let header = memo("thread-header", hash(&bar_of), || bar(th, bar_of));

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
                .px(space::X6)
                .pt(space::X3)
                .items_center()
                .child(find::bar(find, th)),
        );
    }
    thread = thread.child(transcript(s, th)).child(footer(s, th));
    thread.children(images::zoomed(s, th))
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

/// What the thread's bar shows.
#[derive(Hash)]
struct Bar {
    title: String,
    project: Option<String>,
    model: Option<String>,
    label: Option<(theme::Status, &'static str)>,
    step: u32,
    mode: ToolVisibility,
    theme: (bool, bool, bool, u32, theme::Texture, bool),
    // git
    git: Option<crate::git::workspace::BarInfo>,
}

/// The thread's bar: title, project and model chips, its state in the label voice, the tool
/// filter and Find. A drag region, a hairline below.
fn bar(th: &Theme, b: Bar) -> El {
    let natural = rune::text::measure(&b.title, &[], th.text(text::UI_STRONG), None).0;
    glass::bar(
        th,
        row()
            .key("thread-header")
            .window_drag()
            .w_full()
            .h(size::BAR)
            .px(space::X5)
            .gap(space::X2)
            .center_y(),
    )
    .child(
        text::clipped(th, b.title, text::UI_STRONG)
            .key("thread-title")
            .color(th.ink)
            .shrink()
            .min_w(natural.min(parts::TITLE_MIN * th.text_scale)),
    )
    .child(el().w(space::X1))
    .children(b.project.map(|name| parts::chip(th, &name, false, Look::Rest)))
    .children(b.model.map(|m| parts::chip(th, &m, true, Look::Rest)))
    // git: where the thread works and its branch. The composer hosts these once it has a toolbar.
    .children(b.git.as_ref().map(|g| crate::git::workspace::control(th, g)))
    .children(
        b.label
            .map(|(status, label)| parts::state_at(th, status, label, b.step).ml(space::X2)),
    )
    .child(el().grow(1.0))
    .child(visibility(th, b.mode))
    .child(
        theme::button_keys(th, "find-open", "Find", Tone::Quiet, Keys::Text("⌘F"))
            .on_press(|s: &mut State| s.open_find()),
    )
}

fn hash(v: &impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// Show all tool calls, hide the successful ones, or hide them all: pill segments.
fn visibility(th: &Theme, current: ToolVisibility) -> El {
    let h = size::CONTROL;
    let mut group = row()
        .key("tool-visibility")
        .role("radiogroup")
        .h(h)
        .padding(2.0)
        .gap(2.0)
        .radius(radius::pill(h))
        .border(1.0, th.line);
    for mode in ToolVisibility::ALL {
        let on = mode == current;
        let segment = row()
            .key(format!("tools-{mode:?}"))
            .role("radio")
            .label(mode.label())
            .a11y_selected(on)
            .focusable(true)
            .hit()
            .h_full()
            .px(space::X3)
            .center()
            .radius(radius::pill(h - 4.0));
        let segment = if on {
            glass::lit(th, segment)
        } else {
            motion::hover(segment, th.hover)
        };
        group =
            group.child(
                segment
                    .child(
                        text::line(th, mode.label(), if on { text::UI_STRONG } else { text::UI })
                            .color(if on { th.ink } else { th.ink2 }),
                    )
                    .on_press(move |s: &mut State| s.set_tool_visibility(mode)),
            );
    }
    group
}

fn transcript(s: &State, th: &Theme) -> El {
    let scroller = col()
        .key("transcript")
        .grow(1.0)
        .shrink()
        .w_full()
        .px(space::X6)
        .pt(space::X6)
        .pb(space::X5)
        .items_center()
        .scroll(ScrollSpec { stick_bottom: true })
        .scroll_anchor()
        .on_at_bottom(|s: &mut State, at| s.transcript.at_bottom = at);
    let placeholder = |fact: &str, sentence: &str| {
        col()
            .key("transcript-empty")
            .w_full()
            .max_w(size::MEASURE)
            .gap(space::X2)
            .child(text::line(th, fact, text::TITLE).color(th.ink))
            .child(text::para(th, sentence, text::READ).color(th.ink2))
    };
    let Some(view) = s.thread() else {
        return scroller.child(col().key("transcript-empty").w_full().max_w(size::MEASURE).child(
            parts::running(th, dither::id::HOST, s.appearance.pacer.tick(), "Loading"),
        ));
    };
    if view.items.is_empty() {
        return scroller.child(placeholder(
            "Nothing here yet",
            "Send a message to start. The agent works in this project's folder on this machine.",
        ));
    }
    let timeline = &s.transcript.timeline;
    let theme = *th;
    let live = s.live().then(|| {
        let writing = view
            .items
            .last()
            .is_some_and(|i| matches!(i.body, TurnItemBody::AssistantMessage { streaming: true, .. }));
        row()
            .key("live")
            .w_full()
            .max_w(size::MEASURE)
            .h(size::TOOL_LINE)
            .center_y()
            // The bar already says the thread is working; under the reply the strip names only
            // what it adds: that words are arriving.
            .child(if writing {
                parts::running(th, dither::id::HOST, s.appearance.pacer.tick(), "Writing")
            } else {
                parts::thinking(th, dither::id::HOST, s.appearance.pacer.tick(), th.ink2)
            })
    });
    scroller
        .child(
            col()
                .key("transcript-items")
                .w_full()
                .max_w(size::MEASURE)
                .growth(GrowthSpec::default())
                .virtual_rows(
                    timeline.rows.len(),
                    ESTIMATED_ROW,
                    |s: &State, i| s.transcript.timeline.keys[i].as_str().into(),
                    move |s: &State, i| row_view(s, &theme, i),
                )
                .virtual_rows_version(timeline.version)
                .virtual_rows_append_only(),
        )
        .children(live)
}

/// One row, rebuilt only when what it shows changed.
fn row_view(s: &State, th: &Theme, i: usize) -> El {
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
        theme::key(th),
        s.transcript.images.ready(shows),
    );
    memo(key.clone(), version, || {
        s.transcript.row_builds.set(s.transcript.row_builds.get() + 1);
        let (content, depth, tight) = match *row_ {
            Row::Item { index, depth } => (items::view(s, th, view, index), depth, false),
            Row::Tool { index, depth, last } => (tools::call(s, th, &view.items[index]), depth, !last),
            Row::Fold { first, hidden, depth } => {
                (tools::fold(th, &view.items[first].id, hidden), depth, true)
            }
            Row::TurnEnd(run) => (items::turn_end(s, th, view, &view.runs[run]), 0, false),
        };
        let gap = if tight { 0.0 } else { space::X4 };
        let open_card = match *row_ {
            Row::Item { index, .. } => {
                let item = &view.items[index];
                matches!(item.body, ftll_protocol::TurnItemBody::Subagent { .. })
                    && s.transcript.is_expanded(&timeline::card_key(&item.id))
            }
            _ => false,
        };
        match depth {
            // An open card's work hangs right under it.
            0 if open_card => col().w_full().pb(space::X2).child(content),
            0 => col().w_full().pb(gap).child(content),
            // A subagent's work hangs under its card on a hairline, one step in per level.
            depth => col().w_full().pl(space::X4).child(
                col()
                    .w_full()
                    .pl(space::X4 + f32::from(depth - 1) * NEST_INDENT)
                    .pb(gap)
                    .border_sides(glass::LEFT, th.line)
                    .child(content),
            ),
        }
    })
}

/// Jump to latest, the last confirmation, and the composer.
fn footer(s: &State, th: &Theme) -> El {
    let mut footer = col()
        .key("thread-footer")
        .w_full()
        .px(space::X6)
        .pb(space::X5)
        .gap(space::X2)
        .items_center();
    let mut notes = row().key("transcript-notes").gap(space::X2).center_y();
    let mut any = false;
    if !s.transcript.at_bottom && s.thread().is_some_and(|v| !v.items.is_empty()) {
        any = true;
        notes = notes.child(
            theme::button(th, "jump-latest", "Jump to latest ↓", Tone::Secondary).on_press_tx(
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
            glass::card(
                th,
                row()
                    .key("toast")
                    .role("status")
                    .hit()
                    .h(size::CONTROL)
                    .px(space::X3)
                    .gap(space::X2)
                    .center_y(),
            )
            .child(parts::mark(th, theme::Status::Done))
            .child(text::line(th, toast.clone(), text::UI).color(th.ink))
            .on_press(|s: &mut State| s.transcript.toast = None),
        );
    }
    if any {
        footer = footer.child(notes);
    }
    footer.child(composer::view(s, th))
}

/// No thread open: a bar to hold the window by, and a card whose top band is a dither landscape,
/// then what to do next.
fn empty(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let shell = &s.store.shell;
    let first_project = shell
        .projects
        .iter()
        .find(|p| !p.sidebar.archived && !p.sidebar.scratch);
    let (place, fact, detail, action) = if shell.projects.is_empty() {
        (
            "Threads",
            "Start with a project",
            "Add a project folder in the sidebar, then start a thread in it. Each thread is one agent working in that folder.",
            theme::button(th, "empty-browse", "Choose folder…", Tone::Primary).on_press_tx(
                |_: &mut State, tx: &mut Tx| {
                    let options = FileDialogOptions {
                        title: "Add a project folder".into(),
                        ..FileDialogOptions::default()
                    };
                    tx.open_folder(options, |s: &mut State, picked, _| {
                        if let Ok(Some(path)) = picked {
                            s.add_project(path.to_string_lossy().into_owned());
                        }
                    });
                },
            ),
        )
    } else if !shell.threads.is_empty() {
        (
            "Threads",
            "No thread open",
            "Pick a thread in the sidebar, or press New beside a project.",
            theme::button_keys(
                th,
                "empty-open",
                "Open the first thread",
                Tone::Secondary,
                Keys::Text("⌘1"),
            )
            .on_press(|s: &mut State| s.jump_to(1)),
        )
    } else {
        let project = first_project.map(|p| p.id.clone());
        (
            "Threads",
            "No threads yet",
            "Pick a thread, or press New beside a project.",
            theme::button(th, "empty-new", "New thread", Tone::Primary).on_press(move |s: &mut State| {
                if let Some(project) = &project {
                    s.new_thread(project.clone());
                }
            }),
        )
    };
    let width = (window.0 - size::SIDEBAR - 2.0 * space::X8).min(size::MEASURE);
    let band = parts::empty_band(width, window);
    let spec = dither::Spec::field(th, 6.0)
        .intensity(0.9)
        .reveal(th, theme::motion::FIELD_REVEAL);
    let card = glass::card(
        th,
        col()
            .key("empty")
            .w_full()
            .max_w(size::MEASURE)
            .clip_rounded(theme::radius::CARD),
    )
    .child(parts::band(th, dither::id::EMPTY, spec, band))
    .child(
        col()
            .w_full()
            .padding(space::X8)
            .gap(space::X3)
            .child(parts::label(th, place, th.ink3))
            .child(text::display(th, fact).key("title").color(th.ink))
            .child(text::para(th, detail, text::READ).key("detail").color(th.ink2))
            .child(row().pt(space::X2).child(action)),
    );
    col()
        .key("empty-place")
        .grow(1.0)
        .w_full()
        .child(glass::bar(
            th,
            row().key("empty-bar").window_drag().w_full().h(size::BAR),
        ))
        .child(
            col()
                .w_full()
                .grow(1.0)
                .px(space::X8)
                .pt(space::X12)
                .items_center()
                .child(card),
        )
}

#[cfg(test)]
mod tests;
