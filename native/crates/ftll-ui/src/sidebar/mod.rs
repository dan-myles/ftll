//! The sidebar: projects and their threads with status at a glance, search, the archived list,
//! and every thread action (rename, pin, settle, snooze, archive, delete, fork, reorder).
//!
//! - [`layout`]: what's listed, in what order. Pure, so drawing and keys agree.
//! - [`projects`], [`threads`]: project groups and thread rows.
//! - [`search`], [`archived`]: the other two panes.
//! - [`menus`], [`toasts`]: context menus, the delete confirmation and the undo toast.
//! - [`actions`]: what the user can do. Its keys are `crate::keys`'.

use crate::i18n::Translate;
mod actions;
mod archived;
pub(crate) use archived::archive_date;
mod filter;
pub mod layout;
pub mod list;
mod menus;
pub mod orchestrators;
pub mod projects;
pub mod rail;
pub mod search;
pub mod tabs;
pub mod threads;
mod toasts;

#[cfg(test)]
// Motion (A1): its big shell is the home's fixture too.
pub(crate) mod tests;

use std::collections::HashSet;

use ftll_protocol::{ProjectId, RequestId, ThreadId};
use rune::{El, TextEdit, Tx, col, el, row, text_input};

pub use actions::UNDO_LIMIT;
pub use layout::{Fold, Layout};
pub use search::Search;
pub use threads::{Dragging, Glance};
pub use toasts::{PendingUndo, TOAST_SECONDS, Toast};

use crate::app::State;
use crate::copy;
use crate::theme::{self, Theme, icon, motion, parts, radius, size, space, text};
use crate::widgets::MenuAt;
use ftll_design::theme::brand;
use parts::BrandPlace;

/// Why a thread from before forks were supported has no Fork.
pub const PREDATES_FORKS: &str = "This conversation predates saved agent sessions.";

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
    Filter,
    Archived,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Thread(ThreadId),
    Project(ProjectId),
    /// The thread bar's tool filter. Its menu shares this one menu layer and its glass.
    Tools,
    // Thread groups (N1)
    /// A named group's header.
    Group(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MenuPage {
    #[default]
    Main,
    Snooze,
    // Organize (N1)
    Copy,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MenuState {
    pub target: Target,
    pub at: MenuAt,
    pub page: MenuPage,
    editors: Option<menus::Editors>,
}

impl MenuState {
    pub fn new(target: Target, at: MenuAt) -> Self {
        Self {
            target,
            at,
            page: MenuPage::Main,
            editors: None,
        }
    }
}

/// What the sidebar remembers beyond the daemon's state. Collapsed projects and open folds last
/// as long as the window.
#[derive(Debug, Default)]
pub struct Sidebar {
    pub pane: Pane,
    pub archive_query: TextEdit,
    pub(crate) filter: TextEdit,
    filter_cursor: Option<(String, ThreadId)>,
    pub collapsed: HashSet<ProjectId>,
    pub open_folds: HashSet<Fold>,
    pub search: Search,
    /// Failed runs known to have stopped on a provider limit, by finished count.
    pub(crate) limited: std::collections::HashMap<ThreadId, u64>,
    pub(crate) limit_revision: u64,
    pub menu: Option<MenuState>,
    copy_watch: Option<ThreadId>,
    pub renaming: Option<ThreadId>,
    pub(crate) regenerating: Option<(RequestId, ThreadId)>,
    pub(crate) title_error: Option<(ThreadId, String)>,
    pub rename: TextEdit,
    pub confirm_delete: Option<ThreadId>,
    pub toast: Option<Toast>,
    /// Undos by the change they reverse: the toast's, and any the user asked for whose change
    /// hasn't replied yet.
    pub undos: std::collections::HashMap<RequestId, PendingUndo>,
    restoring: Option<(RequestId, PendingUndo)>,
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
    /// Working section (N1): running threads gather at the top. A device setting.
    pub working: bool,
    /// The time rows measure "ago" from, in ms; `None` reads the clock. Scenes and tests set it.
    pub clock: Option<i64>,
    /// The rail's destination.
    pub view: View,
    /// The sidebar is closed: the open threads show as tabs across the titlebar.
    pub closed: bool,
    /// A narrow window starts with just the rail. Opening the list here
    /// leaves the user's wide-window preference alone.
    compact: std::cell::Cell<Option<bool>>,
    /// The threads open in this window, in the order they were opened: the titlebar's tabs while
    /// the sidebar is closed.
    pub tabs: Vec<ThreadId>,
    /// The Settings sheet is open.
    pub settings: bool,
    /// The threads opened before the open one, newest last: what Back returns to.
    pub back: Vec<ThreadId>,
    /// The threads Back left, newest last: what Forward returns to.
    pub forward: Vec<ThreadId>,
    /// How a row with nothing for its second line is drawn.
    pub bare: threads::Bare,
    /// How the sidebar's two sections head themselves.
    pub section_style: SectionStyle,
    // Hub core
    /// The swarms' orchestrator threads, which their Swarms rows stand for in the Threads section.
    pub hidden: HashSet<ThreadId>,
    /// Sections folded away.
    pub folded: HashSet<Section>,
    /// The list, flattened, built once per change to what it holds.
    pub list: list::Cache,
}

/// The sidebar's top-level sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    Swarms,
    Threads,
}

/// How a section's header sets it apart from the project groups under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum SectionStyle {
    /// A quiet label, as the project groups are.
    Plain,
    /// Its glyph and its name a step stronger, its count, its actions at the right: v4's, once
    /// the user had the rule under Swarms taken out.
    #[default]
    Icon,
    /// As `Icon`, with a chevron that folds the section.
    Chevron,
    /// As `Icon`, a hairline above each section after the first.
    Rule,
}

