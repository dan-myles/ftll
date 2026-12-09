//! The right panel: Diff, Terminal, Files and (when the thread has a plan) Plan tabs. The shell
//! is a thin column on `ftll-design`'s `side_pane` and `pane_head`, so the design unit's panel
//! part can replace it without touching the tabs' contents.
//!
//! The Diff tab draws rune-kit's `DiffView` through `ftll-design`'s bridge: a virtual list of
//! file headers, hunk gaps and lines, so a frame costs what is on screen, never the diff's size.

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
/// The main column keeps this much beside a docked panel: below it the transcript's cards clip,
/// so the panel floats over it instead.
pub const MAIN_ROOM: f32 = 600.0;

/// How wide the panel docks in a window `width` points wide, or `None` when it must float.
pub fn docked_width(width: f32) -> Option<f32> {
    let room = parts::room(width);
    let side = if room.sidebar { size::SIDEBAR } else { 0.0 };
    let spare = width - side - MAIN_ROOM;
    (spare >= size::PANEL_MIN).then(|| spare.min(size::PANEL))
}

/// The panel docked beside the main column, when open and there is room.
pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    if !s.git.open || s.selected.is_none() {
        return None;
    }
    let width = docked_width(window.0)?;
    Some(parts::side_pane(th, width, inner(s, th, width)))
}

