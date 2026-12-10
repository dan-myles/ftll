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
use crate::theme::parts::{Keys, Tone};
use crate::theme::{self, Theme, dither, glass, icon, parts, size, space, text};
use timeline::Row;

/// A row's height before it is measured.
const ESTIMATED_ROW: f32 = 64.0;
/// How far a subagent's work sits in from the card above it.
const NEST_INDENT: f32 = space::X5;
/// Below this main column width the bar shows the workspace control compact.
const BAR_FULL: f32 = 1040.0;

/// Whether the thread's title row sits in the L frame's top bar rather than atop the thread. With
/// the sidebar closed the bar holds the tabs, so the row comes back down, without its title.
pub fn header_in_bar(s: &State) -> bool {
    use ftll_design::window::{Frame, TitlePlace};
    let look = s.appearance.look;
    look.frame == Frame::L && look.title == TitlePlace::Bar && !s.sidebar.closed
}

pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> El {
    if s.selected.is_none() {
        return empty(s, th, window);
    }
    let header = (!header_in_bar(s)).then(|| header(s, th, window, false));
    let mut thread = col()
        .key("thread")
        .grow(1.0)
        .shrink()
        .w_full()
        .on_key(|s: &mut State, key: &KeyEvent, tx: &mut Tx| on_key(s, key, tx))
        .children(header);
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

/// The open thread's title row: the title (unless the open tab already names it), its project,
/// git, its state, and the bar's icon buttons. `bare` draws it without its own ground and
/// hairline, for the L frame's top bar.
pub fn header(s: &State, th: &Theme, window: (f32, f32), bare: bool) -> El {
    let Some(id) = &s.selected else {
        return el();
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
    // git: an open right panel takes from the bar's room.
    let wide = window.0 - s.side_width() - s.git_panel_width(window) >= BAR_FULL;
    let label = s.state_label();
    let bar_of = Bar {
        title: if s.sidebar.closed { String::new() } else { title },
        project,
        label,
        step: s.appearance.decode.step(),
        mode: s.transcript.timeline.mode(),
        panel: s.git.open,
        theme: theme::key(th),
        // git
        git: s.git_bar().map(|mut g| {
            g.compact = !wide;
            g
        }),
        // Approvals
        waiting: crate::approvals::waiting_label(s),
        // Git actions
        actions: s.actions_bar().map(|mut a| {
            a.compact = !wide;
            a
        }),
        bare,
    };
    // The bar changes only with what it shows, so typing and streaming don't rebuild it.
    memo("thread-header", hash(&bar_of), || bar(th, bar_of))
}

/// The app's poll: redraws for finished image decodes.
pub fn poll(s: &mut State, _: f64, _: &mut Tx) -> bool {
    s.transcript.images.poll()
}

/// mod+F finds in the thread; Escape closes the find bar or the zoomed image.
pub fn on_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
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

    /// Opens the tool filter's menu under its button in the bar.
    pub fn open_tools_menu(&mut self) {
        self.sidebar.menu = Some(crate::sidebar::MenuState::new(
            crate::sidebar::Target::Tools,
            crate::widgets::MenuAt::Below("tool-visibility".into()),
        ));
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
    label: Option<(theme::Status, &'static str)>,
    step: u32,
    mode: ToolVisibility,
    /// Whether the right panel is open.
    panel: bool,
    theme: (bool, bool, bool, u32, theme::Texture, bool),
    // git
    git: Option<crate::git::workspace::BarInfo>,
    /// Approvals: what waits on the user, while the agent works on.
    waiting: Option<String>,
    // Git actions
    actions: Option<crate::git::actions_view::ActionsInfo>,
    /// Drawn in the L frame's top bar: no ground, no hairline.
    bare: bool,
}

/// The thread's bar: the title, its project, its state when it has one, and icon buttons for
/// the tool filter and Find. A drag region, a hairline below.
fn bar(th: &Theme, b: Bar) -> El {
    let natural = rune::text::measure(&b.title, &[], th.text(text::UI_STRONG), None).0;
    let has_title = !b.title.is_empty();
    let filtered = b.mode != ToolVisibility::All;
    let row_el = row()
        .key("thread-header")
        .window_drag()
        .w_full()
        .h(size::BAR)
        .pl(space::X5)
        .pr(space::X3)
        .gap(space::X2)
        .center_y();
    if b.bare { row_el } else { glass::bar(th, row_el) }
        // With the sidebar closed the open tab names the thread, so the bar doesn't repeat it.
        .children(has_title.then(|| {
            text::clipped(th, b.title, text::UI_STRONG)
                .key("thread-title")
                .color(th.ink)
                .shrink()
                .min_w(natural.min(parts::TITLE_MIN * th.text_scale))
        }))
        .children(b.project.map(|name| {
            row()
                .key("thread-project")
                .ml(if has_title { space::X2 } else { 0.0 })
                .gap(space::X1 + 2.0)
                .center_y()
                .child(icon::small(&icon::FOLDER, th.ink3))
                .child(text::line(th, name, text::UI).color(th.ink3))
        }))
        // git: where the thread works and its branch. The composer hosts these once it has a toolbar.
        .children(
            b.git
                .as_ref()
                .map(|g| crate::git::workspace::control(th, g).ml(space::X2)),
        )
        .children(b.label.map(|(status, label)| {
            row()
                .key("state")
                .ml(space::X3)
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, status))
                .child(text::line(th, label, text::UI).color(match status {
                    theme::Status::Waiting => th.signal,
                    _ => th.ink2,
                }))
        }))
        // Approvals: what waits on the user, unless the state already says it waits.
        .children(
            b.waiting
                .filter(|_| !matches!(b.label, Some((theme::Status::Waiting, _))))
                .map(|label| {
                    row()
                        .key("needs-attention")
                        .ml(space::X3)
                        .gap(space::X2)
                        .center_y()
                        .child(parts::mark(th, theme::Status::Waiting))
                        .child(text::line(th, label, text::UI).color(th.signal))
                }),
        )
        .child(el().grow(1.0))
        // Git actions: the pull request, the quick action and its menu.
        .children(
            b.actions
                .as_ref()
                .map(|a| crate::git::actions_view::control(th, a).mr(space::X2)),
        )
        .child(
            parts::icon_button(th, &icon::LIST_FILTER, "Tool calls")
                .key("tool-visibility")
                .children(filtered.then(|| {
                    // A filter is on: one ink pixel pair in the corner says so.
                    el().absolute(size::ICON_BUTTON - 7.0, 5.0)
                        .size(size::PIXEL * 1.5, size::PIXEL * 1.5)
                        .fill(th.ink)
                }))
                .on_press(|s: &mut State| s.open_tools_menu()),
        )
        .child(
            parts::icon_button(th, &icon::SEARCH, "Find in thread, ⌘F")
                .key("find-open")
                .on_press(|s: &mut State| s.open_find()),
        )
        .child({
            let button = parts::icon_button(th, &icon::PANEL_RIGHT, "Toggle the panel, ⌘D")
                .key("panel-toggle")
                .on_press(|s: &mut State| {
                    let tab = s.git.tab;
                    s.toggle_panel(tab);
                });
            if b.panel { glass::lit(th, button) } else { button }
        })
}

fn hash(v: &impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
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
        // Composer: a thread that couldn't be loaded says why, and can be asked for again.
        let unavailable = s.selected.as_ref().and_then(|t| s.store.unavailable.get(t));
        let Some(reason) = unavailable else {
            return scroller.child(col().key("transcript-empty").w_full().max_w(size::MEASURE).child(
                parts::running(th, dither::id::HOST, s.appearance.pacer.tick(), "Loading"),
            ));
        };
        return scroller.child(
            col()
                .key("transcript-status")
                .w_full()
                .max_w(size::MEASURE)
                .gap(space::X3)
                .child(
                    text::para(
                        th,
                        format!("This thread couldn't be loaded: {reason}."),
                        text::READ,
                    )
                    .color(th.ink2),
                )
                .child(
                    theme::button(th, "retry-load", "Try again", Tone::Secondary)
                        .on_press(|s: &mut State| s.retry_load()),
                ),
        );
    };
    if view.items.is_empty() {
        return scroller.child(placeholder(
            "Nothing here yet",
            "Send a message to start. The agent works in this project's folder on this machine.",
        ));
    }
    let timeline = &s.transcript.timeline;
    let theme = *th;
    // The virtual rows are the scroll's last child, as a growth stack must be: the live strip
    // rides in the last row instead of after them.
    scroller.child(
        col()
            .key("transcript-items")
            .w_full()
            .max_w(size::MEASURE)
            .pb(if s.live() { 0.0 } else { space::X4 })
            .growth(GrowthSpec::default())
            .virtual_rows(
                timeline.rows.len(),
                ESTIMATED_ROW,
                |s: &State, i| s.transcript.timeline.keys[i].as_str().into(),
                move |s: &State, i| {
                    let row = row_view(s, &theme, i);
                    let last = s.transcript.timeline.rows.len().checked_sub(1) == Some(i);
                    match live(s, &theme).filter(|_| last) {
                        Some(strip) => col().w_full().child(row).child(strip),
                        None => row,
                    }
                },
            )
            .virtual_rows_version(timeline.version)
            .virtual_rows_append_only(),
    )
}