impl Sidebar {
    pub(crate) fn fit(&self, look: ftll_design::window::WindowLook, width: f32) {
        let compact = look.frame == ftll_design::window::Frame::L
            && width < parts::l_side_width(look, true) + size::MEASURE;
        if compact != self.compact.get().is_some() {
            self.compact.set(compact.then_some(false));
        }
    }

    pub(crate) fn hidden(&self) -> bool {
        !self.compact.get().unwrap_or(!self.closed)
    }

    pub(crate) fn show_tabs(&self) -> bool {
        self.closed && self.compact.get().is_none()
    }

    pub(crate) fn compact(&self) -> bool {
        self.compact.get().is_some()
    }

    pub(crate) fn reveal(&mut self) {
        if self.compact() {
            self.compact.set(Some(true));
        } else {
            self.closed = false;
        }
    }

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
    /// How much of the window's width the sidebar takes: its frame, or nothing while closed. In
    /// the L frame, the rail always, and the panel while open.
    pub fn side_width(&self) -> f32 {
        // The generative canvas (G1): Construct mode is full screen, its rail floats.
        if self.chief_visible() {
            return 0.0;
        }
        let look = self.appearance.look;
        if look.frame == ftll_design::window::Frame::L {
            return parts::l_side_width(
                look,
                !self.sidebar.hidden() && !crate::hub::artifacts::view::full_studio(self),
            );
        }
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
    menus::sync_copy_watch(s);
    let searched = search::poll(s);
    let toasted = toasts::poll(s, now, tx);
    s.keep_read();
    searched || toasted
}

/// The sidebar's floating layers: its menu, the delete question and the undo toast.
pub fn overlays(s: &State, th: &Theme, window: (f32, f32)) -> Vec<El> {
    [
        menus::pointer_anchor(s),
        menus::view(s, th, window),
        menus::confirm(s, th),
        toasts::view(s, th, window.0),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The foot of the Threads view, at the very bottom of the sidebar across every project: the
/// snoozed and settled folds and the archive, quiet. An open fold's threads list above its
/// heading's neighbours, scrolling past a few.
fn quiet_entries(s: &State, th: &Theme) -> El {
    let index = list::index(s);
    let (snoozed, settled) = (
        index.fold_places(layout::Fold::Snoozed).len(),
        index.fold_places(layout::Fold::Settled).len(),
    );
    let archived = index.archived;
    if snoozed + settled + archived == 0 {
        return el();
    }
    col()
        .key("quiet-entries")
        .w_full()
        // A hairline where the list passes under the pinned foot.
        .child({
            el().h(1.0)
                .mx(space::X2)
                .mb(space::X1)
                .fill(th.line)
                .self_stretch()
        })
        .children(projects::fold(s, th, snoozed, layout::Fold::Snoozed))
        .children(projects::fold(s, th, settled, layout::Fold::Settled))
        .children((archived > 0).then(|| {
            quiet_row(
                th,
                "show-archived",
                localized!(th, "Archived, {archived}", "Archivados, {archived}"),
                &icon::ARCHIVE,
                th.tr("Archived"),
                Some(archived.to_string()),
            )
            .on_press(|s: &mut State| s.show_pane(Pane::Archived))
        }))
}

/// A quiet entry at the end of the list, on the threads' rhythm: an icon in the icon column,
/// words and a count, all muted.
/// A project's name as lists show it: a scratch folder reads "Scratch",
/// never its dated folder id.
pub fn project_label(s: &State, project: &ProjectId) -> Option<String> {
    s.store.shell.projects.iter().find(|p| &p.id == project).map(|p| {
        if p.sidebar.scratch {
            s.tr("Scratch").to_owned()
        } else {
            p.name.clone()
        }
    })
}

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
    .child(text::line(th, words, text::UI).color(th.ink3))
    .child(el().grow(1.0))
    .children(figure.map(|f| text::figure(th, f)))
}

/// A section's header (Swarms, Threads), set apart from the project groups under it as
/// `SectionStyle` says. `first` is the topmost section, which never has a rule above it.
pub(super) fn section_heading(
    s: &State,
    th: &Theme,
    section: Section,
    count: usize,
    first: bool,
    actions: Vec<El>,
) -> El {
    let (name, glyph, key) = match section {
        Section::Swarms => (th.tr(copy::ORCHESTRATORS_TITLE), &icon::BOT, "swarms-heading"),
        Section::Threads => (th.tr("Threads"), &icon::MESSAGES_SQUARE, "projects-heading"),
    };
    let style = s.sidebar.section_style;
    if section == Section::Threads && style == SectionStyle::Icon {
        return row()
            .key(key)
            .w_full()
            .h(heading_height(style, first))
            .px(7.)
            .center_y()
            .hover_group()
            .child(
                motion::hover(
                    text::line(
                        th,
                        if s.sidebar.grouping == layout::Grouping::Project {
                            th.tr("Projects")
                        } else {
                            name
                        },
                        brand::geist(13., 500., 20.),
                    )
                    .key("all-projects")
                    .role("button")
                    .label(localized!(th, "All projects", "Todos los proyectos"))
                    .focusable(true)
                    .hit()
                    .color(th.ink2)
                    .grow(1.),
                    th.hover,
                )
                .on_press(State::open_projects),
            )
            .children(actions);
    }
    let folded = s.sidebar.folded.contains(&section);
    let base = row()
        .radius(radius::CONTROL)
        .key(key)
        .role("heading")
        .label(format!("{name}, {count}"))
        .hover_group()
        .w_full()
        .pl(threads::INDENT)
        .pr(space::X1)
        .gap(space::X2)
        .center_y();
    // Space above and below is padding, never margin: the list knows each row's height.
    if style == SectionStyle::Plain {
        return col().w_full().pt(space::X3).pb(size::SECTION_GAP).child(
            base.h(size::ROW)
                .child(text::line(th, name, text::GROUP).color(th.ink3).grow(1.0))
                .children(actions),
        );
    }
    let lead = if style == SectionStyle::Chevron {
        projects::chevron(th, !folded)
    } else {
        icon::small(glyph, th.action)
    };
    // The name a step under the rows' titles and over the project groups; the glyph and the
    // count quiet.
    let head = base
        .h(HEADING)
        .child(el().size(icon::SMALL, icon::SMALL).center().child(lead))
        .child(text::line(th, name, text::GROUP).color(th.ink2))
        // Motion (A1): the count rolls as rows come and go.
        .child(motion::count(
            th,
            format!("{key}-count"),
            count,
            text::READING,
            th.ink3,
        ))
        .child(el().grow(1.0))
        .children(actions);
    let head = if style == SectionStyle::Chevron {
        motion::hover(
            head.focusable(true)
                .hit()
                .expanded(!folded)
                .radius(radius::CONTROL),
            th.hover,
        )
        .on_press(move |s: &mut State| {
            if !s.sidebar.folded.remove(&section) {
                s.sidebar.folded.insert(section);
            }
        })
    } else {
        head
    };
    // 12 above the hairline, 8 below it: the rule closes one section and the next begins.
    let rule = style == SectionStyle::Rule && !first;
    col()
        .w_full()
        .pt(heading_top(style, first))
        .pb(size::SECTION_GAP)
        .children(rule.then(|| {
            el().h(1.0)
                .mx(space::X2)
                .mb(space::X2)
                .fill(th.line)
                .self_stretch()
        }))
        .child(head)
}

/// The space above a section's heading: a little when it opens the list, a section's gap after
/// another, less over the rule (which brings its own).
fn heading_top(style: SectionStyle, first: bool) -> f32 {
    match (style, first) {
        (SectionStyle::Plain, _) => space::X3,
        (_, true) => space::X1,
        (_, false) => space::X3,
    }
}

/// A section heading's whole height in the list: the space above, the rule, the heading and the
/// gap to its first row.
pub(super) fn heading_height(style: SectionStyle, first: bool) -> f32 {
    if style == SectionStyle::Icon && first {
        return 54.;
    }
    let rule = if style == SectionStyle::Rule && !first {
        1.0 + space::X2
    } else {
        0.0
    };
    let head = if style == SectionStyle::Plain {
        size::ROW
    } else {
        HEADING
    };
    heading_top(style, first) + rule + head + size::SECTION_GAP
}

/// A section header's height: a step taller than a project group's.
const HEADING: f32 = 32.0;

/// The Threads section's actions: group the other way, and a + that opens Add a repo (by
/// project) or starts a thread (by time).
pub(super) fn threads_actions(s: &State, th: &Theme) -> Vec<El> {
    let by_time = s.sidebar.grouping == layout::Grouping::Time;
    let plus = if by_time
        && s.store
            .shell
            .projects
            .iter()
            .any(|p| !p.sidebar.archived && !p.sidebar.scratch)
    {
        projects::icon_button(
            th,
            "new-thread-here".into(),
            th.tr("New thread"),
            icon::small(&icon::PLUS, th.ink3),
        )
        .on_press(|s: &mut State| s.new_thread_here())
    } else {
        projects::icon_button(
            th,
            "add-project".into(),
            th.tr("Add a repo"),
            icon::icon(&icon::rail::ADD_FOLDER, th.ink3),
        )
        .on_press(|s: &mut State| s.open_clone())
    };
    vec![
        projects::icon_button(
            th,
            "group-toggle".into(),
            if by_time {
                th.tr("Group by project")
            } else {
                th.tr("Group by time")
            },
            icon::small(if by_time { &icon::FOLDER } else { &icon::CLOCK }, th.ink3),
        )
        .group_opacity(0., 1.)
        .on_press(|s: &mut State| s.toggle_grouping()),
        plus,
    ]
}

/// What the sidebar draws from, hashed. Transcript and composer changes don't touch it, so a
/// streaming reply doesn't rebuild the sidebar.
fn version(s: &State, th: &Theme) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();

    s.git_status().and_then(|git| git.branch.as_deref()).hash(&mut h);
    s.projects_visible().hash(&mut h);
    crate::chief::view::nav_version(s).hash(&mut h);
    // The Construct can update Autopilot without advancing the shell cursor.
    for v in &s.store.hubs.autopilot {
        (&v.thread, v.number, v.state as u8).hash(&mut h);
    }
    s.keys.keymap.generation.hash(&mut h);
    let shell = &s.store.shell;
    (
        shell.seq,
        s.motion.crossing_count(),
        s.sidebar.limit_revision,
        s.appearance.look,
        shell.projects.len(),
        shell.threads.len(),
        &s.selected,
        theme::key(th),
        th.row_ground.a.to_bits(),
        format!("{:?}", s.store.connection),
    )
        .hash(&mut h);
    // Connection lamp (O2): its line and card follow the link and its phase.
    (
        format!("{:?} {:?}", s.store.link, crate::connection::phase(s)),
        crate::connection::commander(s),
    )
        .hash(&mut h);
    // A TextEdit hashes everything it draws, IME composition included.
    (
        &s.sidebar.rename,
        &s.sidebar.search.query,
        &s.sidebar.archive_query,
        &s.sidebar.filter,
        &s.sidebar.filter_cursor,
    )
        .hash(&mut h);
    let sidebar = &s.sidebar;
    if let Some(fleet) = &s.store.fleet {
        for host in &fleet.machines {
            (
                &host.machine.id,
                host.machine.display_name(),
                host.machine.status as u8,
            )
                .hash(&mut h);
        }
    }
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
        // Working section (N1)
        sidebar.working,
        sidebar.view,
        sidebar.clock,
        s.orchestrators.len(),
    )
        .hash(&mut h);
    for o in &s.orchestrators {
        o.hash(&mut h);
    }
    // Hub core
    let mut hidden: Vec<&ThreadId> = sidebar.hidden.iter().collect();
    hidden.sort();
    (hidden, &s.hub.open).hash(&mut h);
    // Hub finish (H11): a swarm row being dragged.
    s.hub.drag.hash(&mut h);
    // Named swarms (H7): which one's page is open.
    s.hub.captains.open.hash(&mut h);
    // Outbox and the decision queue: its rows, the open one, and the held line.
    crate::queue::view::version(s).hash(&mut h);
    let mut folded: Vec<String> = sidebar.folded.iter().map(|f| format!("{f:?}")).collect();
    folded.sort();
    // Not `settings`: an overlay opening over the sidebar never rebuilds it (U1).
    (
        s.appearance.look,
        s.appearance.selection,
        s.appearance.texture,
        sidebar.bare,
        sidebar.section_style,
        folded,
    )
        .hash(&mut h);
    let search = &sidebar.search;
    (
        &search.answered,
        &search.recent,
        search.cursor,
        search.pending.is_some(),
        search.failed,
    )
        .hash(&mut h);
    for hit in &search.hits {
        (
            &hit.thread,
            &hit.project,
            &hit.title,
            &hit.snippet,
            &hit.machine,
            &hit.item,
            hit.field as u8,
            &hit.title_marks,
            &hit.marks,
        )
            .hash(&mut h);
    }
    sidebar.drag.as_ref().map(Dragging::position).hash(&mut h);
    h.finish()
}

