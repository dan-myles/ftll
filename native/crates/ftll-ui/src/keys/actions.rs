//! Every action the app offers by name: the one list the command palette, the app menu, the
//! keybindings and their Settings page read. An action is typed (`run` takes the state), says
//! when it applies (`when`), and names its default keys.
//!
//! To add one, add an [`Action`] to your area's slice below (or a slice of your own, listed in
//! [`AREAS`]). Ids are stable: the user's keybindings file names them.

use rune::Tx;

use crate::app::State;
use crate::sidebar::View;

/// Where an action sits in Settings and the app menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    App,
    Threads,
    Navigation,
    View,
    Appearance,
    Machines,
    Swarms,
    // Composer
    Composer,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Group::App => "App",
            Group::Threads => "Threads",
            Group::Navigation => "Navigation",
            Group::View => "View",
            Group::Appearance => "Appearance",
            Group::Machines => "Machines",
            Group::Swarms => "Swarms",
            Group::Composer => "Composer",
        }
    }
}

pub struct Action {
    /// Stable, for the keybindings file: `thread.pin`.
    pub id: &'static str,
    /// What the palette, the menu and Settings call it, in sentence case.
    pub title: &'static str,
    pub group: Group,
    /// Its keys until the user rebinds them, as chords (`mod+shift+p`).
    pub keys: &'static [&'static str],
    /// When it applies ([`super::when`]); `None` is always.
    pub when: Option<&'static str>,
    /// Offered in the palette. Actions only a key makes sense for (jump to the third thread)
    /// are not.
    pub palette: bool,
    pub run: fn(&mut State, &mut Tx),
}

const fn action(
    id: &'static str,
    title: &'static str,
    group: Group,
    keys: &'static [&'static str],
    when: Option<&'static str>,
    run: fn(&mut State, &mut Tx),
) -> Action {
    Action {
        id,
        title,
        group,
        keys,
        when,
        palette: true,
        run,
    }
}

const fn key_only(mut a: Action) -> Action {
    a.palette = false;
    a
}

fn on_selected(s: &mut State, f: fn(&mut State, ftll_protocol::ThreadId)) {
    if let Some(id) = s.selected.clone() {
        f(s, id);
    }
}

/// The palette's own, quitting, and Settings.
pub const QUIT: &str = "app.quit";
pub const PALETTE: &str = "palette.toggle";
pub const KEYBINDINGS: &str = "keybindings.open";

const APP: &[Action] = &[
    key_only(action(
        PALETTE,
        "Command palette",
        Group::App,
        &["mod+k"],
        None,
        |s, tx| s.toggle_palette(tx),
    )),
    action(
        "settings.open",
        "Settings",
        Group::App,
        &["mod+,"],
        None,
        |s, _| s.open_settings(false),
    ),
    action(KEYBINDINGS, "Keybindings", Group::App, &[], None, |s, _| {
        s.open_settings(true)
    }),
    // Self-update (U6): the commander runs another build than this app's.
    action(
        "app.update",
        "Restart to update",
        Group::App,
        &[],
        Some("appUpdatable"),
        |s, _| s.update_app(),
    ),
    // ⌘Q goes through quit-hold (`super::quit`); picking it in the menu quits at once.
    action(QUIT, "Quit FTLL", Group::App, &["mod+q"], None, |_, tx| tx.quit()),
];