/// Under the last row while the thread works: the bar already says it is working, so the strip
/// names only what it adds, that words are arriving. Built every frame it animates; the row
/// above it stays memoised.
fn live(s: &State, th: &Theme) -> Option<El> {
    if !s.live() {
        return None;
    }
    let writing = s
        .thread()?
        .items
        .last()
        .is_some_and(|i| matches!(i.body, TurnItemBody::AssistantMessage { streaming: true, .. }));
    Some(
        row()
            .key("live")
            .w_full()
            .pt(space::X4)
            .h(size::TOOL_LINE + space::X4)
            .center_y()
            .child(if writing {
                parts::running(th, dither::id::HOST, s.appearance.pacer.tick(), "Writing")
            } else {
                parts::thinking(th, dither::id::HOST, s.appearance.pacer.tick(), th.ink2)
            }),
    )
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
    // Approvals: a card also draws drafts, highlights and whether it is the one keys answer.
    let card = match *row_ {
        Row::Item { index, .. } => crate::approvals::row_revision(s, &view.items[index]),
        _ => (0, 0),
    };
    // The space between rows sits on top of the lower one, never under the upper one: a row's
    // box ends where its content does, so a row whose words are all above the view is above it,
    // and growing there moves nothing the reader sees (S2-BACKLOG, scroll anchoring).
    let lead = if i == 0 { 0.0 } else { gap_after(s, view, i - 1) };
    // Composer: what a sent message's footer shows (previews, delivery, Edit from here).
    let footer = match *row_ {
        Row::Item { index, .. } => crate::composer::footer_revision(&view.items[index], s, view),
        _ => 0,
    };
    let version = (
        timeline.row_revision(view, row_),
        lead.to_bits(),
        card,
        s.transcript.epoch,
        theme::key(th),
        s.transcript.images.ready(shows),
        footer,
    );
    memo(key.clone(), version, || {
        s.transcript.row_builds.set(s.transcript.row_builds.get() + 1);
        let (content, depth) = match *row_ {
            Row::Item { index, depth } => (items::view(s, th, view, index), depth),
            Row::Tool { index, depth, .. } => (tools::call(s, th, &view.items[index]), depth),
            Row::Fold { first, hidden, depth } => (tools::fold(th, &view.items[first].id, hidden), depth),
            Row::TurnEnd(run) => (items::turn_end(s, th, view, &view.runs[run]), 0),
            Row::TurnHead { run, open } => (items::turn_head(th, &view.runs[run], open), 0),
            Row::Changes(run) => (diff::changes(s, th, view, &view.runs[run]), 0),
        };
        match depth {
            0 => col().w_full().pt(lead).child(content),
            // A subagent's work hangs under its card on a hairline, one step in per level.
            depth => col().w_full().pl(space::X4).child(
                col()
                    .w_full()
                    .pl(space::X4 + f32::from(depth - 1) * NEST_INDENT)
                    .pt(lead)
                    .border_sides(glass::LEFT, th.line)
                    .child(content),
            ),
        }
    })
}