#[cfg(test)]
thread_local! {
    /// How many times the sidebar was built, for tests that check it isn't rebuilt needlessly.
    pub static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Where the sidebar's toggle sits in the window, from its left edge: past the traffic lights,
/// in the same place whether the sidebar is open or closed, so it never moves under the pointer.
pub const TOGGLE_X: f32 = 98.0;

/// How wide the sidebar is inside its frame: the rail and the list.
pub const INNER: f32 = size::RAIL + size::SIDEBAR;

/// The button that opens and closes the sidebar (⌘B).
pub fn toggle(th: &Theme, closed: bool) -> El {
    motion::press(parts::icon_button(
        th,
        &icon::PANEL_LEFT,
        if closed {
            th.tr("Show sidebar")
        } else {
            th.tr("Hide sidebar")
        },
    ))
    .key("sidebar-toggle")
    .on_press(|s: &mut State| s.toggle_sidebar())
}

/// Whether something shows through the sidebar: glass, or the backdrop.
pub fn see_through(look: ftll_design::window::WindowLook) -> bool {
    look.glass != ftll_design::theme::wallpaper::Glass::Solid || look.backdrop.is_some()
}

/// The L frame's sidebar panel, or nothing while the sidebar is closed: the wordmark at its top,
/// under the bar, then the rail's view.
pub fn panel(s: &State, th: &Theme, wash: Option<rune::Color>) -> Option<El> {
    if s.sidebar.hidden() || crate::hub::artifacts::view::full_studio(s) || s.chief_visible() {
        return None;
    }
    let look = s.appearance.look;
    let picture = look.sidebar_picture(th);
    let glass_th = if picture.is_some() { th.on_glass() } else { *th };
    // Over a photograph the list sits on one sheet of the panel's colour, so the picture can run
    // strong above it.
    let glass_th = match wash {
        Some(wash) => glass_th.with_row_ground(wash),
        None => glass_th,
    };
    let th = &glass_th;
    let version = version(s, th);
    Some(rune::memo(
        "sidebar-panel",
        (
            version,
            s.keys.remembered.hide_connection_activity,
            s.motion.header_until.is_some(),
            s.motion.routes.header.playing(),
        ),
        || {
            let lookout = picture == Some(ftll_design::theme::backdrop::Backdrop::Lookout);
            col()
                .w_full()
                .h_full()
                .children(theme::sheet_fade(th, if lookout { size::BAR } else { BRAND_ROW }))
                .child(navigation(s, th))
                // One sheet under every row and header, the picture above it and in its margins.
                .child(rune::memo("sidebar-sheet", version, || {
                    theme::sheet(th, build(s, th))
                        .w_full()
                        .grow(1.0)
                        .shrink()
                        .min_h(0.0)
                }))
                .child(crate::connection::footer(s, th))
        },
    ))
}

fn navigation(s: &State, th: &Theme) -> El {
    let p = brand::palette(th);
    let action = |id: &str, glyph: &'static rune::Icon, label: &str| {
        motion::hover(
            row()
                .key(id.to_owned())
                .role("button")
                .label(label.to_owned())
                .hit()
                .focusable(true)
                .h(35.)
                .w_full()
                .center_y()
                .px(8.)
                .gap(11.)
                .radius(brand::RADIUS_FIELD)
                .child(rune::icon(glyph, icon::QUERY).color(th.ink2))
                .child(
                    text::line(th, label.to_owned(), brand::geist(14., 500., 22.))
                        .grow(1.)
                        .color(th.ink),
                ),
            th.hover,
        )
    };
    let inbox = list::waiting_on_you(s);
    let search = projects::icon_button(
        th,
        "sidebar-open-search".into(),
        th.tr("Search"),
        icon::icon(&icon::SEARCH, th.ink2),
    )
    .on_press_tx(|s: &mut State, tx| s.show_view(View::Search, tx));
    let filter = projects::icon_button(
        th,
        "filter-threads".into(),
        &localized!(th, "Filter the sidebar", "Filtrar la barra lateral"),
        icon::icon(&icon::LIST_FILTER, th.ink2),
    )
    .on_press_tx(|s: &mut State, tx| {
        s.show_view(View::Threads, tx);
        s.filter_sidebar(tx);
    });
    col()
        .w_full()
        .px(9.)
        .h(140.)
        .child(
            row()
                .key("sidebar-brand")
                .window_drag()
                .w_full()
                .h(BRAND_ROW)
                .center_y()
                .gap(10.)
                .px(8.)
                .child(
                    text::line(th, "FTLL", brand::pixel(22., 400., 26.))
                        .color(th.ink)
                        .grow(1.),
                )
                .child(search)
                .child(filter),
        )
        .child(
            action("sidebar-new-thread", &icon::SQUARE_PEN, th.tr("New thread"))
                .children(
                    s.keys
                        .label("thread.new")
                        .map(|hint| text::line(th, hint, brand::mono(12., 400., 20.)).color(th.ink3)),
                )
                .on_press(State::new_thread_here),
        )
        .child(
            action("sidebar-inbox", &icon::rail::INBOX, th.tr("Inbox"))
                .children(
                    (inbox > 0).then(|| {
                        text::line(th, inbox.to_string(), brand::mono(12., 500., 20.)).color(p.copper)
                    }),
                )
                .on_press_tx(|s: &mut State, tx| {
                    s.show_view(
                        if s.sidebar.view == View::Inbox {
                            View::Threads
                        } else {
                            View::Inbox
                        },
                        tx,
                    )
                }),
        )
        .child(el().grow(1.))
        .child(el().mx(7.).h(1.).self_stretch().fill(th.line))
}

