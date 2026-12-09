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
use crate::theme::{self, Theme, glass, motion, parts, radius, size, space, text};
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
    pub open_folds: HashSet<(ProjectId, Fold)>,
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
    let mut list = col().key("projects").w_full().gap(space::X1);
    if s.store.shell.seq.is_some() && layout.projects.is_empty() {
        list = list.child(
            text::para(th, "Add a project folder to start a thread in it.", text::UI)
                .key("no-projects")
                .color(th.ink2)
                .px(space::X2 + 2.0)
                .pt(space::X2),
        );
    } else if !layout.projects.is_empty() {
        list = list.child(parts::group(th, "Projects", &layout.projects.len().to_string()));
    }
    for (project, group) in &layout.projects {
        list = list.children(projects::group(s, th, Some(project), group));
    }
    list.children(projects::group(s, th, None, &layout.scratch))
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
    )
        .hash(&mut h);
    // A TextEdit hashes everything it draws, IME composition included.
    (&s.project_path, &s.sidebar.rename, &s.sidebar.search.query).hash(&mut h);
    let sidebar = &s.sidebar;
    let mut collapsed: Vec<&ProjectId> = sidebar.collapsed.iter().collect();
    collapsed.sort();
    let mut folds: Vec<String> = sidebar.open_folds.iter().map(|f| format!("{f:?}")).collect();
    folds.sort();
    (collapsed, folds, sidebar.pane as u8, &sidebar.renaming).hash(&mut h);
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
    rune::memo("sidebar", version(s, th), || build(s, th))
}

/// A quiet row in the sidebar's foot: words, an optional figure, a hover wash.
fn foot_row(th: &Theme, key: &str, label: String, words: &str, figure: Option<String>) -> El {
    motion::hover(
        row()
            .key(key)
            .role("button")
            .label(label)
            .focusable(true)
            .hit()
            .w_full()
            .h(size::ROW)
            .px(space::X2 + 2.0)
            .gap(space::X2)
            .center_y()
            .radius(radius::CONTROL),
        th.hover,
    )
    .child(text::line(th, words, text::UI).color(th.ink2).grow(1.0))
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
    let foot = col()
        .w_full()
        .pb(space::X3)
        .child(
            foot_row(
                th,
                "new-scratch-thread",
                "New thread without a project".into(),
                "New scratch thread",
                None,
            )
            .on_press(|s: &mut State| s.new_scratch_thread()),
        )
        .children((archived > 0 && s.sidebar.pane == Pane::Threads).then(|| {
            foot_row(
                th,
                "show-archived",
                format!("Archived, {archived}"),
                "Archived",
                Some(archived.to_string()),
            )
            .on_press(|s: &mut State| s.show_pane(Pane::Archived))
        }))
        .child(add_project(s, th));
    parts::sidebar_with(th, BrandPlace::Header, Some(search::field(s, th)), body, foot)
}

/// The sidebar's one-line text field: a `well` with a hairline, 30 pt.
pub fn field(th: &Theme, edit: &TextEdit, placeholder: &str) -> El {
    text_input(edit, th.text(text::UI))
        .placeholder(placeholder, th.ink3)
        .color(th.ink)
        .single_line()
        .h(size::CONTROL)
        .px(space::X2 + 2.0)
        .radius(radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line)
}

/// A path field, a native folder picker, and Add. The picker only names a folder; the daemon
/// checks it and owns it from there.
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
        .mt(space::X2)
        .pt(space::X3)
        .px(space::X2 + 2.0)
        .gap(space::X2)
        .border_sides(glass::TOP, th.line)
        .child(parts::label(th, "Add project", th.ink3))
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
