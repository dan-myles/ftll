//! The sidebar: projects and their threads with status at a glance, search, the archived list,
//! and every thread action (rename, pin, settle, snooze, archive, delete, fork, reorder).
//!
//! - [`layout`]: what's listed, in what order. Pure, so drawing and keys agree.
//! - [`projects`], [`threads`]: project groups and thread rows.
//! - [`search`], [`archived`]: the other two panes.
//! - [`menus`], [`toasts`]: context menus, the delete confirmation and the undo toast.
//! - [`actions`], [`keys`]: what the user can do, and the shortcuts for it.

mod actions;
mod archived;
pub mod inbox;
mod keys;
pub mod layout;
mod menus;
pub mod orchestrators;
pub mod projects;
pub mod rail;
pub mod search;
pub mod tabs;
pub mod threads;
mod toasts;

#[cfg(test)]
mod tests;

use std::collections::HashSet;

use ftll_protocol::{ProjectId, RequestId, ThreadId};
use rune::{El, FileDialogOptions, KeyEvent, TextEdit, Tx, col, el, row, text_input};

pub use actions::UNDO_LIMIT;
pub use layout::{Fold, Layout};
pub use search::Search;
pub use threads::{Dragging, Glance};
pub use toasts::{PendingUndo, TOAST_SECONDS, Toast};

use crate::app::State;
use crate::theme::{self, Theme, icon, motion, parts, radius, size, space, text};
use crate::widgets::MenuAt;
use parts::BrandPlace;

/// Why a thread from before forks were supported has no Fork.
pub const PREDATES_FORKS: &str = "This thread started before forks were supported.";

/// What the sidebar's list shows: the rail's destinations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum View {
    /// Everything waiting on you, across projects and swarms.
    Inbox,
    /// Swarms, then the threads by project.
    #[default]
    Threads,
    /// The search field and its results.
    Search,
}

/// Which list the Threads view shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pane {
    #[default]
    Threads,
    Archived,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Thread(ThreadId),
    Project(ProjectId),
    /// The thread bar's tool filter. Its menu shares this one menu layer and its glass.
    Tools,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuPage {
    #[default]
    Main,
    Snooze,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MenuState {
    pub target: Target,
    pub at: MenuAt,
    pub page: MenuPage,
}

impl MenuState {
    pub fn new(target: Target, at: MenuAt) -> Self {
        Self {
            target,
            at,
            page: MenuPage::Main,
        }
    }
}

/// What the sidebar remembers beyond the daemon's state. Collapsed projects and open folds last
/// as long as the window.
#[derive(Debug, Default)]
pub struct Sidebar {
    pub pane: Pane,
    pub collapsed: HashSet<ProjectId>,
    pub open_folds: HashSet<Fold>,
    pub search: Search,
    pub menu: Option<MenuState>,
    pub renaming: Option<ThreadId>,
    pub rename: TextEdit,
    pub confirm_delete: Option<ThreadId>,
    pub toast: Option<Toast>,
    /// Undos by the change they reverse: the toast's, and any the user asked for whose change
    /// hasn't replied yet.
    pub undos: std::collections::HashMap<RequestId, PendingUndo>,
    pub drag: Option<Dragging>,
    /// A fork or scratch thread to open when the daemon replies with it.
    pub open_on_reply: Option<RequestId>,
    /// The read last sent: the open thread and how many finished runs it covered.
    pub reading: Option<(ThreadId, u64)>,
    /// The open thread the user marked unread; it stays unread until they open it again.
    pub unread_intent: Option<ThreadId>,
    // Design hill-climb
    /// How the threads are grouped. Lasts as long as the window.
    pub grouping: layout::Grouping,
    /// The time rows measure "ago" from, in ms; `None` reads the clock. Scenes and tests set it.
    pub clock: Option<i64>,
    /// The rail's destination.
    pub view: View,
    /// The sidebar is closed: the open threads show as tabs across the titlebar.
    pub closed: bool,
    /// The threads open in this window, in the order they were opened: the titlebar's tabs while
    /// the sidebar is closed.
    pub tabs: Vec<ThreadId>,
}

impl Sidebar {
    /// Now, in ms since the epoch: the scene's clock, or the system's.
    pub fn now(&self) -> i64 {
        self.clock.unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        })
    }
}