/// The wordmark's row at the top of the L frame's sidebar panel.
pub const BRAND_ROW: f32 = 57.0;

/// The rail as the L frame's left leg.
pub fn rail_chrome(s: &State, th: &Theme) -> El {
    rail::chrome(s, th, list::waiting_on_you(s))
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
        let look = s.appearance.look;
        let bar = parts::titlebar_height(look);
        // The frame's gutter: the panel's left edge in the window.
        let gutter = parts::side_width(look, 0.0) / 2.0;
        // Our titlebar band across the whole sidebar, over the rail and the list: the traffic
        // lights at its left, the toggle past them, the logo centred over the list (clear of the
        // toggle; a pin measures from the border box, so the padding doesn't move it). The rail
        // rises beneath it to the window's top, so rail and list read as one column.
        let title = parts::titlebar(th, bar)
            .pl(size::RAIL)
            .child(toggle(th, false).pin(
                Some(TOGGLE_X - gutter),
                Some((bar - size::ICON_BUTTON) / 2.0),
                None,
                None,
            ));
        el().w_full()
            .h_full()
            .child(
                row()
                    .w_full()
                    .h_full()
                    .child(rail::view(s, th, list::waiting_on_you(s), bar))
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .w(0.0)
                            .h_full()
                            .child(el().w_full().h(bar))
                            .child(crate::chief::view::nav(s, th))
                            .child(build(s, th).w_full().grow(1.0).shrink().min_h(0.0)),
                    ),
            )
            .child(title.absolute(0.0, 0.0))
    }))
}