/// The space under row `i`: none inside a run of tool lines, a little under an open subagent
/// card (its work hangs right under it), the row gap otherwise.
fn gap_after(s: &State, view: &ftll_client::ThreadView, i: usize) -> f32 {
    let rows = &s.transcript.timeline.rows;
    // Answered requests are one line each, a run of them as close as tool lines.
    let settled = |at: usize| {
        matches!(rows.get(at), Some(&Row::Item { index, .. })
        if view.items[index].status != ftll_protocol::ItemStatus::Running
            && matches!(
                view.items[index].body,
                TurnItemBody::ApprovalRequest { .. } | TurnItemBody::UserInputRequest { .. }
            ))
    };
    if settled(i) && settled(i + 1) {
        return space::X1;
    }
    match rows.get(i) {
        Some(Row::Tool { last: false, .. } | Row::Fold { .. }) => 0.0,
        Some(&Row::Item { index, depth: 0 })
            if matches!(
                view.items[index].body,
                ftll_protocol::TurnItemBody::Subagent { .. }
            ) && s
                .transcript
                .is_expanded(&timeline::card_key(&view.items[index].id)) =>
        {
            space::X2
        }
        _ => space::X4,
    }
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
    // Fleet UI: the thread's machine is offline.
    footer
        .children(crate::machines::thread::strip(s, th))
        .child(composer::view(s, th))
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
    let width = (window.0 - s.side_width() - 2.0 * space::X8).min(size::MEASURE);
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
