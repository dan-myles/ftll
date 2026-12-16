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
    /// Failed runs known to have stopped on a provider limit, by finished count.
    pub(crate) limited: std::collections::HashMap<ThreadId, u64>,
    pub(crate) limit_revision: u64,
    pub menu: Option<MenuState>,
    /// A temporary subscription to the Copy menu's thread while it isn't selected.
    copy_watch: Option<ThreadId>,
    pub archive_query: TextEdit,
    pub filter: Option<TextEdit>,
    pub(crate) regenerating: Option<(RequestId, ThreadId)>,
    pub(crate) title_error: Option<(ThreadId, String)>,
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
    /// Working section (N1): running threads gather at the top. A device setting.
    pub working: bool,
    /// The time rows measure "ago" from, in ms; `None` reads the clock. Scenes and tests set it.
    pub clock: Option<i64>,
    /// The rail's destination.
    pub view: View,
    /// The sidebar is closed: the open threads show as tabs across the titlebar.
    pub closed: bool,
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
        let look = self.appearance.look;
        if look.frame == ftll_design::window::Frame::L {
            return parts::l_side_width(look, !self.sidebar.closed);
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
    let copy_changed = menus::watch_copy(s);
    let searched = search::poll(s);
    let toasted = toasts::poll(s, now, tx);
    s.keep_read();
    searched || toasted || copy_changed
}

/// The sidebar's floating layers: its menu, the delete question and the undo toast.
pub fn overlays(s: &State, th: &Theme) -> Vec<El> {
    [menus::view(s, th), menus::confirm(s, th), toasts::view(s, th)]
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
    let any = snoozed > 0 || settled > 0 || archived > 0;
    col()
        .key("quiet-entries")
        .w_full()
        // A hairline where the list passes under the pinned foot.
        .children(any.then(|| {
            el().h(1.0)
                .mx(space::X2)
                .mb(space::X1)
                .fill(th.line)
                .self_stretch()
        }))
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
            icon::small(&icon::PLUS, th.ink3),
        )
        .on_press(|s: &mut State| s.open_clone())
    };
    vec![
        projects::icon_button(
            th,
            "filter-threads".into(),
            &localized!(th, "Filter threads", "Filtrar hilos"),
            icon::small(&icon::SEARCH, th.ink3),
        )
        .on_press_tx(|s: &mut State, tx: &mut Tx| {
            s.sidebar.filter = Some(TextEdit::default());
            tx.focus("thread-filter", true);
        }),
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
        .on_press(|s: &mut State| s.toggle_grouping()),
        plus,
    ]
}