const THREADS: &[Action] = &[
    action(
        "thread.new",
        "New thread",
        Group::Threads,
        &["mod+n"],
        None,
        |s, _| s.new_thread_here(),
    ),
    // Repos, not folders (G1): a project is a repository, added by its address. Scratch
    // projects are the Commander's alone, so there is no new scratch thread.
    action(
        "project.add",
        "Add a repo",
        Group::Threads,
        &[],
        Some("shellReady"),
        |s, _| s.open_clone(),
    ),
    action(
        "thread.rename",
        "Rename thread",
        Group::Threads,
        &["f2"],
        Some("threadOpen"),
        |s, _| on_selected(s, State::start_rename),
    ),
    action(
        "thread.pin",
        "Pin or unpin thread",
        Group::Threads,
        &["mod+shift+p"],
        Some("threadOpen"),
        |s, _| on_selected(s, State::toggle_pin),
    ),
    action(
        "thread.settle",
        "Settle or unsettle thread",
        Group::Threads,
        &["mod+shift+s"],
        Some("threadOpen"),
        |s, _| on_selected(s, State::toggle_settle),
    ),
    action(
        "thread.markUnread",
        "Mark thread unread",
        Group::Threads,
        &[],
        Some("threadOpen"),
        |s, _| on_selected(s, State::mark_unread),
    ),
    action(
        "thread.stop",
        "Stop thread",
        Group::Threads,
        &[],
        Some("threadRunning"),
        |s, _| s.stop(),
    ),
    action(
        "thread.find",
        "Find in thread",
        Group::Threads,
        &["mod+f"],
        Some("threadOpen || archivedOpen"),
        |s, tx| {
            if s.sidebar.archived_open() {
                tx.focus("archive-query", true);
            } else {
                s.open_find();
            }
        },
    ),
    action(
        "thread.copyId",
        "Copy thread ID",
        Group::Threads,
        &["mod+shift+c"],
        Some("threadOpen"),
        |s, tx| {
            if let Some(id) = &s.selected {
                tx.copy(id.to_string());
            }
        },
    ),
    // Organize (N1): the open thread's link, which `ftll://` opens, and its branch.
    action(
        "thread.copyLink",
        "Copy thread link",
        Group::Threads,
        &["mod+alt+c"],
        Some("threadOpen"),
        |s, tx| {
            if let Some(id) = &s.selected {
                tx.copy(crate::organize::thread_link(id));
            }
        },
    ),
    action(
        "thread.copyBranch",
        "Copy branch name",
        Group::Threads,
        &[],
        Some("threadOpen"),
        |s, tx| {
            if let Some(branch) = s.selected.as_ref().and_then(|id| s.thread_branch(id)) {
                tx.copy(branch);
            }
        },
    ),
    action(
        "thread.snoozeUntil",
        "Snooze thread until…",
        Group::Threads,
        &[],
        Some("threadOpen"),
        |s, _| on_selected(s, State::ask_custom_snooze),
    ),
    // Organize (N1): the `ftll` command in this device's terminals.
    action(
        "cli.install",
        "Install the ftll command in your terminal",
        Group::App,
        &[],
        None,
        |s, _| s.install_cli(),
    ),
    action(
        "thread.close",
        "Close thread tab",
        Group::Threads,
        &["mod+w"],
        Some("threadOpen"),
        |s, _| {
            s.close_open_tab();
        },
    ),
    // Thread transfer (H9)
    action(
        "thread.move",
        "Move thread to another machine",
        Group::Threads,
        &[],
        Some("threadOpen"),
        |s, _| on_selected(s, State::ask_move),
    ),
    action(
        "thread.archive",
        "Archive thread",
        Group::Threads,
        &["mod+e"],
        Some("threadOpen"),
        |s, _| on_selected(s, State::ask_archive),
    ),
    action(
        "thread.undo",
        "Undo last sidebar change",
        Group::Threads,
        &["mod+z"],
        None,
        |s, _| {
            s.undo();
        },
    ),
];

macro_rules! jump {
    ($n:literal, $id:literal, $title:literal, $key:literal) => {
        key_only(action($id, $title, Group::Navigation, &[$key], None, |s, _| {
            s.jump_to($n)
        }))
    };
}

