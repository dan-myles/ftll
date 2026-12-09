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
mod projects;
pub mod search;
pub mod threads;
mod toasts;

#[cfg(test)]
mod tests;

use std::collections::HashSet;

use ftll_protocol::{ProjectId, RequestId, ThreadId};
use rune::tok::{radius, type_};
use rune::{El, FileDialogOptions, KeyEvent, ScrollSpec, TextEdit, Tx, col, row, text, text_input};

pub use actions::UNDO_LIMIT;
pub use layout::{Fold, Layout};
pub use search::Search;
pub use threads::{Dragging, Glance};
pub use toasts::{PendingUndo, TOAST_SECONDS, Toast};

use crate::app::State;
use crate::theme::{self, Palette, Tone};
use crate::widgets::MenuAt;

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
pub fn overlays(s: &State, p: &Palette) -> Vec<El> {
    [menus::view(s, p), menus::confirm(s, p), toasts::view(s, p)]
        .into_iter()
        .flatten()
        .collect()
}

fn tree(s: &State, p: &Palette) -> El {
    let layout = Layout::new(&s.store.shell, &s.sidebar);
    let mut list = col().key("projects").w_full().gap(10.0);
    if s.store.shell.seq.is_some() && layout.projects.is_empty() {
        list = list.child(
            text("Add a project folder to start a thread in it.")
                .key("no-projects")
                .font(type_::BODY)
                .color(p.muted)
                .wrap(),
        );
    }
    for (project, group) in &layout.projects {
        list = list.children(projects::group(s, p, Some(project), group));
    }
    list.children(projects::group(s, p, None, &layout.scratch))
}

/// What the sidebar draws from, hashed. Transcript and composer changes don't touch it, so a
/// streaming reply doesn't rebuild the sidebar.
fn version(s: &State, p: &Palette) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let shell = &s.store.shell;
    (
        shell.seq,
        shell.projects.len(),
        shell.threads.len(),
        &s.selected,
        p.dark,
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

pub fn view(s: &State, p: &Palette) -> El {
    rune::memo("sidebar", version(s, p), || build(s, p))
}

fn build(s: &State, p: &Palette) -> El {
    #[cfg(test)]
    BUILDS.with(|builds| builds.set(builds.get() + 1));
    let body = if s.sidebar.search.active() {
        search::view(s, p)
    } else if s.sidebar.pane == Pane::Archived {
        archived::view(s, p)
    } else {
        tree(s, p)
    };
    let archived = archived::count(s);
    let footer = row()
        .w_full()
        .px(12.0)
        .pt(8.0)
        .gap(6.0)
        .child(
            row()
                .key("new-scratch-thread")
                .role("button")
                .label("New thread without a project")
                .focusable(true)
                .h(24.0)
                .px(6.0)
                .center_y()
                .radius(radius::SM)
                .hover_fill(p.hover)
                .on_press(|s: &mut State| s.new_scratch_thread())
                .child(text("New scratch thread").font(type_::LABEL).color(p.muted)),
        )
        .child(row().grow(1.0))
        .children((archived > 0 && s.sidebar.pane == Pane::Threads).then(|| {
            row()
                .key("show-archived")
                .role("button")
                .label(format!("Archived, {archived}"))
                .focusable(true)
                .h(24.0)
                .px(6.0)
                .center_y()
                .radius(radius::SM)
                .hover_fill(p.hover)
                .on_press(|s: &mut State| s.show_pane(Pane::Archived))
                .child(
                    text(format!("Archived ({archived})"))
                        .font(type_::LABEL)
                        .color(p.muted),
                )
        }));
    col()
        .key("sidebar")
        .w(theme::SIDEBAR_WIDTH)
        .h_full()
        .fill(p.sidebar)
        .border(1.0, p.border)
        .child(
            col()
                .w_full()
                .pt(40.0)
                .px(12.0)
                .pb(8.0)
                .child(search::field(s, p)),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .w_full()
                .px(8.0)
                .pb(12.0)
                .gap(10.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(body),
        )
        .child(footer)
        .child(add_project(s, p))
}

/// A path field, a native folder picker, and Add. The picker only names a folder; the daemon
/// checks it and owns it from there.
fn add_project(s: &State, p: &Palette) -> El {
    let field = text_input(&s.project_path, type_::BODY)
        .key("project-path")
        .label("Project folder")
        .placeholder("/path/to/project", p.muted)
        .color(p.text)
        .single_line()
        .w_full()
        .h(30.0)
        .px(8.0)
        .py(6.0)
        .radius(radius::SM)
        .fill(p.card)
        .on_edit(|s: &mut State| &mut s.project_path)
        .on_submit(|s: &mut State, _| s.add_typed_project());
    let browse = theme::button(p, "browse-project", "Choose folder…", Tone::Plain).on_press_tx(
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
    let add =
        theme::button(p, "add-project", "Add", Tone::Primary).on_press(|s: &mut State| s.add_typed_project());
    col()
        .key("add-project-panel")
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .border(1.0, p.border)
        .child(text("Add project").font(type_::SECTION).color(p.muted))
        .child(field)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(browse)
                .child(row().grow(1.0))
                .child(add),
        )
}
