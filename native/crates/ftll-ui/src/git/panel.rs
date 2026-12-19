//! The right panel's tabs: Changes, Files, Pull request and the thread's other tools. The shell
//! around them (head, tab strip, actions) is `crate::panel::shell` on `ftll-design`'s
//! `parts::panel`; this module owns what each tab shows and when the panel docks or floats.
//!
//! The Diff tab draws rune-kit's `DiffView` through `ftll-design`'s bridge: a virtual list of
//! file headers, hunk gaps and lines, so a frame costs what is on screen, never the diff's size.

use crate::i18n::Translate;
use ftll_design::theme::brand;
use ftll_protocol::git::GitAction;
use ftll_protocol::{TodoStatus, TurnItemBody};
use rune::{El, Tx, col, el, row, text_input};
use rune_kit::diff::{LineKind, LineRange, LineRef, Side};

use super::{Choice, Load, Tab};
use crate::app::State;
use crate::theme::Status;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Theme, glass, icon, kit, motion, size, space, text};

/// The panel's key, for focus checks.
pub const PANEL: &str = "git-panel";
pub const FIND_FIELD: &str = "diff-find-input";
/// The diff view's key.
pub const DIFF: &str = "git-diff";
pub(super) const FILE_HEADER_HEIGHT: f32 = 45.;

/// The glass key of the panel when it floats over the main column.
pub const OVERLAY_GLASS: &str = "side-overlay";
/// The main column keeps this much beside a docked panel: the narrowest it still reads at. The
/// conversation narrows and reflows down to it (at 1180 pt the panel docks); below it the panel
/// floats over a scrim instead of covering words.
pub const MAIN_ROOM: f32 = size::MAIN_MIN;
/// Keep a readable column beside a docked diff.
const DIFF_ROOM: f32 = 430.;

/// How wide the panel docks in a window `width` points wide beside a sidebar `side` points wide
/// (0 while closed), at most `wanted` (the width the user dragged it to), or `None` when it
/// must float. `beside` is what the page itself keeps beside its conversation (a swarm's
/// overview), so the conversation still keeps [`MAIN_ROOM`].
fn docked_width(width: f32, side: f32, wanted: f32, beside: f32, main: f32) -> Option<f32> {
    let spare = width - side - beside - main;
    (spare >= size::PANEL_MIN).then(|| spare.min(wanted.max(size::PANEL_MIN)))
}

/// How wide the panel docks for this page in a window `window` wide, or `None` when it floats.
pub fn dock(s: &State, window: f32) -> Option<f32> {
    if s.git.tab == Tab::Terminal {
        return None;
    }
    let side = s.side_width();
    let shown =
        s.appearance.look.frame == ftll_design::window::Frame::L || parts::room_with(window, side).sidebar;
    docked_width(
        window,
        if shown { side } else { 0. },
        s.panel_wanted(),
        crate::hub::beside(s, window),
        if s.diff_layout() { DIFF_ROOM } else { MAIN_ROOM },
    )
}

/// The panel docked beside the main column, when open and there is room.
///
/// Motion (A1): it slides in from the trailing edge on GLIDE and back out (under Reduce Motion
/// it fades). The conversation beside it takes its new width at once, as one deliberate cut
/// ([`docking_changed`]): reflowing it a frame at a time would drop the text under every
/// paragraph that wraps a line further, a line at a time, all the way down the transcript.
pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    if !s.git.open || s.selected.is_none() || s.projects_visible() {
        return None;
    }
    let width = dock(s, window.0)?;
    let slide = if th.reduced_motion {
        rune::Transition::opacity()
    } else {
        // Keep the transcript behind the panel until its last edge clears.
        rune::Transition::move_edge(rune::Edge::Trailing).fade_last(0.01)
    };
    Some(
        parts::side_pane(th, width, inner(s, th, width))
            .transition(slide)
            .transition_motion(motion::GLIDE, motion::GLIDE),
    )
}