const NAVIGATION: &[Action] = &[
    action(
        "chief.open",
        "Open Construct",
        Group::Navigation,
        &["mod+0"],
        None,
        |s, _| s.open_chief(),
    ),
    action(
        "chief.pause",
        "Pause Construct",
        Group::Navigation,
        &[],
        None,
        |s, _| s.pause_chief(),
    ),
    // N2: F6 moves the keyboard between the window's regions.
    key_only(action(
        "focus.nextRegion",
        "Next region",
        Group::Navigation,
        &["f6"],
        None,
        |s, tx| crate::a11y::step_region(s, tx, 1),
    )),
    key_only(action(
        "focus.previousRegion",
        "Previous region",
        Group::Navigation,
        &["shift+f6"],
        None,
        |s, tx| crate::a11y::step_region(s, tx, -1),
    )),
    action(
        "thread.next",
        "Next thread",
        Group::Navigation,
        &["mod+shift+]"],
        None,
        |s, _| s.step_thread(1),
    ),
    action(
        "thread.previous",
        "Previous thread",
        Group::Navigation,
        &["mod+shift+["],
        None,
        |s, _| s.step_thread(-1),
    ),
    action(
        "navigation.back",
        "Back",
        Group::Navigation,
        &["mod+["],
        None,
        |s, _| s.go_back(),
    ),
    action(
        "navigation.forward",
        "Forward",
        Group::Navigation,
        &["mod+]"],
        None,
        |s, _| s.go_forward(),
    ),
    action(
        "view.inbox",
        "Show inbox",
        Group::Navigation,
        &[],
        None,
        |s, tx| {
            s.sidebar.closed = false;
            s.show_view(View::Inbox, tx)
        },
    ),
    action(
        "view.threads",
        "Show threads",
        Group::Navigation,
        &[],
        None,
        |s, tx| {
            s.sidebar.closed = false;
            s.show_view(View::Threads, tx)
        },
    ),
    action(
        "view.search",
        "Search threads",
        Group::Navigation,
        &["mod+shift+f"],
        // Files panel: with a thread open, ⌘⇧F searches its files.
        Some("!threadOpen"),
        |s, tx| {
            s.sidebar.closed = false;
            s.show_view(View::Search, tx)
        },
    ),
    jump!(1, "thread.jump.1", "Open thread 1", "mod+1"),
    jump!(2, "thread.jump.2", "Open thread 2", "mod+2"),
    jump!(3, "thread.jump.3", "Open thread 3", "mod+3"),
    jump!(4, "thread.jump.4", "Open thread 4", "mod+4"),
    jump!(5, "thread.jump.5", "Open thread 5", "mod+5"),
    jump!(6, "thread.jump.6", "Open thread 6", "mod+6"),
    jump!(7, "thread.jump.7", "Open thread 7", "mod+7"),
    jump!(8, "thread.jump.8", "Open thread 8", "mod+8"),
    jump!(9, "thread.jump.9", "Open thread 9", "mod+9"),
];

const VIEW: &[Action] = &[
    action(
        "sidebar.toggle",
        "Show or hide the sidebar",
        Group::View,
        &["mod+b"],
        None,
        |s, _| s.toggle_sidebar(),
    ),
    action(
        "terminal.toggle",
        "Show or hide the terminal",
        Group::View,
        &["mod+j"],
        Some("threadOpen"),
        |s, tx| s.terminal_toggle(tx),
    ),
    action(
        "diff.toggle",
        "Show or hide the diff",
        Group::View,
        &["mod+d"],
        Some("threadOpen"),
        |s, _| s.toggle_panel(crate::git::Tab::Diff),
    ),
    action(
        "view.groupByProject",
        "Group threads by project",
        Group::View,
        &[],
        None,
        |s, _| s.sidebar.grouping = crate::sidebar::layout::Grouping::Project,
    ),
    action(
        "view.groupByTime",
        "Group threads by time",
        Group::View,
        &[],
        None,
        |s, _| s.sidebar.grouping = crate::sidebar::layout::Grouping::Time,
    ),
];

const APPEARANCE: &[Action] = &[
    action(
        "theme.system",
        "Follow the system appearance",
        Group::Appearance,
        &[],
        None,
        |s, tx| s.set_scheme(super::Scheme::System, tx),
    ),
    action(
        "theme.dark",
        "Use the dark appearance",
        Group::Appearance,
        &[],
        None,
        |s, tx| s.set_scheme(super::Scheme::Dark, tx),
    ),
    action(
        "theme.light",
        "Use the light appearance",
        Group::Appearance,
        &[],
        None,
        |s, tx| s.set_scheme(super::Scheme::Light, tx),
    ),
    action(
        "texture.full",
        "Full texture",
        Group::Appearance,
        &[],
        None,
        |s, _| s.set_setting("appearance.texture", Some("full".into())),
    ),
    action(
        "texture.quiet",
        "Quiet texture",
        Group::Appearance,
        &[],
        None,
        |s, _| s.set_setting("appearance.texture", Some("quiet".into())),
    ),
    action(
        "texture.off",
        "Texture off",
        Group::Appearance,
        &[],
        None,
        |s, _| s.set_setting("appearance.texture", Some("off".into())),
    ),
];