impl State {
    /// How much of the window's width the sidebar takes: its frame, or nothing while closed.
    pub fn side_width(&self) -> f32 {
        if self.sidebar.closed {
            0.0
        } else {
            parts::side_width(self.appearance.look, INNER)
        }
    }
}

/// The sidebar's share of the app's poll: search queries, the toast's clock, and keeping the open
/// thread read. True when the state changed.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let searched = search::poll(s);
    let toasted = toasts::poll(s, now, tx);
    s.keep_read();
    searched || toasted
}

pub fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    keys::on_key(s, key, tx)
}

/// The sidebar's floating layers: its menu, the delete question and the undo toast.
pub fn overlays(s: &State, th: &Theme) -> Vec<El> {
    [menus::view(s, th), menus::confirm(s, th), toasts::view(s, th)]
        .into_iter()
        .flatten()
        .collect()
}

/// The Threads view: the swarms, then the threads by project (or by time).
fn tree(s: &State, th: &Theme, layout: &Layout) -> El {
    let mut list = col().key("projects").w_full();
    list = list.children(orchestrators::section(s, th));
    let none = s.store.shell.seq.is_some() && layout.projects.is_empty();
    if s.store.shell.seq.is_some() {
        list = list.child(threads_heading(s, th));
    }
    if none {
        list = list.child(
            text::para(th, "Press + to add a project folder.", text::UI)
                .key("no-projects")
                .color(th.ink3)
                .px(space::X2)
                .pt(space::X1),
        );
    }
    for group in &layout.groups {
        list = list.child(projects::group(s, th, group));
    }
    list
}

/// The foot of the Threads view, at the very bottom of the sidebar across every project: the
/// snoozed and settled folds and the archive, quiet. An open fold's threads list above its
/// heading's neighbours, scrolling past a few.
fn quiet_entries(s: &State, th: &Theme, layout: &Layout) -> El {
    let archived = archived::count(s);
    let any = !layout.snoozed.is_empty() || !layout.settled.is_empty() || archived > 0;
    col()
        .key("quiet-entries")
        .w_full()
        // A hairline where the list passes under the pinned foot.
        .children(any.then(|| el().w_full().h(1.0).mb(space::X1).fill(th.line)))
        .children(projects::fold(s, th, &layout.snoozed, layout::Fold::Snoozed))
        .children(projects::fold(s, th, &layout.settled, layout::Fold::Settled))
        .children((archived > 0).then(|| {
            quiet_row(
                th,
                "show-archived",
                format!("Archived, {archived}"),
                &icon::ARCHIVE,
                "Archived",
                Some(archived.to_string()),
            )
            .on_press(|s: &mut State| s.show_pane(Pane::Archived))
        }))
}

/// A quiet entry at the end of the list, on the threads' rhythm: an icon in the icon column,
/// words and a count, all muted.
fn quiet_row(
    th: &Theme,
    key: &str,
    label: String,
    glyph: &'static rune::Icon,
    words: &str,
    figure: Option<String>,
) -> El {
    motion::hover(
        row()
            .key(key)
            .role("button")
            .label(label)
            .focusable(true)
            .hit()
            .w_full()
            .h(size::THREAD)
            .pl(threads::INDENT)
            .pr(space::X2)
            .gap(space::X2)
            .center_y()
            .radius(radius::CONTROL),
        th.hover,
    )
    .child(
        el().size(icon::SIZE, icon::SIZE)
            .center()
            .child(icon::small(glyph, th.ink3)),
    )
    .child(text::line(th, words, text::UI).color(th.ink3).grow(1.0))
    .children(figure.map(|f| text::line(th, f, text::FIGURE).color(th.ink3)))
}