/// Whether this build docks or undocks the panel: the build where the conversation reflows to
/// its new width, which lands at once as a cut. Call once per window build.
pub fn docking_changed(s: &State, window: f32) -> bool {
    let open = s.git.open && s.git.tab != Tab::Terminal && s.selected.is_some() && !s.projects_visible();
    if !open || s.panel.opened_on.get().is_none() {
        s.panel.opened_on.set(open.then_some(s.git.tab));
    }
    let dock_width = if open { dock(s, window) } else { None };
    let docked = dock_width.is_some();
    let changed = s.git.docked.replace(docked) != docked;
    if changed && s.hub.open.is_none() {
        // The composer gets the width it is about to have, so its toolbar folds in this frame.
        let column = window - s.side_width() - dock_width.unwrap_or(0.0);
        s.composer
            .width
            .set((column - 2.0 * space::X6).clamp(0.0, size::MEASURE));
    }
    changed
}

/// The panel floating over the main column, when open and there is no room to dock. Mounted
/// while its glass leaves too.
pub fn overlay(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    if dock(s, window.0).is_some() {
        return None;
    }
    let open = s.git.open && s.git.tab != Tab::Terminal && s.selected.is_some() && !s.projects_visible();
    let leaving = s.appearance.blur.holder() == Some(OVERLAY_GLASS);
    if !open && !leaving {
        return None;
    }
    let th = glass::admitted(th, s.git.admission.panel);
    let content = open.then(|| inner(s, &th, size::PANEL_MIN));
    Some(parts::side_overlay(
        &th,
        content,
        |s: &mut State, _: &mut Tx| s.git.open = false,
        |s: &mut State, _: &mut Tx| {
            crate::theme::glass::BlurSlot::admit(s, OVERLAY_GLASS, |s: &mut State| {
                (&mut s.appearance.blur, &mut s.git.admission.panel)
            })
        },
    ))
}

fn inner(s: &State, th: &Theme, width: f32) -> El {
    // The shell (head, tab strip, actions) is the design system's; the tabs are this module's.
    crate::panel::shell(s, th, width).key(PANEL)
}

/// Keep refresh and search available even when the inspector is floating.
pub fn tools(s: &State, th: &Theme) -> Vec<El> {
    if s.git.tab != Tab::Diff {
        return Vec::new();
    }
    let mut tools = Vec::new();
    if s.git.shown.as_ref().is_some_and(|d| d.files > 0) && !matches!(s.git.load, Load::Failed(_)) {
        tools.push(
            parts::icon_button(th, &icon::SEARCH, th.tr("Find in diff"))
                .key("diff-find-open")
                .on_press_tx(|s: &mut State, tx: &mut Tx| {
                    s.open_diff_find();
                    tx.focus(FIND_FIELD, true);
                }),
        );
    }
    tools.push(
        parts::icon_button(th, &icon::rail::REFRESH, th.tr("Refresh"))
            .key("diff-refresh")
            .on_press(|s: &mut State| s.git_reload()),
    );
    tools
}

/// The open tab's body.
pub fn body(s: &State, th: &Theme, width: f32) -> El {
    match s.git.tab {
        Tab::Diff => diff_tab(s, th, width),
        Tab::Terminal => unreachable!("the terminal docks under the conversation"),
        Tab::Files => placeholder(th, th.tr("Files"), th.tr("This thread's files open here.")),
        Tab::Plan => plan(s, th),
        // Git actions
        Tab::Pr => super::actions_view::tab(s, th),
        // Thread extras (U4)
        Tab::Details => crate::details::body(s, th),
        // Build hosts and device mirrors (F1)
        Tab::Device => crate::fleet::mirror::tab(s, th),
        // Builds (F2)
        Tab::Builds => crate::fleet::inspector::view(s, th, true),
        // Baku (B1)
        Tab::Scene => crate::three_d::view::tab(s, th),
    }
}

/// The tabs this thread has: Plan only once the agent made one.
pub fn tabs(s: &State) -> Vec<Tab> {
    let mut tabs = vec![Tab::Files, Tab::Diff];
    // A missing CLI or sign-in has a recovery action in the same tab.
    if s.thread_pr().is_some() || !matches!(s.thread_forge(), ftll_protocol::git::Forge::Unknown) {
        tabs.push(Tab::Pr);
    }
    if latest_plan(s).is_some() {
        tabs.push(Tab::Plan);
    }
    // Build hosts and device mirrors (F1): while the thread holds a device.
    if s.thread_lease().is_some() {
        tabs.push(Tab::Device);
    }
    // Builds (F2): once the thread has run one.
    if s.thread_has_builds() {
        tabs.push(Tab::Builds);
    }
    // A capable host can start a scene from the empty tab.
    if s.scene_available() {
        tabs.push(Tab::Scene);
    }
    // Thread extras (U4)
    tabs.push(Tab::Details);
    tabs
}