fn build(s: &State, th: &Theme) -> El {
    #[cfg(test)]
    BUILDS.with(|builds| builds.set(builds.get() + 1));
    let (head, body) = match s.sidebar.view {
        View::Search => (Some(search::field(s, th)), search::view(s, th)),
        View::Inbox => (crate::queue::view::inbox_head(s, th), list::view(s, th, "inbox")),
        View::Threads if s.sidebar.pane == Pane::Archived => {
            (Some(archived::head(s, th)), archived::view(s, th))
        }
        View::Threads if s.sidebar.filtering() => {
            let rows = if list::index(s).order.is_empty() {
                text::para(
                    th,
                    localized!(th, "No matching threads.", "No hay hilos que coincidan."),
                    text::UI,
                )
                .key("filter-empty")
                .color(th.ink2)
                .padding(space::X2)
            } else {
                list::view(s, th, "filtered-projects")
            };
            (Some(filter::field(s, th)), rows)
        }
        View::Threads => (None, list::view(s, th, "projects")),
    };
    let foot = match s.sidebar.view {
        View::Threads if s.sidebar.pane == Pane::Threads => quiet_entries(s, th),
        _ => el(),
    };
    let at_top = s.sidebar.list.at_top.clone();
    parts::sidebar_with_observer(
        th,
        BrandPlace::Outside,
        head,
        body,
        foot.pb(space::X2),
        move |viewport| viewport.on_scroll_offset(move |pos| at_top.set(pos.offset[1] == 0.0)),
    )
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