/// The panel floating over the main column, when open and there is no room to dock. Mounted
/// while its glass leaves too.
pub fn overlay(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    if docked_width(window.0).is_some() {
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
    let tabs = tabs(s);
    let names: Vec<&str> = tabs.iter().map(|t| t.name()).collect();
    let on = tabs.iter().position(|t| *t == s.git.tab).unwrap_or(0);
    let stat = match (s.git.tab, &s.git.shown) {
        (Tab::Diff, Some(shown)) => Some(
            text::line(
                th,
                format!(
                    "{} {}  +{} −{}",
                    shown.files,
                    if shown.files == 1 { "file" } else { "files" },
                    shown.additions,
                    shown.deletions
                ),
                text::FIGURE,
            )
            .key("diff-stat")
            .color(th.ink3),
        ),
        _ => None,
    };
    // The stat and Close take about this much of the head; the tabs fit in the rest.
    let note_width = if stat.is_some() { 210.0 } else { 70.0 };
    let strip = parts::tabs_within(
        th,
        "panel-tabs",
        &names,
        on,
        width - 2.0 * space::X5 - note_width,
        |i, tab| {
            let target = tabs[i];
            tab.on_press(move |s: &mut State| s.git.tab = target)
        },
        |more, _| more,
    );
    let note = row().gap(space::X3).center_y().children(stat).child(
        theme::button(th, "panel-close", "Close", Tone::Quiet).on_press(|s: &mut State| s.git.open = false),
    );
    let body = match s.git.tab {
        Tab::Diff => diff_tab(s, th),
        Tab::Terminal => placeholder(th, "Terminal", "Terminals for this thread open here."),
        Tab::Files => placeholder(th, "Files", "This thread's files open here."),
        Tab::Plan => plan(s, th),
    };
    col()
        .key(PANEL)
        .w_full()
        .h_full()
        .child(parts::pane_head(th, strip, note))
        .child(body)
}

/// The tabs this thread has: Plan only once the agent made one.
fn tabs(s: &State) -> Vec<Tab> {
    let mut tabs = vec![Tab::Diff, Tab::Terminal, Tab::Files];
    if latest_plan(s).is_some() {
        tabs.push(Tab::Plan);
    }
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
        return placeholder(th, "Plan", "The agent hasn't made a plan in this thread.");
    };
    let mut list = col().key("plan").w_full().padding(space::X5).gap(space::X1);
    for (i, todo) in todos.iter().enumerate() {
        let status = match todo.status {
            TodoStatus::Completed => Status::Done,
            TodoStatus::InProgress => Status::Running,
            TodoStatus::Cancelled => Status::Failed,
            TodoStatus::Pending => Status::Idle,
        };
        list = list.child(
            row()
                .key(format!("plan-{i}"))
                .w_full()
                .min_h(size::TOOL_LINE)
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, status))
                .child(
                    text::para(th, todo.content.clone(), text::UI)
                        .color(th.ink)
                        .grow(1.0)
                        .shrink(),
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
    let kinds: &[&str] = if has_turns { &KINDS } else { &KINDS[1..] };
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
            theme::button(th, "diff-turn", &format!("Turn {n} of {of}"), Tone::Quiet)
                .on_press(|s: &mut State| s.open_turns_menu()),
        );
    }
    if let Choice::Commit { subject, .. } = &choice {
        detail = detail
            .child(
                theme::button(th, "diff-commits-back", "All commits", Tone::Quiet)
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
            theme::button(th, "diff-refresh", "Refresh", Tone::Quiet)
                .on_press(|s: &mut State| s.git_reload()),
        );
    detail = detail.child(el().grow(1.0));
    if !matches!(choice, Choice::Commits) {
        detail = detail
            .child(segments(
                th,
                "diff-mode",
                &["Unified", "Split"],
                Some(usize::from(s.git.split())),
                pick_mode,
            ))
            .child(
                theme::button_keys(th, "diff-find-open", "Find", Tone::Quiet, Keys::Text("⌘F")).on_press_tx(
                    |s: &mut State, tx: &mut Tx| {
                        s.open_diff_find();
                        tx.focus(FIND_FIELD, true);
                    },
                ),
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
        .child(detail)
        .child(sides);
    let mut tab = col()
        .key("diff-tab")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .child(toolbar);
    if s.git.find.is_some() && !matches!(choice, Choice::Commits) {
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
            "Not a git repository",
            "This thread's folder isn't in a git repository, so there is nothing to diff.",
        );
    }
    match &s.git.load {
        Load::Failed(message) => return note("Couldn't load this diff", message),
        Load::Idle | Load::Loading if s.git.shown.is_none() && s.git.commits.is_none() => {
            return note("Loading", "Reading the diff on this machine.");
        }
        Load::Fetching if s.git.shown.is_none() => {
            return note("Loading", "A large diff is on its way.");
        }
        _ => {}
    }
    if matches!(choice, Choice::Commits) {
        return commits(s, th);
    }
    let Some(shown) = &s.git.shown else {
        return note("Loading", "Reading the diff on this machine.");
    };
    if shown.files == 0 {
        let sentence = match choice {
            Choice::Turn(_) => "This turn changed no files.",
            Choice::Uncommitted => "Everything is committed.",
            Choice::Branch => "This branch has no changes from its base.",
            _ => "No files changed.",
        };
        return note("No changes", sentence);
    }
    let theme_copy = *th;
    let view = kit::diff_view(th, DIFF, |s: &State| &s.git.diff, |s: &mut State| &mut s.git.diff)
        .text_highlights(move |s: &State, file, at| s.git.highlights(&theme_copy, file, at))
        .focusable(true)
        .scroll_bar(true)
        .build(s, &kit::kit(th));
    let mut out = col().key("diff-content").w_full().grow(1.0).shrink().min_h(0.0);
    if !shown.too_large.is_empty() {
        let n = shown.too_large.len();
        out = out.child(
            text::para(
                th,
                format!(
                    "{n} {} too large to show here.",
                    if n == 1 { "file is" } else { "files are" }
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
            .child(text::para(th, "No commits on this branch yet.", text::UI).color(th.ink2));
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
        Some(_) if find.hits.is_empty() => "No matches".to_owned(),
        Some(_) => format!("{} of {}", find.current + 1, find.hits.len()),
        None => String::new(),
    };
    let field = text_input(&find.query, th.text(text::UI))
        .key(FIND_FIELD)
        .label("Find in diff")
        .placeholder("Find in diff", th.ink3)
        .color(th.ink)
        .w_full()
        .h(size::CONTROL)
        .px(space::X2)
        .on_edit(|s: &mut State| match &mut s.git.find {
            Some(find) => &mut find.query,
            None => &mut s.git.scratch,
        })
        .single_line()
        .on_submit(|s: &mut State, tx: &mut Tx| s.diff_find_step(false, tx));
    col()
        .key("diff-find")
        .w_full()
        .px(space::X4)
        .py(space::X2)
        .gap(space::X1)
        .border_sides(glass::BOTTOM, th.line)
        .child(glass::well(th, row().w_full(), radius::CONTROL).child(field))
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
                    theme::button(th, "diff-find-prev", "Previous", Tone::Quiet)
                        .on_press_tx(|s: &mut State, tx: &mut Tx| s.diff_find_step(true, tx)),
                )
                .child(
                    theme::button(th, "diff-find-next", "Next", Tone::Quiet)
                        .on_press_tx(|s: &mut State, tx: &mut Tx| s.diff_find_step(false, tx)),
                )
                .child(
                    theme::button(th, "diff-find-close", "Close", Tone::Quiet)
                        .on_press(|s: &mut State| s.close_diff_find()),
                ),
        )
}