fn latest_plan(s: &State) -> Option<&[ftll_protocol::Todo]> {
    s.thread()?.items.iter().rev().find_map(|i| match &i.body {
        TurnItemBody::TodoList { todos } => Some(todos.as_slice()),
        _ => None,
    })
}

fn placeholder(th: &Theme, fact: &str, sentence: &str) -> El {
    col()
        .key("panel-empty")
        .w_full()
        .grow(1.0)
        .padding(space::X5)
        .gap(space::X2)
        .child(text::line(th, fact, text::UI_STRONG).color(th.ink))
        .child(text::para(th, sentence, text::UI).color(th.ink2))
}

fn plan(s: &State, th: &Theme) -> El {
    let Some(todos) = latest_plan(s) else {
        return placeholder(th, "Plan", th.tr("The agent hasn't made a plan in this thread."));
    };
    const CELLS: usize = 40;
    let done = todos.iter().filter(|t| t.status == TodoStatus::Completed).count();
    let active = (done * CELLS).checked_div(todos.len()).unwrap_or(0);
    let title = s.thread().map_or("Plan", |v| v.thread.title.as_str());
    let meter = row()
        .key("plan-progress")
        .role("img")
        .label(localized!(th, "{done} of {}", "{done} de {}", todos.len()))
        .w_full()
        .gap(3.)
        .children((0..CELLS).map(|i| {
            el().grow(1.)
                .h(12.)
                .fill(if i < active { th.live } else { th.line_strong })
        }));
    let mut list = col()
        .key("plan")
        .w_full()
        .padding(space::X6)
        .grow(1.)
        .scroll(Default::default())
        .child(
            text::para(th, title, ftll_design::theme::brand::PAGE_TITLE)
                .wrap_anywhere()
                .color(th.ink)
                .pb(space::X3),
        )
        .child(meter.mb(18.));
    for (i, todo) in todos.iter().enumerate() {
        let (status, detail) = match todo.status {
            TodoStatus::Completed => (Status::Done, localized!(th, "Completed", "Completada")),
            TodoStatus::InProgress => (Status::Running, th.tr("In progress").into()),
            TodoStatus::Cancelled => (Status::Offline, th.tr("Cancelled").into()),
            TodoStatus::Pending => (Status::Idle, localized!(th, "Waiting", "En espera")),
        };
        list = list.child(
            row()
                .key(format!("plan-{i}"))
                .w_full()
                .min_h(68.)
                .border_sides(glass::TOP, th.line)
                .gap(13.)
                .center_y()
                .child(parts::mark(th, status))
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .gap(3.)
                        .child(
                            text::para(th, todo.content.clone(), text::TURN_TITLE)
                                .wrap_anywhere()
                                .color(th.ink),
                        )
                        .child(text::line(th, detail, text::TURN_DETAIL).color(th.ink3)),
                ),
        );
    }
    list
}

fn mode(th: &Theme, file: usize, split: bool) -> El {
    let next = if split { "Unified" } else { "Split" };
    motion::hover(
        row()
            .key(format!("diff-mode-{file}"))
            .role("button")
            .label(th.tr(next))
            .help(th.tr(next))
            .hit()
            .focusable(true)
            .center_y()
            .gap(7.)
            .px(6.)
            .h(28.)
            .child(
                text::line(
                    th,
                    th.tr(if split { "Split" } else { "Unified" }),
                    brand::geist(13., 400., 20.),
                )
                .color(th.ink2),
            )
            .child(icon::small(&icon::CHEVRON_DOWN, th.ink3)),
        th.hover,
    )
    .on_press(move |s: &mut State| s.set_split(!split))
}

