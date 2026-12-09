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
mod keys;
pub mod layout;
mod menus;
pub mod orchestrators;
pub mod projects;
pub mod search;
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
use crate::theme::{self, Status, Theme, icon, motion, parts, radius, size, space, text};
use crate::widgets::MenuAt;
use parts::{BrandPlace, Tone};

/// Why a thread from before forks were supported has no Fork.
pub const PREDATES_FORKS: &str = "This thread started before forks were supported.";

/// Which list the sidebar shows when no search is typed.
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
    /// The add-project form is open under the Projects heading.
    pub adding_project: bool,
    // Design hill-climb
    /// How the threads are grouped. Lasts as long as the window.
    pub grouping: layout::Grouping,
    /// The time rows measure "ago" from, in ms; `None` reads the clock. Scenes and tests set it.
    pub clock: Option<i64>,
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

fn tree(s: &State, th: &Theme) -> El {
    let layout = Layout::new(&s.store.shell, &s.sidebar);
    let mut list = col().key("projects").w_full();
    // The Inbox: what waits on you or failed, across projects. Nothing at all while it's empty.
    if !layout.inbox.is_empty() {
        let none: std::rc::Rc<[ThreadId]> = std::rc::Rc::from([]);
        list = list.child(
            col()
                .key("inbox")
                .w_full()
                .child(orchestrators::heading(th, "Inbox"))
                .children(layout.inbox.iter().map(|t| threads::row_for(s, th, t, &none, 0))),
        );
    }
    list = list.children(orchestrators::section(s, th));
    let none = s.store.shell.seq.is_some() && layout.projects.is_empty();
    if s.store.shell.seq.is_some() {
        list = list.child(threads_heading(s, th));
    }
    if s.sidebar.adding_project || none {
        list = list.child(add_project(s, th));
    }
    if none {
        list = list.child(
            text::para(th, "Add a project folder to start a thread in it.", text::UI)
                .key("no-projects")
                .color(th.ink3)
                .px(space::X2)
                .pt(space::X2),
        );
    }
    for group in &layout.groups {
        list = list.child(projects::group(s, th, group));
    }
    list.child(
        col()
            .key("quiet-entries")
            .w_full()
            .mt(space::X2)
            .children(projects::fold(s, th, &layout.snoozed, layout::Fold::Snoozed))
            .children(projects::fold(s, th, &layout.settled, layout::Fold::Settled))
            .children((!none).then(|| {
                let open = s.sidebar.adding_project;
                motion::hover(
                    row()
                        .key("add-project-open")
                        .role("button")
                        .label(if open { "Close add project" } else { "Add project" })
                        .focusable(true)
                        .hit()
                        .w_full()
                        .h(size::ROW)
                        .pl(threads::INDENT)
                        .pr(space::X2)
                        .gap(space::X2)
                        .center_y()
                        .radius(radius::CONTROL),
                    th.hover,
                )
                .child(
                    rune::el()
                        .size(icon::SIZE, icon::SIZE)
                        .center()
                        .child(icon::small(if open { &icon::X } else { &icon::PLUS }, th.ink3)),
                )
                .child(text::line(th, "Add project", text::UI).color(th.ink3).grow(1.0))
                .on_press(|s: &mut State| s.sidebar.adding_project = !s.sidebar.adding_project)
            })),
    )
}

/// "Threads", quiet, with its two buttons: group by project or by time, and a new thread.
fn threads_heading(s: &State, th: &Theme) -> El {
    let by_time = s.sidebar.grouping == layout::Grouping::Time;
    row()
        .key("projects-heading")
        .w_full()
        .h(size::ROW)
        .mt(space::X3)
        .pl(space::X2)
        .pr(space::X1)
        .gap(space::X1)
        .center_y()
        .child(text::line(th, "Threads", text::UI).color(th.ink3).grow(1.0))
        .child(
            projects::icon_button(
                th,
                "group-toggle".into(),
                if by_time {
                    "Group by project"
                } else {
                    "Group by time"
                },
                icon::small(if by_time { &icon::CLOCK } else { &icon::FOLDER }, th.ink3),
            )
            .on_press(|s: &mut State| s.toggle_grouping()),
        )
        .child(
            projects::icon_button(
                th,
                "new-thread-here".into(),
                "New thread",
                icon::small(&icon::PLUS, th.ink3),
            )
            .on_press(|s: &mut State| s.new_thread_here()),
        )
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
    (&s.project_path, &s.sidebar.rename, &s.sidebar.search.query).hash(&mut h);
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
        sidebar.adding_project,
    )
        .hash(&mut h);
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