/// "Threads", quiet, with its buttons: group the other way, and a + that adds a project folder
/// through the folder chooser (by project, where the projects head the groups below) or starts a
/// thread (by time).
fn threads_heading(s: &State, th: &Theme) -> El {
    let by_time = s.sidebar.grouping == layout::Grouping::Time;
    let plus = if by_time {
        projects::icon_button(
            th,
            "new-thread-here".into(),
            "New thread",
            icon::small(&icon::PLUS, th.ink3),
        )
        .on_press(|s: &mut State| s.new_thread_here())
    } else {
        projects::icon_button(
            th,
            "add-project".into(),
            "Add project",
            icon::small(&icon::PLUS, th.ink3),
        )
        .on_press_tx(|_: &mut State, tx: &mut Tx| choose_project(tx))
    };
    row()
        .key("projects-heading")
        .w_full()
        .h(size::ROW)
        .mt(space::X3)
        .pl(space::X2)
        .pr(space::X1)
        .gap(space::X1)
        .center_y()
        .child(
            text::line(th, "Threads", text::UI_STRONG)
                .color(th.ink2)
                .grow(1.0),
        )
        .child(
            projects::icon_button(
                th,
                "group-toggle".into(),
                if by_time {
                    "Group by project"
                } else {
                    "Group by time"
                },
                icon::small(if by_time { &icon::FOLDER } else { &icon::CLOCK }, th.ink3),
            )
            .on_press(|s: &mut State| s.toggle_grouping()),
        )
        .child(plus)
}

/// Opens the folder chooser; the folder picked becomes a project. The chooser only names a
/// folder: the daemon checks it and owns it from there.
pub fn choose_project(tx: &mut Tx) {
    let options = FileDialogOptions {
        title: "Add a project folder".into(),
        ..FileDialogOptions::default()
    };
    tx.open_folder(options, |s: &mut State, picked, _| {
        if let Ok(Some(path)) = picked {
            s.add_project(path.to_string_lossy().into_owned());
        }
    });
}

/// What the sidebar draws from, hashed. Transcript and composer changes don't touch it, so a
/// streaming reply doesn't rebuild the sidebar.
fn version(s: &State, th: &Theme) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let shell = &s.store.shell;
    (
        shell.seq,
        shell.projects.len(),
        shell.threads.len(),
        &s.selected,
        theme::key(th),
        format!("{:?}", s.store.connection),
    )
        .hash(&mut h);
    // A TextEdit hashes everything it draws, IME composition included.
    (&s.sidebar.rename, &s.sidebar.search.query).hash(&mut h);
    let sidebar = &s.sidebar;
    let mut collapsed: Vec<&ProjectId> = sidebar.collapsed.iter().collect();
    collapsed.sort();
    let mut folds: Vec<String> = sidebar.open_folds.iter().map(|f| format!("{f:?}")).collect();
    folds.sort();
    (
        collapsed,
        folds,
        sidebar.pane as u8,
        &sidebar.renaming,
        sidebar.grouping,
        sidebar.view,
        sidebar.clock,
        s.orchestrators.len(),
    )
        .hash(&mut h);
    for o in &s.orchestrators {
        o.hash(&mut h);
    }
    let search = &sidebar.search;
    (&search.answered, search.cursor, search.pending.is_some()).hash(&mut h);
    for hit in &search.hits {
        (&hit.thread, &hit.title, &hit.snippet).hash(&mut h);
    }
    format!("{:?}", sidebar.drag).hash(&mut h);
    h.finish()
}