/// Keep the file index bounded even for a very large diff.
fn changed_files(s: &State, th: &Theme) -> El {
    let files = s.git.diff.files();
    let count = files.len();
    let folder = files
        .first()
        .and_then(|f| f.path().rsplit_once('/').map(|(dir, _)| dir))
        .filter(|dir| {
            count <= 12
                && files
                    .iter()
                    .all(|file| file.path().rsplit_once('/').is_some_and(|(d, _)| d == *dir))
        });
    let short = folder.is_some();
    let theme = *th;
    col()
        .key("changed-files")
        .w_full()
        .children(folder.map(|dir| {
            row()
                .h(28.)
                .px(18.)
                .gap(9.)
                .center_y()
                .child(icon::small(&icon::FOLDER, th.ink3))
                .child(
                    text::clipped(th, dir, brand::mono(12., 400., 20.))
                        .color(th.ink3)
                        .shrink(),
                )
        }))
        .child(
            col()
                .w_full()
                .h((count.min(4) as f32) * 32.)
                .scroll(rune::ScrollSpec { stick_bottom: false })
                .child(col().w_full().growth(rune::GrowthSpec::default()).virtual_rows(
                    count,
                    32.,
                    |_: &State, i| format!("changed-{i}").into(),
                    move |s: &State, i| {
                        let th = &theme;
                        let Some(file) = s.git.diff.files().get(i) else {
                            return el();
                        };
                        let path = file.path();
                        let name = if short {
                            path.rsplit('/').next().unwrap_or(path)
                        } else {
                            path
                        };
                        use rune_kit::diff::FileStatus;
                        let letter = match file.status {
                            FileStatus::Added => "A",
                            FileStatus::Deleted => "D",
                            FileStatus::Renamed => "R",
                            FileStatus::Copied => "C",
                            FileStatus::Modified => "M",
                        };
                        let selected = s.git.diff.visible_file() == i;
                        let (adds, dels) = s.git.counts[i];
                        let button = row()
                            .key(format!("diff-file-{i}"))
                            .role("button")
                            .label(path.to_owned())
                            .help(path.to_owned())
                            .focusable(true)
                            .hit()
                            .w_full()
                            .h(32.)
                            .px(18.)
                            .gap(10.)
                            .center_y()
                            .child(icon::small(&icon::FILE_TEXT, brand::palette(th).copper))
                            .child(
                                text::clipped(th, name, brand::geist(13., 450., 20.))
                                    .color(th.ink)
                                    .grow(1.)
                                    .shrink(),
                            )
                            .child(crate::thread::diff::counts(th, adds, dels))
                            .child(
                                text::line(th, letter, brand::mono(12., 400., 20.))
                                    .color(brand::palette(th).copper),
                            )
                            .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                                if i < s.git.diff.files().len() {
                                    s.git.diff.set_collapsed(i, false);
                                    s.git.diff.scroll_to_file(i, tx);
                                }
                            });
                        if selected {
                            button.fill(th.select)
                        } else {
                            motion::hover(button, th.hover)
                        }
                    },
                )),
        )
}

fn scope(s: &State, th: &Theme, choice: &Choice) -> String {
    if s.git.find.is_some() {
        return th.tr("Find in diff").into();
    }
    match choice {
        Choice::Turn(id) => {
            if let Some(v) = s.thread()
                && v.runs.last().is_none_or(|r| &r.id != id)
                && let Some(n) = s.git.chosen_turn
            {
                return localized!(th, "Turn {}", "Turno {}", n + 1);
            }
            localized!(th, "Last turn", "Último turno")
        }
        Choice::Uncommitted => th.tr("Uncommitted").into(),
        Choice::Branch => th.tr("Branch").into(),
        Choice::Commits | Choice::Commit { .. } => th.tr("Commits").into(),
    }
}