// Settings and providers
/// Each Settings page by name. Machines and Keybindings have actions of their own.
const SETTINGS: &[Action] = &[
    action(
        "settings.general",
        "Open settings: General",
        Group::App,
        &[],
        None,
        |s, _| s.open_settings_page(ftll_protocol::settings::Page::General),
    ),
    action(
        "settings.chat",
        "Open settings: Chat",
        Group::App,
        &[],
        None,
        |s, _| s.open_settings_page(ftll_protocol::settings::Page::Chat),
    ),
    action(
        "settings.threads",
        "Open settings: Threads",
        Group::App,
        &[],
        None,
        |s, _| s.open_settings_page(ftll_protocol::settings::Page::Threads),
    ),
    // BYOK (K1)
    action(
        "settings.accounts",
        "Open settings: Accounts",
        Group::App,
        &[],
        None,
        |s, _| s.open_settings_page(ftll_protocol::settings::Page::Accounts),
    ),
    action(
        "settings.providers",
        "Open settings: Providers and models",
        Group::App,
        &[],
        None,
        |s, _| s.open_settings_page(ftll_protocol::settings::Page::Providers),
    ),
    action(
        "settings.tools",
        "Open settings: Tools",
        Group::App,
        &[],
        None,
        |s, _| s.open_settings_page(ftll_protocol::settings::Page::Tools),
    ),
    action(
        "settings.source_control",
        "Open settings: Source control",
        Group::App,
        &[],
        None,
        |s, _| s.open_settings_page(ftll_protocol::settings::Page::SourceControl),
    ),
    action(
        "settings.diffs",
        "Open settings: Diffs",
        Group::App,
        &[],
        None,
        |s, _| s.open_settings_page(ftll_protocol::settings::Page::Diffs),
    ),
    action(
        "settings.worktrees",
        "Open settings: Worktrees",
        Group::App,
        &[],
        None,
        |s, _| s.open_settings_page(ftll_protocol::settings::Page::Worktrees),
    ),
    // Export, import, backup (P3)
    action(
        "settings.backups",
        "Open settings: Backups",
        Group::App,
        &[],
        None,
        |s, _| s.open_settings_page(ftll_protocol::settings::Page::Backups),
    ),
    // Usage (N3)
    action(
        "settings.usage",
        "Open settings: Usage",
        Group::App,
        &[],
        None,
        |s, _| s.open_settings_page(ftll_protocol::settings::Page::Usage),
    ),
    // Diagnostics (N3/S5)
    action(
        "settings.diagnostics",
        "Open settings: Diagnostics",
        Group::App,
        &[],
        None,
        |s, _| s.open_settings_page(ftll_protocol::settings::Page::Diagnostics),
    ),
    action(
        "settings.appearance",
        "Open settings: Appearance",
        Group::App,
        &[],
        None,
        |s, _| s.open_settings_page(ftll_protocol::settings::Page::Appearance),
    ),
];

// Fleet UI
const MACHINES: &[Action] = &[
    action(
        "machines.show",
        "Show machines",
        Group::Machines,
        &[],
        None,
        |s, _| s.open_machines(),
    ),
    action(
        "machines.pair",
        "Pair a machine",
        Group::Machines,
        &[],
        None,
        |s, _| s.pair_machine(),
    ),
    // SSH bootstrap (P2)
    action(
        "machines.add_ssh",
        "Add a machine over SSH",
        Group::Machines,
        &[],
        None,
        |s, _| s.open_ssh(),
    ),
    action(
        "machines.connect",
        "Connect to a construct",
        Group::Machines,
        &[],
        None,
        |s, _| s.open_connect(),
    ),
];

// Onboarding
/// Setup again, from the palette as from Settings.
const SETUP: &[Action] = &[action(
    "setup.again",
    "Set up again",
    Group::App,
    &[],
    None,
    |s, _| s.onboarding_again(),
)];

/// Every area's actions, in the order Settings lists them. A unit with actions of its own adds
/// its slice here.
pub const AREAS: &[&[Action]] = &[
    APP,
    // Onboarding
    SETUP,
    THREADS,
    NAVIGATION,
    VIEW,
    APPEARANCE,
    MACHINES,
    // Hub core
    crate::hub::keys::SWARMS,
    // Automations
    crate::hub::automation::ACTIONS,
    // Thread extras (U4)
    crate::details::keys::EXTRAS,
    // Settings and providers
    SETTINGS,
    // Composer
    crate::composer::keys::COMPOSER,
    // Files panel
    crate::files::keys::ACTIONS,
    // Projects and scripts
    crate::scripts::keys::ACTIONS,
    // Pull requests (N3)
    crate::pulls::keys::ACTIONS,
    // New and publish (N1)
    crate::create::ACTIONS,
];
