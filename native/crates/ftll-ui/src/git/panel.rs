//! The right panel's tabs: Diff, Terminal, Files and (when the thread has a plan) Plan. The shell
//! around them (head, tab strip, actions) is `crate::panel::shell` on `ftll-design`'s
//! `parts::panel`; this module owns what each tab shows and when the panel docks or floats.
//!
//! The Diff tab draws rune-kit's `DiffView` through `ftll-design`'s bridge: a virtual list of
//! file headers, hunk gaps and lines, so a frame costs what is on screen, never the diff's size.

use crate::i18n::Translate;
use ftll_protocol::{TodoStatus, TurnItemBody};
use rune::{El, Tx, col, el, row, text_input};

use super::{Choice, Load, Tab};
use crate::app::State;
use crate::theme::Status;
use crate::theme::parts::{self, Keys, Tone};
use crate::theme::{self, Theme, glass, kit, motion, radius, size, space, text};

/// The panel's key, for focus checks.
pub const PANEL: &str = "git-panel";
pub const FIND_FIELD: &str = "diff-find-input";
/// The diff view's key.
pub const DIFF: &str = "git-diff";

/// The glass key of the panel when it floats over the main column.
pub const OVERLAY_GLASS: &str = "side-overlay";
/// The main column keeps this much beside a docked panel: the narrowest it still reads at. The
/// conversation narrows and reflows down to it (at 1180 pt the panel docks); below it the panel
/// floats over a scrim instead of covering words.
pub const MAIN_ROOM: f32 = size::MAIN_MIN;

/// How wide the panel docks in a window `width` points wide beside a sidebar `side` points wide
/// (0 while closed), at most `wanted` (the width the user dragged it to), or `None` when it
/// must float. `beside` is what the page itself keeps beside its conversation (a swarm's
/// overview), so the conversation still keeps [`MAIN_ROOM`].
pub fn docked_width(width: f32, side: f32, wanted: f32, beside: f32) -> Option<f32> {
    let room = parts::room_with(width, side);
    let side = if room.sidebar { room.side } else { 0.0 };
    let spare = width - side - beside - MAIN_ROOM;
    (spare >= size::PANEL_MIN).then(|| spare.min(wanted.max(size::PANEL_MIN)))
}

/// How wide the panel docks for this page in a window `window` wide, or `None` when it floats.
pub fn dock(s: &State, window: f32) -> Option<f32> {
    docked_width(
        window,
        s.side_width(),
        s.panel_wanted(),
        crate::hub::beside(s, window),
    )
}