fn diff_tab(s: &State, th: &Theme, _width: f32) -> El {
    let choice = s.git_choice();

    let p = brand::palette(th);
    let title = scope(s, th, &choice);
    let picker = motion::hover(
        row()
            .key("diff-turn")
            .role("button")
            .label(title.clone())
            .focusable(true)
            .hit()
            .h(33.)
            .shrink()
            .min_w(0.)
            .center_y()
            .gap(10.)
            .px(6.)
            .child(
                text::clipped(th, title, brand::geist(14., 500., 22.))
                    .color(th.ink)
                    .shrink(),
            )
            .child(icon::small(&icon::CHEVRON_DOWN, th.ink3)),
        th.hover,
    )
    .on_press(State::open_turns_menu);
    let shown = s
        .git
        .shown
        .as_ref()
        .filter(|d| d.files > 0 && !matches!(s.git.load, Load::Failed(_)));
    let has_files = shown.is_some();
    let toolbar = row()
        .key("diff-kind")
        .w_full()
        .h(46.)
        .px(12.)
        .gap(10.)
        .center_y()
        .child(picker)
        .child(el().grow(1.))
        .children(shown.map(|d| {
            let count = match d.files {
                1 => localized!(th, "1 file", "1 archivo"),
                n => localized!(th, "{n} files", "{n} archivos"),
            };
            row()
                .center_y()
                .gap(10.)
                .child(text::line(th, count, brand::geist(13., 400., 20.)).color(th.ink3))
                .child(crate::thread::diff::counts(th, d.additions, d.deletions))
        }));
    let mut tab = col()
        .key("diff-tab")
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .child(toolbar);
    if s.git.find.is_some() && has_files {
        tab = tab.child(find_bar(s, th));
    }
    if let Choice::Commit { sha, subject } = &choice {
        let detail = s
            .git
            .commits
            .iter()
            .flatten()
            .find(|c| &c.sha == sha)
            .map_or_else(
                || sha.chars().take(7).collect(),
                |c| format!("{} · {}", c.short, c.author),
            );
        tab = tab.child(
            row()
                .w_full()
                .h(70.)
                .gap(13.)
                .center_y()
                .border_sides(glass::TOP, p.border)
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .gap(3.)
                        .child(text::clipped(th, subject.clone(), text::TURN_TITLE).color(p.foreground))
                        .child(text::clipped(th, detail, text::TURN_DETAIL).color(p.muted_foreground)),
                )
                .child(
                    theme::button(th, "diff-commits-back", th.tr("All commits"), Tone::Quiet)
                        .on_press(|s: &mut State| s.choose_diff(Choice::Commits)),
                ),
        );
    }
    let Some(shown) = s.git.shown.as_ref().filter(|_| has_files) else {
        return tab.child(content(s, th, &choice));
    };
    let count = if shown.files == 1 {
        localized!(th, "1 file changed", "1 archivo modificado")
    } else {
        localized!(th, "{} files changed", "{} archivos modificados", shown.files)
    };
    let partial = s.git.full_patch.is_some();
    if partial {
        tab = tab.child(
            row()
                .key("diff-preview")
                .w_full()
                .gap(14.)
                .center_y()
                .py(18.)
                .border_sides([1., 0., 1., 0.], p.border)
                .child(parts::lamp(th, parts::Lamp::Signal, 7.))
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .child(text::line(th, count.clone(), text::TURN_TITLE).color(p.foreground))
                        .child(
                            text::para(
                                th,
                                localized!(
                                    th,
                                    "Showing the first 20,000 lines.",
                                    "Se muestran las primeras 20.000 líneas."
                                ),
                                text::TURN_DETAIL,
                            )
                            .color(p.muted_foreground),
                        ),
                )
                .child(
                    theme::button(
                        th,
                        "diff-more",
                        &localized!(th, "Load more", "Cargar más"),
                        Tone::Secondary,
                    )
                    .on_press(|s: &mut State| s.expand_patch()),
                ),
        );
    } else if matches!(choice, Choice::Branch) {
        let target = s
            .git_status()
            .and_then(|st| st.branch.as_deref())
            .unwrap_or(&shown.to);
        tab = tab.child(
            text::clipped(th, format!("{} → {target}", shown.from), brand::CODE)
                .key("diff-sides")
                .color(p.muted_foreground),
        );
    }
    tab = tab.child(changed_files(s, th)).child(content(s, th, &choice));
    if partial {
        return tab;
    }
    if choice == Choice::Uncommitted {
        let commit = s
            .action_facts()
            .is_some_and(|f| !f.busy && f.status.changed() > 0);
        let mut actions = row()
            .key("diff-stat")
            .w_full()
            .center_y()
            .gap(9.)
            .h(54.)
            .px(16.)
            .border_sides(glass::TOP, p.border)
            .child(el().grow(1.));
        let reviewable = shown.files > shown.too_large.len() && (shown.additions > 0 || shown.deletions > 0);
        if reviewable {
            actions = actions
                .child(theme::button(th, "diff-review", th.tr("Review"), Tone::Quiet).on_press_tx(review));
        }
        if commit {
            actions = actions.child(
                theme::button(
                    th,
                    "diff-commit",
                    &localized!(th, "Commit…", "Confirmar…"),
                    Tone::Primary,
                )
                .radius(brand::RADIUS_CARD)
                .min_h(30.)
                .on_press(|s: &mut State| s.git_act(GitAction::Commit)),
            );
        }
        if commit || reviewable {
            return tab.child(actions);
        }
    }
    tab
}