pub fn view(s: &State, th: &Theme) -> El {
    // On glass, meta text lifts so it reads over whatever shows through.
    let on_glass = s.appearance.look.glass != ftll_design::theme::wallpaper::Glass::Solid;
    let glass_th = if on_glass { th.on_glass() } else { *th };
    let th = &glass_th;
    rune::memo("sidebar", version(s, th), || {
        // Our titlebar over the left region (the traffic lights at its left, the logo centred),
        // then the rail and the list.
        col()
            .w_full()
            .h_full()
            .child(parts::titlebar(th, parts::titlebar_height(s.appearance.look)))
            .child(build(s, th).grow(1.0).shrink().min_h(0.0))
    })
}

/// A quiet row of the sidebar's navigation: an icon, words, an optional figure, a hover wash.
pub fn nav_row(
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
            .h(size::ROW)
            .px(space::X2)
            .gap(space::X2)
            .center_y()
            .radius(radius::CONTROL),
        th.hover,
    )
    .child(icon::icon(glyph, th.ink2))
    .child(text::line(th, words, text::UI).color(th.ink).grow(1.0))
    .children(figure.map(|f| text::line(th, f, text::FIGURE).color(th.ink3)))
}

fn build(s: &State, th: &Theme) -> El {
    #[cfg(test)]
    BUILDS.with(|builds| builds.set(builds.get() + 1));
    let body = if s.sidebar.search.active() {
        search::view(s, th)
    } else if s.sidebar.pane == Pane::Archived {
        archived::view(s, th)
    } else {
        tree(s, th)
    };
    let archived = archived::count(s);
    let head = col()
        .w_full()
        .child(
            nav_row(
                th,
                "new-scratch-thread",
                "New thread without a project".into(),
                &icon::SQUARE_PEN,
                "New thread",
                None,
            )
            .on_press(|s: &mut State| s.new_scratch_thread()),
        )
        .child(search::field(s, th));
    let foot = col()
        .w_full()
        .pb(space::X2)
        .children((archived > 0 && s.sidebar.pane == Pane::Threads).then(|| {
            nav_row(
                th,
                "show-archived",
                format!("Archived, {archived}"),
                &icon::ARCHIVE,
                "Archived",
                Some(archived.to_string()),
            )
            .on_press(|s: &mut State| s.show_pane(Pane::Archived))
        }))
        .child(machine(s, th));
    parts::sidebar_with(th, BrandPlace::Outside, Some(head), body, foot)
}

/// The machine this window talks to, at the foot: its pixel mark and its name. The fleet starts
/// here; with a commander, its machines list above this line.
fn machine(s: &State, th: &Theme) -> El {
    use ftll_client::Connection;
    let (status, name, note) = match &s.store.connection {
        Connection::Connected { machine } => (Status::Online, machine.to_string(), "This machine"),
        Connection::Connecting => (Status::Idle, "Connecting".to_owned(), ""),
        Connection::Disconnected { .. } => (Status::Offline, "Not connected".to_owned(), ""),
    };
    row()
        .key("sidebar-machine")
        .role("status")
        .label(format!("{name}, {}", status.name()))
        .w_full()
        .h(size::ROW + space::X1)
        .mt(space::X2)
        .px(space::X2)
        .gap(space::X2)
        .center_y()
        .child(
            el().size(icon::SIZE, icon::SIZE)
                .center()
                .child(parts::mark(th, status)),
        )
        .child(
            text::clipped(th, name, text::UI)
                .color(th.ink2)
                .grow(1.0)
                .shrink(),
        )
        .child(text::line(th, note, text::UI).color(th.ink3))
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

/// A path field, a native folder picker, and Add, under the Projects heading while it is open
/// (and always while there are no projects). The picker only names a folder; the daemon checks
/// it and owns it from there.
fn add_project(s: &State, th: &Theme) -> El {
    let path = field(th, &s.project_path, "/path/to/project")
        .key("project-path")
        .label("Project folder")
        .w_full()
        .on_edit(|s: &mut State| &mut s.project_path)
        .on_submit(|s: &mut State, _| s.add_typed_project());
    let browse = theme::button(th, "browse-project", "Choose folder…", Tone::Secondary).on_press_tx(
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
    );
    let add = theme::button(th, "add-project", "Add", Tone::Primary)
        .on_press(|s: &mut State| s.add_typed_project());
    col()
        .key("add-project-panel")
        .w_full()
        .px(space::X2)
        .pt(space::X1)
        .pb(space::X3)
        .gap(space::X2)
        .child(path)
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .child(browse)
                .child(el().grow(1.0))
                .child(add),
        )
}