/// The panel docked beside the main column, when open and there is room.
///
/// Motion (A1): it slides in from the trailing edge on GLIDE and back out (under Reduce Motion
/// it fades). The conversation beside it takes its new width at once, as one deliberate cut
/// ([`docking_changed`]): reflowing it a frame at a time would drop the text under every
/// paragraph that wraps a line further, a line at a time, all the way down the transcript.
pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    if !s.git.open || s.selected.is_none() {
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
    let dock_width = if s.git.open && s.selected.is_some() {
        dock(s, window)
    } else {
        None
    };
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
    let open = s.git.open && s.selected.is_some();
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

/// What the head says about the open tab: the diff's file count and line counts.
pub fn stat(s: &State, th: &Theme) -> Option<El> {
    let (Tab::Diff, Some(shown)) = (s.git.tab, &s.git.shown) else {
        return None;
    };
    if shown.files == 0 {
        return None;
    }
    Some(
        row()
            .key("diff-stat")
            .gap(space::X2)
            .mr(space::X1)
            .center_y()
            .child(
                text::line(
                    th,
                    format!(
                        "{} {}",
                        shown.files,
                        th.tr(if shown.files == 1 { "file" } else { "files" })
                    ),
                    text::FIGURE,
                )
                .color(th.ink3),
            )
            .child(crate::thread::diff::counts(th, shown.additions, shown.deletions)),
    )
}

/// The open tab's body.
pub fn body(s: &State, th: &Theme) -> El {
    match s.git.tab {
        Tab::Diff => diff_tab(s, th),
        Tab::Terminal => placeholder(th, "Terminal", th.tr("Terminals for this thread open here.")),
        Tab::Files => placeholder(th, th.tr("Files"), th.tr("This thread's files open here.")),
        Tab::Plan => plan(s, th),
        // Git actions
        Tab::Pr => super::actions_view::tab(s, th),
        // Thread extras (U4)
        Tab::Details => crate::details::body(s, th),
        // Build hosts and device mirrors (F1)
        Tab::Device => crate::fleet::mirror::tab(s, th),
        // Builds (F2)
        Tab::Builds => crate::fleet::view::thread_builds(s, th),
        // Baku (B1)
        Tab::Scene => crate::three_d::view::tab(s, th),
    }
}

/// The tabs this thread has: Plan only once the agent made one.
pub fn tabs(s: &State) -> Vec<Tab> {
    let mut tabs = vec![Tab::Diff, Tab::Terminal, Tab::Files];
    if latest_plan(s).is_some() {
        tabs.push(Tab::Plan);
    }
    // A missing CLI or sign-in has a recovery action in the same tab.
    if s.thread_pr().is_some() || !matches!(s.thread_forge(), ftll_protocol::git::Forge::Unknown) {
        tabs.push(Tab::Pr);
    }
    // Build hosts and device mirrors (F1): while the thread holds a device.
    if s.thread_lease().is_some() {
        tabs.push(Tab::Device);
    }
    // Builds (F2): once the thread has run one.
    if s.thread_has_builds() {
        tabs.push(Tab::Builds);
    }
    // Baku (B1): once its agent built a scene with ftll_3d.
    if s.thread_has_scene() {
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

/// Pill segments that act: `names`, the one at `on` chosen, `pick` run with the index pressed.
fn segments(th: &Theme, key: &str, names: &[&str], on: Option<usize>, pick: fn(&mut State, usize)) -> El {
    let h = size::CONTROL;
    let mut group = row()
        .key(key.to_string())
        .role("radiogroup")
        .h(h)
        .padding(2.0)
        .gap(2.0)
        .radius(radius::pill(h))
        .border(1.0, th.line);
    for (i, name) in names.iter().enumerate() {
        let chosen = on == Some(i);
        let segment = row()
            .key(format!("{key}-{name}"))
            .role("radio")
            .label(name.to_string())
            .a11y_selected(chosen)
            .focusable(true)
            .hit()
            .h_full()
            .px(space::X3)
            .center()
            .radius(radius::pill(h - 4.0));
        let segment = if chosen {
            glass::lit(th, segment)
        } else {
            motion::hover(segment, th.hover)
        };
        group =
            group.child(
                segment
                    .child(
                        text::line(th, *name, if chosen { text::UI_STRONG } else { text::UI })
                            .color(if chosen { th.ink } else { th.ink2 }),
                    )
                    .on_press(move |s: &mut State| pick(s, i)),
            );
    }
    group
}

const KINDS: [&str; 4] = ["Turn", "Uncommitted", "Branch", "Commits"];

fn kind_index(choice: &Choice) -> usize {
    match choice {
        Choice::Turn(_) => 0,
        Choice::Uncommitted => 1,
        Choice::Branch => 2,
        Choice::Commits | Choice::Commit { .. } => 3,
    }
}

fn pick_kind(s: &mut State, i: usize) {
    let choice = match i {
        0 => match s.git_turns().last() {
            Some((run, _)) => Choice::Turn(run.clone()),
            None => return,
        },
        1 => Choice::Uncommitted,
        2 => Choice::Branch,
        _ => Choice::Commits,
    };
    s.choose_diff(choice);
}

fn pick_mode(s: &mut State, i: usize) {
    s.set_split(i == 1);
}

/// Which turn a choice is, counted from 1, of how many.
pub fn turn_number(s: &State, choice: &Choice) -> Option<(usize, usize)> {
    let Choice::Turn(run) = choice else { return None };
    let turns = s.git_turns();
    let at = turns.iter().position(|(r, _)| r == run)?;
    Some((at + 1, turns.len()))
}

fn diff_tab(s: &State, th: &Theme) -> El {
    let choice = s.git_choice();
    let has_turns = !s.git_turns().is_empty();
    let names = KINDS.map(|name| th.tr(name));
    let end = if s.repositories().is_empty() {
        names.len()
    } else {
        2
    };
    let kinds = &names[usize::from(!has_turns)..end];
    let on = kind_index(&choice);
    let on = if has_turns { on } else { on.saturating_sub(1) };
    let kinds_row = segments(
        th,
        "diff-kind",
        kinds,
        Some(on),
        if has_turns {
            pick_kind
        } else {
            |s, i| pick_kind(s, i + 1)
        },
    );
    let mut detail = row().key("diff-detail").w_full().gap(space::X2).center_y();
    if let Some((n, of)) = turn_number(s, &choice) {
        detail = detail.child(
            theme::button(
                th,
                "diff-turn",
                &localized!(th, "Turn {n} of {of}", "Turno {n} de {of}"),
                Tone::Quiet,
            )
            .on_press(|s: &mut State| s.open_turns_menu()),
        );
    }
    if let Choice::Commit { subject, .. } = &choice {
        detail = detail
            .child(
                theme::button(th, "diff-commits-back", th.tr("All commits"), Tone::Quiet)
                    .on_press(|s: &mut State| s.choose_diff(Choice::Commits)),
            )
            .child(
                text::clipped(th, subject.clone(), text::UI)
                    .color(th.ink2)
                    .shrink(),
            );
    }
    let sides = s
        .git
        .shown
        .as_ref()
        .filter(|_| !matches!(choice, Choice::Commits))
        .map(|shown| {
            text::clipped(th, format!("{} → {}", shown.from, shown.to), text::FIGURE)
                .key("diff-sides")
                .color(th.ink3)
                .shrink()
        });
    let sides = row()
        .key("diff-sides-row")
        .w_full()
        .gap(space::X2)
        .center_y()
        .children(sides)
        .child(el().grow(1.0))
        .child(
            theme::button(th, "diff-refresh", th.tr("Refresh"), Tone::Quiet)
                .on_press(|s: &mut State| s.git_reload()),
        );
    detail = detail.child(el().grow(1.0));
    let has_files = !matches!(choice, Choice::Commits) && s.git.shown.as_ref().is_some_and(|d| d.files > 0);
    if has_files {
        detail = detail
            .child(segments(
                th,
                "diff-mode",
                &[th.tr("Unified"), th.tr("Split")],
                Some(usize::from(s.git.split())),
                pick_mode,
            ))
            .child(
                theme::button_keys(th, "diff-find-open", th.tr("Find"), Tone::Quiet, Keys::Text("⌘F"))
                    .on_press_tx(|s: &mut State, tx: &mut Tx| {
                        s.open_diff_find();
                        tx.focus(FIND_FIELD, true);
                    }),
            );
    }
    let toolbar = col()
        .key("diff-toolbar")
        .w_full()
        .px(space::X4)
        .py(space::X2)
        .gap(space::X2)
        .border_sides(glass::BOTTOM, th.line)
        .child(kinds_row)
        .children((has_files || matches!(choice, Choice::Turn(_) | Choice::Commit { .. })).then_some(detail))
        .child(sides);
    let mut tab = col()
        .key("diff-tab")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .child(toolbar);
    if s.git.find.is_some() && has_files {
        tab = tab.child(find_bar(s, th));
    }
    tab.child(content(s, th, &choice))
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
        let sentence = match choice {
            Choice::Turn(_) => th.tr("This turn changed no files."),
            Choice::Uncommitted => th.tr("Everything is committed."),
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
    out.child(col().w_full().grow(1.0).shrink().min_h(0.0).child(view))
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
                    .h(size::ROW)
                    .px(space::X4)
                    .gap(space::X3)
                    .center_y()
                    .border_sides(glass::BOTTOM, th.line),
                th.hover,
            )
            .child(text::line(th, commit.short.clone(), text::CODE).color(th.ink3))
            .child(
                text::clipped(th, commit.subject.clone(), text::UI)
                    .color(th.ink)
                    .grow(1.0)
                    .shrink(),
            )
            .child(text::line(th, commit.author.clone(), text::FIGURE).color(th.ink3))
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
    let field = text_input(&find.query, th.text(text::UI))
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
    col()
        .key("diff-find")
        .w_full()
        .px(space::X4)
        .py(space::X2)
        .gap(space::X1)
        .border_sides(glass::BOTTOM, th.line)
        .child(
            glass::well(th, row().w_full().center_y(), radius::CONTROL)
                .child(field)
                .children(crate::search::clear_button(th, FIND_FIELD, &find.query, |s| {
                    if let Some(find) = &mut s.git.find {
                        *find = Default::default();
                    }
                })),
        )
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(
                    text::line(th, count, text::FIGURE)
                        .key("diff-find-count")
                        .color(th.ink3),
                )
                .child(el().grow(1.0))
                .child(
                    theme::button(th, "diff-find-prev", th.tr("Previous"), Tone::Quiet)
                        .on_press_tx(|s: &mut State, tx: &mut Tx| s.diff_find_step(true, tx)),
                )
                .child(
                    theme::button(th, "diff-find-next", th.tr("Next"), Tone::Quiet)
                        .on_press_tx(|s: &mut State, tx: &mut Tx| s.diff_find_step(false, tx)),
                )
                .child(
                    theme::button(th, "diff-find-close", th.tr("Close"), Tone::Quiet)
                        .on_press(|s: &mut State| s.close_diff_find()),
                ),
        )
}