fn review(s: &mut State, tx: &mut Tx) {
    if s.selected
        .as_ref()
        .is_some_and(|thread| !s.scripts.review.of(thread).is_empty())
    {
        s.open_review();
        return;
    }
    let diff = &mut s.git.diff;
    let range = diff
        .selection()
        .or_else(|| diff.cursor().map(|line| LineRange::line(line.file, line.at)))
        .or_else(|| {
            let files = diff.files();
            let start = diff.visible_file().min(files.len());
            (start..files.len()).chain(0..start).find_map(|i| {
                let line = files[i]
                    .hunks
                    .iter()
                    .flat_map(|h| &h.lines)
                    .find(|l| l.kind != LineKind::Context)?;
                let at = if let Some(n) = line.new {
                    LineRef::new(Side::New, n)
                } else {
                    LineRef::new(Side::Old, line.old?)
                };
                Some(LineRange::line(i, at))
            })
        });
    if let Some(range) = range {
        diff.set_collapsed(range.file, false);
        diff.scroll_to_line(range.file, range.end, tx);
        s.review_start(range, tx);
    }
}

fn content(s: &State, th: &Theme, choice: &Choice) -> El {
    let note = |fact: &str, sentence: &str| {
        col()
            .key("diff-note")
            .w_full()
            .padding(space::X5)
            .gap(space::X2)
            .child(text::line(th, fact.to_owned(), text::UI_STRONG).color(th.ink))
            .child(text::para(th, sentence.to_owned(), text::UI).color(th.ink2))
    };
    if let Some(status) = s.git_status()
        && !status.repo
    {
        return note(
            th.tr("Not a git repository"),
            th.tr("This thread's folder isn't in a git repository, so there is nothing to diff."),
        );
    }
    match &s.git.load {
        Load::Failed(message) => return note(th.tr("Couldn't load this diff"), message),
        Load::Idle | Load::Loading if s.git.shown.is_none() && s.git.commits.is_none() => {
            return note(th.tr("Loading"), th.tr("Reading the diff on this machine."));
        }
        Load::Fetching if s.git.shown.is_none() => {
            return note(th.tr("Loading"), th.tr("A large diff is on its way."));
        }
        _ => {}
    }
    if matches!(choice, Choice::Commits) {
        return commits(s, th);
    }
    let Some(shown) = &s.git.shown else {
        return note(th.tr("Loading"), th.tr("Reading the diff on this machine."));
    };
    if shown.files == 0 {
        if choice == &Choice::Uncommitted {
            return col()
                .key("diff-note")
                .w_full()
                .grow(1.)
                .center()
                .gap(9.)
                .child(
                    text::line(
                        th,
                        localized!(th, "No changes", "Sin cambios"),
                        brand::PANEL_TITLE,
                    )
                    .color(th.ink),
                )
                .child(
                    text::para(
                        th,
                        localized!(
                            th,
                            "Your checkout matches HEAD.",
                            "Tu copia de trabajo coincide con HEAD."
                        ),
                        text::ACTIVITY,
                    )
                    .color(th.ink3),
                )
                .children(s.repositories().is_empty().then(|| {
                    theme::button(
                        th,
                        "diff-view-branch",
                        &localized!(th, "View branch diff", "Ver cambios de la rama"),
                        Tone::Secondary,
                    )
                    .mt(9.)
                    .on_press(|s: &mut State| s.choose_diff(Choice::Branch))
                }));
        }
        let sentence = match choice {
            Choice::Turn(_) => th.tr("This turn changed no files."),
            Choice::Branch => th.tr("This branch has no changes from its base."),
            _ => th.tr("No files changed."),
        };
        return text::para(th, sentence, text::UI)
            .key("diff-note")
            .color(th.ink2)
            .padding(space::X5);
    }
    let theme_copy = *th;
    let view = kit::diff_view(th, DIFF, |s: &State| &s.git.diff, |s: &mut State| &mut s.git.diff)
        .code_font(th.text(brand::mono(12., 400., 23.)))
        .fold_row(rune_kit::diff::FoldRow::Summary)
        .header_height(FILE_HEADER_HEIGHT)
        .file_header(move |s: &State, i, collapsed| {
            let file = &s.git.diff.files()[i];
            let th = &theme_copy;
            let path = file.path();
            row()
                .w_full()
                .h_full()
                .center_y()
                .px(14.)
                .gap(12.)
                .border_sides([1., 0., 1., 0.], th.line)
                .child(
                    row()
                        .key(format!("diff-fold-{i}"))
                        .role("button")
                        .label(path.to_owned())
                        .expanded(!collapsed)
                        .focusable(true)
                        .grow(1.)
                        .shrink()
                        .min_w(0.)
                        .center_y()
                        .gap(10.)
                        .h_full()
                        .hit()
                        .on_press(move |s: &mut State| s.git.diff.set_collapsed(i, !collapsed))
                        .child(icon::small(
                            if collapsed {
                                &icon::CHEVRON_RIGHT
                            } else {
                                &icon::CHEVRON_DOWN
                            },
                            th.ink3,
                        ))
                        .child(
                            text::clipped(
                                th,
                                path.rsplit('/').next().unwrap_or(path),
                                brand::geist(13., 500., 21.),
                            )
                            .help(path.to_owned())
                            .color(th.ink)
                            .grow(1.)
                            .shrink(),
                        ),
                )
                .child(mode(th, i, s.git.split()))
                .children([false, true].map(|forward| {
                    let (glyph, label) = if forward {
                        (
                            &icon::CHEVRON_DOWN,
                            localized!(th, "Next change", "Cambio siguiente"),
                        )
                    } else {
                        (
                            &icon::rail::UP,
                            localized!(th, "Previous change", "Cambio anterior"),
                        )
                    };
                    parts::icon_button(th, glyph, &label)
                        .key(format!("hunk-{i}-{forward}"))
                        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                            s.git.diff.next_hunk(forward, tx);
                        })
                }))
        })
        .text_highlights(move |s: &State, file, at| s.git.highlights(&theme_copy, file, at))
        // Projects and scripts: comments on lines, for the composer.
        .on_comment(|s: &mut State, lines, tx: &mut Tx| s.review_start(lines, tx))
        .annotation(move |s: &State, a| crate::scripts::review::annotation(s, &theme_copy, a))
        .focusable(true)
        .scroll_bar(true)
        .build(s, &kit::kit(th));
    let mut out = col().key("diff-content").w_full().grow(1.0).shrink().min_h(0.0);
    if !shown.too_large.is_empty() {
        let n = shown.too_large.len();
        out = out.child(
            text::para(
                th,
                localized!(
                    th,
                    "{n} {} too large to show here.",
                    "{n} {} demasiado grandes para mostrarlos aquí.",
                    if n == 1 {
                        th.tr("file is")
                    } else {
                        th.tr("files are")
                    }
                ),
                text::UI,
            )
            .key("diff-too-large")
            .color(th.ink2)
            .px(space::X4)
            .py(space::X2),
        );
    }
    if s.git.split() {
        out = out.child(
            row().w_full().center_y().gap(14.).children(
                [
                    localized!(th, "Before", "Antes"),
                    localized!(th, "After", "Después"),
                ]
                .map(|name| {
                    text::line(th, name, text::TURN_DETAIL)
                        .color(th.ink3)
                        .grow(1.)
                        .w(0.)
                }),
            ),
        );
    }
    out.child(col().w_full().grow(1.).shrink().min_h(0.).child(view))
}