/// What the sidebar draws from, hashed. Transcript and composer changes don't touch it, so a
/// streaming reply doesn't rebuild the sidebar.
fn version(s: &State, th: &Theme) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    crate::chief::view::nav_version(s).hash(&mut h);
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
        s.offline.card,
        s.offline.connected_at.map(|at| (s.sidebar.now() - at) / 60_000),
    )
        .hash(&mut h);
    // A TextEdit hashes everything it draws, IME composition included.
    (
        &s.sidebar.filter,
        &s.sidebar.archive_query,
        &s.sidebar.search.query,
    )
        .hash(&mut h);
    threads::home(s).hash(&mut h);
    if let Some(fleet) = &s.store.fleet {
        for entry in &fleet.machines {
            (&entry.machine.id, entry.machine.display_name()).hash(&mut h);
        }
    }
    let sidebar = &s.sidebar;
    let mut collapsed: Vec<&ProjectId> = sidebar.collapsed.iter().collect();
    collapsed.sort();
    let mut folds: Vec<String> = sidebar.open_folds.iter().map(|f| format!("{f:?}")).collect();
    folds.sort();
    (
        collapsed,
        folds,
        sidebar.pane as u8,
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
        search.cursor,
        search.pending.is_some(),
        search.failed,
    )
        .hash(&mut h);
    for hit in &search.hits {
        (&hit.thread, &hit.title, &hit.snippet).hash(&mut h);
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
    parts::icon_button(
        th,
        &icon::PANEL_LEFT,
        if closed {
            th.tr("Show sidebar")
        } else {
            th.tr("Hide sidebar")
        },
    )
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
    if s.sidebar.closed {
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
    Some(rune::memo("sidebar-panel", version(s, th), || {
        let title = if picture == Some(ftll_design::theme::backdrop::Backdrop::Lookout) {
            ftll_design::theme::station::masthead(th, true)
        } else {
            row()
                .key("sidebar-brand")
                .window_drag()
                .w_full()
                .h(BRAND_ROW)
                .pl(space::X2 + threads::INDENT)
                .center_y()
                .pr(space::X4)
                .gap(space::X3)
                .border_sides(theme::glass::BOTTOM, th.line)
                .child(parts::brand(th))
                .child(el().grow(1.0))
        };
        col()
            .w_full()
            .h_full()
            .children(theme::sheet_fade(th, BRAND_ROW))
            .child(title)
            // Connection lamp (O2): which commander, and how, always, on its own row.
            .child(crate::connection::lamp(s, th))
            .children(crate::connection::card(s, th))
            .child(crate::chief::view::nav(s, th).key("sidebar-commander"))
            // One sheet under every row and header, the picture above it and in its margins.
            .child(
                // Inserting the connection card above must not remount the list or reset its scroll.
                theme::sheet(th, build(s, th))
                    .key("sidebar-sheet")
                    .w_full()
                    .grow(1.0)
                    .shrink()
                    .min_h(0.0),
            )
    }))
}

/// The wordmark's row at the top of the L frame's sidebar panel.
pub const BRAND_ROW: f32 = 44.0;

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
        View::Search => (
            Some(search::field(s, th)),
            if s.sidebar.search.active() {
                search::view(s, th)
            } else {
                text::para(
                    th,
                    th.tr("Search thread titles and what was said in them."),
                    text::UI,
                )
                .key("search-hint")
                .color(th.ink3)
                .px(space::X2)
                .pt(space::X1)
            },
        ),
        // Outbox and the decision queue: notifications held, said above the Inbox.
        View::Inbox => (crate::queue::view::inbox_head(s, th), list::view(s, th, "inbox")),
        View::Threads if s.sidebar.pane == Pane::Archived => {
            (Some(archived::heading(s, th)), archived::view(s, th))
        }
        View::Threads => (
            s.sidebar.filter.as_ref().map(|edit| filter_field(th, edit)),
            list::view(s, th, "projects"),
        ),
    };
    let foot = match s.sidebar.view {
        View::Threads if s.sidebar.pane == Pane::Threads && s.sidebar.filter.is_none() => {
            quiet_entries(s, th)
        }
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

fn filter_field(th: &Theme, edit: &TextEdit) -> El {
    use ftll_design::theme::brand;
    let p = brand::palette(th);
    let label = localized!(th, "Filter threads", "Filtrar hilos");
    row()
        .key("thread-filter-bar")
        .center_y()
        .w_full()
        .h(46.)
        .gap(12.)
        .px(14.)
        .fill(p.well)
        .border(1., p.input)
        .radius(7.)
        .child(icon::icon(&icon::SEARCH, p.muted_foreground))
        .child(
            text_input(edit, th.text(brand::geist(15., 400., 23.)))
                .key("thread-filter")
                .label(label.clone())
                .placeholder(label, p.muted_foreground)
                .single_line()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .color(p.foreground)
                .on_edit(|s: &mut State| s.sidebar.filter.as_mut().unwrap_or(&mut s.git.scratch))
                .on_input_key(|s: &mut State, key, _| match key.key {
                    rune::Key::Escape => {
                        s.sidebar.filter = None;
                        true
                    }
                    rune::Key::Enter => {
                        s.jump_to(1);
                        true
                    }
                    _ => false,
                }),
        )
        .child(
            theme::button(th, "thread-filter-close", th.tr("Esc"), parts::Tone::Quiet)
                .on_press(|s: &mut State| s.sidebar.filter = None),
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