#[cfg(test)]
thread_local! {
    /// How many times the sidebar was built, for tests that check it isn't rebuilt needlessly.
    pub static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Where the sidebar's toggle sits in the window, from its left edge: past the traffic lights,
/// in the same place whether the sidebar is open or closed, so it never moves under the pointer.
pub const TOGGLE_X: f32 = 86.0;

/// How wide the sidebar is inside its frame: the rail and the list.
pub const INNER: f32 = size::RAIL + size::SIDEBAR;

/// The button that opens and closes the sidebar (⌘B).
pub fn toggle(th: &Theme, closed: bool) -> El {
    parts::icon_button(
        th,
        &icon::PANEL_LEFT,
        if closed { "Show sidebar" } else { "Hide sidebar" },
    )
    .key("sidebar-toggle")
    .on_press(|s: &mut State| s.toggle_sidebar())
}

/// Whether something shows through the sidebar: glass, or the backdrop.
pub fn see_through(look: ftll_design::window::WindowLook) -> bool {
    look.glass != ftll_design::theme::wallpaper::Glass::Solid || look.backdrop.is_some()
}

/// The sidebar, or nothing while it is closed.
pub fn view(s: &State, th: &Theme) -> Option<El> {
    if s.sidebar.closed {
        return None;
    }
    // On glass or the backdrop, meta text lifts so it reads over whatever shows through.
    let glass_th = if see_through(s.appearance.look) {
        th.on_glass()
    } else {
        *th
    };
    let th = &glass_th;
    Some(rune::memo("sidebar", version(s, th), || {
        let layout = Layout::new(&s.store.shell, &s.sidebar);
        let look = s.appearance.look;
        let bar = parts::titlebar_height(look);
        // The frame's gutter: the panel's left edge in the window.
        let gutter = parts::side_width(look, 0.0) / 2.0;
        // Our titlebar over the sidebar (the traffic lights at its left, the toggle past them,
        // the logo centred over the list), then the rail and the list.
        // The logo centres over the list, not the rail, so it keeps clear of the toggle (a pin
        // measures from the border box, so the rail's padding doesn't move it).
        let title = parts::titlebar(th, bar)
            .pl(size::RAIL)
            .child(toggle(th, false).pin(
                Some(TOGGLE_X - gutter),
                Some((bar - size::ICON_BUTTON) / 2.0),
                None,
                None,
            ));
        col().w_full().h_full().child(title).child(
            row()
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .child(rail::view(s, th, &layout))
                .child(build(s, th, &layout).grow(1.0).shrink().w(0.0).h_full()),
        )
    }))
}

fn build(s: &State, th: &Theme, layout: &Layout) -> El {
    #[cfg(test)]
    BUILDS.with(|builds| builds.set(builds.get() + 1));
    let (head, body) = match s.sidebar.view {
        View::Search => (
            Some(search::field(s, th)),
            if s.sidebar.search.active() {
                search::view(s, th)
            } else {
                text::para(th, "Search thread titles and what was said in them.", text::UI)
                    .key("search-hint")
                    .color(th.ink3)
                    .px(space::X2)
                    .pt(space::X1)
            },
        ),
        View::Inbox => (None, inbox::view(s, th, layout)),
        View::Threads if s.sidebar.pane == Pane::Archived => (None, archived::view(s, th)),
        View::Threads => (None, tree(s, th, layout)),
    };
    let foot = match s.sidebar.view {
        View::Threads if s.sidebar.pane == Pane::Threads => quiet_entries(s, th, layout),
        _ => el(),
    };
    parts::sidebar_with(th, BrandPlace::Outside, head, body, foot.pb(space::X2))
}

/// The sidebar's one-line text field: a `well` with a hairline, 30 pt.
pub fn field(th: &Theme, edit: &TextEdit, placeholder: &str) -> El {
    text_input(edit, th.text(text::UI))
        .placeholder(placeholder, th.ink3)
        .color(th.ink)
        .single_line()
        .h(size::CONTROL)
        .px(space::X2)
        .radius(radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line)
}