fn commits(s: &State, th: &Theme) -> El {
    let Some(list) = &s.git.commits else {
        return el();
    };
    if list.is_empty() {
        return col()
            .key("diff-note")
            .w_full()
            .padding(space::X5)
            .child(text::para(th, th.tr("No commits on this branch yet."), text::UI).color(th.ink2));
    }
    let mut rows = col().key("commit-list").w_full();
    for commit in list {
        let choice = Choice::Commit {
            sha: commit.sha.clone(),
            subject: commit.subject.clone(),
        };
        rows = rows.child(
            motion::hover(
                row()
                    .key(format!("commit-{}", commit.short))
                    .role("button")
                    .label(commit.subject.clone())
                    .focusable(true)
                    .hit()
                    .w_full()
                    .h(70.)
                    .px(space::X2)
                    .gap(space::X3)
                    .center_y()
                    .border_sides(glass::BOTTOM, th.line),
                th.hover,
            )
            .child(
                text::clipped(th, commit.subject.clone(), text::TURN_TITLE)
                    .color(th.ink)
                    .grow(1.0)
                    .shrink(),
            )
            .child(
                text::clipped(
                    th,
                    format!("{} · {}", commit.short, commit.author),
                    text::TURN_DETAIL,
                )
                .color(th.ink3)
                .shrink(),
            )
            .on_press(move |s: &mut State| s.choose_diff(choice.clone())),
        );
    }
    col()
        .key("commit-scroll")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(rune::ScrollSpec { stick_bottom: false })
        .child(rows)
}

fn find_bar(s: &State, th: &Theme) -> El {
    let Some(find) = &s.git.find else { return el() };
    let count = match &find.searched {
        Some(_) if find.hits.is_empty() => th.tr("No matches").to_owned(),
        Some(_) => localized!(th, "{} of {}", "{} de {}", find.current + 1, find.hits.len()),
        None => String::new(),
    };
    let field = text_input(&find.query, th.text(text::ACTIVITY))
        .key(FIND_FIELD)
        .label(th.tr("Find in diff"))
        .placeholder(th.tr("Find in diff"), th.ink3)
        .color(th.ink)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(size::CONTROL)
        .px(space::X2)
        .on_edit(|s: &mut State| match &mut s.git.find {
            Some(find) => &mut find.query,
            None => &mut s.git.scratch,
        })
        .single_line()
        .on_input_key(|s: &mut State, key: &rune::KeyEvent, _: &mut Tx| {
            if key.key == rune::Key::Escape {
                s.close_diff_find();
                return true;
            }
            false
        })
        .on_submit(|s: &mut State, tx: &mut Tx| s.diff_find_step(false, tx));
    row()
        .key("diff-find")
        .w_full()
        .center_y()
        .gap(4.)
        .px(8.)
        .h(46.)
        .fill(th.well)
        .border(1., brand::palette(th).input)
        .radius(brand::RADIUS_FIELD)
        .child(field)
        .children(crate::search::clear_button(th, FIND_FIELD, &find.query, |s| {
            if let Some(find) = &mut s.git.find {
                *find = Default::default();
            }
        }))
        .child(
            text::line(th, count, text::TURN_DETAIL)
                .key("diff-find-count")
                .color(th.ink3),
        )
        .child(
            parts::icon_button(th, &icon::ARROW_UP, th.tr("Previous"))
                .key("diff-find-prev")
                .on_press_tx(|s: &mut State, tx: &mut Tx| s.diff_find_step(true, tx)),
        )
        .child(
            parts::icon_button(th, &icon::CHEVRON_DOWN, th.tr("Next"))
                .key("diff-find-next")
                .on_press_tx(|s: &mut State, tx: &mut Tx| s.diff_find_step(false, tx)),
        )
        .child(
            parts::icon_button(th, &icon::X, th.tr("Close"))
                .key("diff-find-close")
                .on_press(|s: &mut State| s.close_diff_find()),
        )
}
