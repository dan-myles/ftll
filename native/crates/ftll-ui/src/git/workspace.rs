//! The thread's workspace and branch, in its bar: where it works (its project's checkout or a
//! worktree) with a menu to move a new thread elsewhere, and its branch with a picker to switch
//! or make one. The composer will host these once it has a toolbar row; until then the bar does.
//!
//! Also the question a thread's delete asks when only it works in its worktree.

use crate::i18n::Translate;
use rune::{Align, El, Side, Tx, col, el, memo, row, text_input};

use super::{Menu, Picker, Remove};
use crate::app::State;
use crate::theme::glass::{self, Admission, BlurSlot};
use crate::theme::parts::{self, Keys, Tone};
use crate::theme::{self, Theme, icon, motion, radius, size, space, text};
use crate::widgets::{Entry, MenuAt, menu};

/// The glass keys of the bar's floats, for the window's one transient blur.
pub const MENU_GLASS: &str = "git-menu-glass";
pub const PICKER_GLASS: &str = "branch-picker-glass";
pub const DIALOG_GLASS: &str = "worktree-dialog-glass";

const PICKER_WIDTH: f32 = 340.0;
const PICKER_ROWS: f32 = 320.0;

/// What the bar shows of git, hashed into its memo.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BarInfo {
    /// "Local checkout", or the worktree's folder name.
    pub workspace: String,
    pub worktree: bool,
    pub grouped: bool,
    pub branch: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub changed: u32,
    /// Little room: only the branch, and the workspace while it can still change.
    pub compact: bool,
    /// Nothing has been sent in the thread yet, so its workspace can change.
    pub movable: bool,
}

impl State {
    /// What the bar shows, once the thread's status has come and its folder is a repository.
    pub fn git_bar(&self) -> Option<BarInfo> {
        let status = self.git_status()?;
        if !status.repo {
            return None;
        }
        let count = self.repositories().len();
        let workspace = if count > 0 {
            localized!(self, "{count} repositories", "{count} repositorios")
        } else if status.worktree {
            status
                .workspace
                .rsplit('/')
                .next()
                .unwrap_or(&status.workspace)
                .to_owned()
        } else {
            self.tr("Local checkout").to_owned()
        };
        Some(BarInfo {
            workspace,
            worktree: status.worktree,
            grouped: count > 0,
            branch: (count == 0)
                .then(|| {
                    status.branch.clone().or_else(|| {
                        status
                            .head
                            .as_ref()
                            .map(|h| localized!(self, "detached at {h}", "HEAD separado en {h}"))
                    })
                })
                .flatten(),
            ahead: status.ahead,
            behind: status.behind,
            changed: status.changed(),
            compact: false,
            movable: self.workspace_movable(),
        })
    }
}

/// A quiet bar button: a 14 pt icon and its words, washed under the pointer. Mono for a ref.
fn bar_button(
    th: &Theme,
    key: &str,
    label: String,
    glyph: &'static rune::Icon,
    words: &str,
    mono: bool,
) -> El {
    motion::hover(
        row()
            .key(key.to_owned())
            .role("button")
            .label(label)
            .focusable(true)
            .hit()
            .h(size::ICON_BUTTON)
            .px(space::X2)
            .gap(space::X1 + 2.0)
            .center_y()
            .radius(radius::CONTROL),
        th.hover,
    )
    .child(icon::small(glyph, th.ink3))
    .child(
        text::clipped(th, words, if mono { text::CODE } else { text::UI })
            .color(th.ink2)
            .shrink(),
    )
}

/// Where the thread works and its branch, as quiet bar buttons; each opens its float. The diff
/// opens from the bar's panel button and ⌘D.
pub fn control(th: &Theme, info: &BarInfo) -> El {
    // With little room the workspace shows only while it can still change.
    let workspace = (info.movable || info.grouped || !info.compact).then(|| {
        bar_button(
            th,
            "git-workspace",
            localized!(th, "Workspace: {}", "Espacio de trabajo: {}", info.workspace),
            if info.worktree {
                &icon::GIT_FORK
            } else {
                &icon::FOLDER
            },
            &info.workspace,
            info.worktree && !info.grouped,
        )
        .on_press(|s: &mut State| s.open_workspace_menu())
    });
    let mut out = row()
        .key("git-control")
        .gap(0.0)
        .center_y()
        .shrink()
        .min_w(0.0)
        .children(workspace);
    if let Some(branch) = &info.branch {
        out = out.child(
            bar_button(
                th,
                "git-branch",
                localized!(th, "Branch: {branch}", "Rama: {branch}"),
                &icon::GIT_BRANCH,
                branch,
                true,
            )
            .on_press(|s: &mut State| s.open_branch_picker()),
        );
    }
    let mut figures = Vec::new();
    if info.ahead > 0 && !info.compact {
        figures.push(format!("↑{}", info.ahead));
    }
    if info.behind > 0 && !info.compact {
        figures.push(format!("↓{}", info.behind));
    }
    if info.changed > 0 && !info.compact {
        figures.push(localized!(th, "{} changed", "{} con cambios", info.changed));
    }
    if !figures.is_empty() {
        out = out.child(
            text::line(th, figures.join(" "), text::FIGURE)
                .key("git-figures")
                .color(th.ink3)
                .ml(space::X1),
        );
    }
    out
}

fn admit_menu(s: &mut State) {
    BlurSlot::admit(s, MENU_GLASS, |s: &mut State| {
        (&mut s.appearance.blur, &mut s.git.admission.menu)
    });
}

fn admit_picker(s: &mut State) {
    BlurSlot::admit(s, PICKER_GLASS, |s: &mut State| {
        (&mut s.appearance.blur, &mut s.git.admission.picker)
    });
}

fn admit_dialog(s: &mut State) {
    BlurSlot::admit(s, DIALOG_GLASS, |s: &mut State| {
        (&mut s.appearance.blur, &mut s.git.admission.dialog)
    });
}

/// What each of the bar's floats drew with.
#[derive(Debug, Default, Clone, Copy)]
pub struct Admissions {
    pub menu: Admission,
    pub picker: Admission,
    pub dialog: Admission,
    pub panel: Admission,
}

fn close_menu(s: &mut State) {
    s.close_git_menu();
}

/// The bar's floats: the workspace or turn menu, the branch picker, the worktree question.
pub fn overlays(s: &State, th: &Theme, window: (f32, f32)) -> Vec<El> {
    let mut out = Vec::new();
    if let Some(panel) = super::panel::overlay(s, th, window) {
        out.push(panel);
    }
    if let Some(open) = s.git.menu {
        let th = glass::admitted(th, s.git.admission.menu);
        let (entries, anchor) = match open {
            Menu::Workspace => (workspace_entries(s), "git-control"),
            Menu::Turns => (turn_entries(s), "diff-turn"),
        };
        out.push(menu(
            &th,
            MENU_GLASS,
            &MenuAt::Below(anchor.into()),
            entries,
            close_menu,
            admit_menu,
        ));
    }
    if let Some(picker) = &s.git.picker {
        out.push(branch_picker(s, th, picker));
    }
    let leaving = s.appearance.blur.holder() == Some(DIALOG_GLASS);
    if s.git.remove.is_some() || leaving {
        out.push(remove_dialog(s, th));
    }
    out
}

fn workspace_entries(s: &State) -> Vec<Entry<State>> {
    let mut entries = vec![Entry::Heading(s.tr("Workspace").into()), repositories(s)];
    if !s.repositories().is_empty() {
        entries.extend(s.repositories().iter().map(|m| Entry::Heading(m.folder.clone())));
        return entries;
    }
    let status = s.git_status();
    let here = status.map(|st| st.workspace.clone());
    let local = status.is_some_and(|st| !st.worktree);
    if !s.workspace_movable() {
        entries.push(Entry::Heading(
            s.tr("A thread's workspace is set once it has messages. Start a new thread to work elsewhere.")
                .into(),
        ));
        return entries;
    }
    let mark = |on: bool, label: &str| {
        if on {
            format!("{label}  ✓")
        } else {
            label.to_owned()
        }
    };
    entries.push(Entry::item(
        "workspace-local",
        mark(local, s.tr("Current checkout")),
        |s: &mut State, _: &mut Tx| {
            if !s.git_status().is_some_and(|st| !st.worktree) {
                s.move_workspace(ftll_protocol::WorkspaceChoice::Local);
            }
        },
    ));
    entries.push(Entry::item(
        "workspace-new",
        s.tr("New worktree"),
        |s: &mut State, _: &mut Tx| {
            s.move_workspace(ftll_protocol::WorkspaceChoice::NewWorktree { base: None });
        },
    ));
    let project = s.selected_project();
    let listed = project.as_ref().and_then(|p| s.git.worktrees.get(p));
    let others: Vec<_> = listed
        .map(|l| l.iter().filter(|w| !w.main).collect())
        .unwrap_or_default();
    if !others.is_empty() {
        entries.push(Entry::Separator);
        entries.push(Entry::Heading(s.tr("Previous worktrees").into()));
    }
    for (i, w) in others.into_iter().enumerate() {
        let folder = w.path.rsplit('/').next().unwrap_or(&w.path).to_owned();
        let label = match &w.branch {
            Some(branch) => format!("{folder} ({branch})"),
            None => folder,
        };
        let path = w.path.clone();
        let current = here.as_deref() == Some(path.as_str());
        entries.push(Entry::item(
            format!("workspace-reuse-{i}"),
            mark(current, &label),
            move |s: &mut State, _: &mut Tx| {
                if !current {
                    s.move_workspace(ftll_protocol::WorkspaceChoice::Worktree { path: path.clone() });
                }
            },
        ));
    }
    entries
}

fn repositories(s: &State) -> Entry<State> {
    Entry::item(
        "git-repositories",
        localized!(s, "Repositories", "Repositorios"),
        |s: &mut State, _| s.open_repositories(),
    )
}

fn turn_entries(s: &State) -> Vec<Entry<State>> {
    use super::Choice;
    let active = s.git_choice();
    let mut entries = Vec::new();
    for (name, choice) in [
        ("Uncommitted", Choice::Uncommitted),
        ("Branch", Choice::Branch),
        ("Commits", Choice::Commits),
    ] {
        if choice != Choice::Uncommitted && !s.repositories().is_empty() {
            continue;
        }
        let selected =
            choice == active || (choice == Choice::Commits && matches!(active, Choice::Commit { .. }));
        entries.push(
            Entry::item(
                format!("diff-kind-{name}"),
                s.tr(name),
                move |s: &mut State, _| {
                    s.choose_diff(choice.clone());
                },
            )
            .hint(if selected { "✓" } else { "" }),
        );
    }
    entries.push(repositories(s));
    let Some(view) = s.thread().filter(|v| !v.runs.is_empty()) else {
        return entries;
    };
    const PAGE: usize = 7;
    let offset = s.git.turn_offset;
    entries.push(Entry::Separator);
    if offset > 0 {
        entries.push(
            Entry::item(
                "turn-newer",
                localized!(s, "Newer turns", "Turnos posteriores"),
                |s: &mut State, _| {
                    s.git.turn_offset = s.git.turn_offset.saturating_sub(PAGE);
                },
            )
            .keep_open(),
        );
    }
    for (n, run) in view.runs.iter().enumerate().rev().skip(offset).take(PAGE) {
        let choice = Choice::Turn(run.id.clone());
        let mut label = if n + 1 == view.runs.len() {
            localized!(s, "Last turn", "Último turno")
        } else {
            localized!(s, "Turn {}", "Turno {}", n + 1)
        };
        if run.status == ftll_protocol::RunStatus::Running {
            label.push_str(&localized!(s, ", running", ", en curso"));
        }
        let selected = choice == active;
        entries.push(
            Entry::item(format!("turn-{}", n + 1), label, move |s: &mut State, _| {
                s.choose_diff(choice.clone());
            })
            .hint(if selected { "✓" } else { "" }),
        );
    }
    if view.runs.len() > offset + PAGE {
        entries.push(
            Entry::item(
                "turn-older",
                localized!(s, "Older turns", "Turnos anteriores"),
                |s: &mut State, _| {
                    s.git.turn_offset += PAGE;
                },
            )
            .keep_open(),
        );
    }
    entries
}

/// Arrows, Return and Escape in the picker's field drive its list.
fn picker_key(s: &mut State, key: &rune::KeyEvent, _: &mut Tx) -> bool {
    match key.key {
        rune::Key::Down => s.picker_move(1),
        rune::Key::Up => s.picker_move(-1),
        rune::Key::Enter => s.picker_pick(),
        rune::Key::Escape => s.close_branch_picker(),
        _ => return false,
    }
    true
}

/// Whether the picker offers to make a branch named by its query.
pub fn creatable(picker: &Picker) -> bool {
    let query = picker.query.text.trim();
    !query.is_empty() && !picker.refs.iter().any(|r| r.name == query)
}

fn branch_picker(s: &State, th: &Theme, picker: &Picker) -> El {
    let th = glass::admitted(th, s.git.admission.picker);
    let th = &th;
    let field = text_input(&picker.query, th.text(text::UI))
        .key("branch-query")
        .label(th.tr("Find or make a branch"))
        .placeholder(th.tr("Find or make a branch"), th.ink3)
        .color(th.ink)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h(size::CONTROL)
        .px(space::X2)
        .on_edit(|s: &mut State| match &mut s.git.picker {
            Some(picker) => &mut picker.query,
            None => &mut s.git.scratch,
        })
        .single_line()
        .on_input_key(picker_key);
    let version = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (
            &picker.refs,
            picker.cursor,
            picker.failed,
            picker.truncated,
            &picker.answered,
            &picker.query.text,
            theme::key(th),
        )
            .hash(&mut h);
        h.finish()
    };
    let list = memo("branch-list", version, || rows(th, picker));
    glass::menu(
        th,
        col()
            .key(PICKER_GLASS)
            .role("dialog")
            .label(th.tr("Branches"))
            .w(PICKER_WIDTH)
            .padding(space::X1 + 1.0)
            .gap(space::X1),
    )
    .motion(motion::FLOAT_IN)
    .transition(motion::float_in(th))
    .transition_motion(motion::FLOAT_IN, motion::FLOAT_OUT)
    .on_mount(|s: &mut State, _: &mut Tx| admit_picker(s))
    .anchored_fit("git-branch", Side::Bottom, Align::Start, space::X1)
    .raise()
    .modal(true, |s: &mut State| s.close_branch_picker())
    .child(
        glass::well(th, row().key("branch-field").w_full().center_y(), radius::CONTROL)
            .child(field)
            .children(crate::search::clear_button(
                th,
                "branch-query",
                &picker.query,
                |s| {
                    if let Some(picker) = &mut s.git.picker {
                        picker.query = Default::default();
                        picker.cursor = 0;
                    }
                },
            )),
    )
    .child(list)
}

fn rows(th: &Theme, picker: &Picker) -> El {
    let mut list = col().key("branch-list").w_full();
    let stale = picker.answered.as_deref() != Some(picker.query.text.trim());
    if !stale && picker.failed {
        return list.child(
            row()
                .w_full()
                .center_y()
                .gap(space::X2)
                .px(space::X2)
                .child(
                    text::clipped(th, th.tr("Couldn’t load branches."), text::UI)
                        .color(th.ink2)
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    theme::button(th, "branch-retry", th.tr("Try again"), Tone::Quiet).on_press_tx(
                        |s: &mut State, tx: &mut Tx| {
                            s.git_refs();
                            tx.focus("branch-query", false);
                        },
                    ),
                ),
        );
    }
    if stale || (picker.refs.is_empty() && !creatable(picker)) {
        let fact = if stale {
            th.tr("Loading branches")
        } else {
            th.tr("No branches found")
        };
        return list.child(
            text::line(th, fact, text::UI)
                .key("branch-empty")
                .color(th.ink3)
                .px(space::X2 + 2.0)
                .py(space::X2),
        );
    }
    let mut rows = col().key("branch-rows").w_full();
    for (i, r) in picker.refs.iter().enumerate() {
        let mut badges = Vec::new();
        if r.current {
            badges.push(th.tr("current"));
        }
        if r.worktree.is_some() {
            badges.push(th.tr("worktree"));
        }
        if r.remote.is_some() {
            badges.push(th.tr("remote"));
        }
        let name = r.name.clone();
        let item = row()
            .key(format!("branch-{i}"))
            .role("option")
            .label(r.name.clone())
            .a11y_selected(i == picker.cursor)
            .focusable(true)
            .hit()
            .w_full()
            .h(size::ROW)
            .px(space::X2 + 2.0)
            .gap(space::X2)
            .center_y()
            .radius(radius::CONTROL);
        let item = if i == picker.cursor {
            item.fill(th.hover)
        } else {
            motion::hover(item, th.hover)
        };
        rows = rows.child(
            item.child(
                text::clipped(th, r.name.clone(), text::CODE)
                    .color(th.ink)
                    .grow(1.0)
                    .shrink(),
            )
            .child(text::line(th, badges.join(" · "), text::FIGURE).color(th.ink3))
            .on_press(move |s: &mut State| s.switch_branch(name.clone())),
        );
    }
    if creatable(picker) {
        let i = picker.refs.len();
        let name = picker.query.text.trim().to_owned();
        let item = row()
            .key("branch-create")
            .role("option")
            .label(localized!(th, "Create branch {name}", "Crear rama {name}"))
            .a11y_selected(i == picker.cursor)
            .focusable(true)
            .hit()
            .w_full()
            .h(size::ROW)
            .px(space::X2 + 2.0)
            .gap(space::X2)
            .center_y()
            .radius(radius::CONTROL);
        let item = if i == picker.cursor {
            item.fill(th.hover)
        } else {
            motion::hover(item, th.hover)
        };
        rows = rows.child(
            item.child(text::line(th, th.tr("Create branch"), text::UI).color(th.ink2))
                .child(
                    text::clipped(th, name.clone(), text::CODE)
                        .color(th.ink)
                        .grow(1.0)
                        .shrink(),
                )
                .on_press(move |s: &mut State| s.create_branch(name.clone())),
        );
    }
    list = list.child(
        col()
            .key("branch-scroll")
            .w_full()
            .max_h(PICKER_ROWS)
            .scroll(rune::ScrollSpec { stick_bottom: false })
            .child(rows),
    );
    if picker.truncated {
        list = list.child(
            text::line(th, th.tr("Type to narrow the list"), text::FIGURE)
                .key("branch-more")
                .color(th.ink3)
                .px(space::X2 + 2.0)
                .py(space::X1),
        );
    }
    list
}

fn remove_dialog(s: &State, th: &Theme) -> El {
    let th = glass::admitted(th, s.git.admission.dialog);
    let th = &th;
    let panel = s.git.remove.as_ref().map(|remove| {
        let (title, body, actions) = match remove {
            Remove::Ask { path, .. } => (
                th.tr("Delete the worktree too?").to_owned(),
                localized!(
                    th,
                    "This thread is the only one in the worktree at {path}. Its branch stays either way.",
                    "Solo este hilo usa el árbol de trabajo de {path}. La rama se conservará en ambos casos."
                ),
                Some((th.tr("Delete worktree"), false)),
            ),
            Remove::Dirty { path, .. } => (
                th.tr("The worktree has uncommitted changes").to_owned(),
                localized!(
                    th,
                    "Deleting {path} discards them. This can't be undone.",
                    "Al eliminar {path} se perderán. Esta acción no se puede deshacer."
                ),
                Some((th.tr("Discard and delete"), true)),
            ),
            Remove::Removing { path, .. } => (th.tr("Deleting the worktree").to_owned(), path.clone(), None),
        };
        let mut buttons = parts::sheet_actions(th);
        if let Some((yes, _)) = actions {
            buttons = buttons
                .child(
                    theme::button_keys(
                        th,
                        "worktree-cancel",
                        th.tr("Cancel"),
                        Tone::Quiet,
                        Keys::Text("esc"),
                    )
                    .on_press(|s: &mut State| s.cancel_remove()),
                )
                .child(
                    theme::button(th, "worktree-keep", th.tr("Keep worktree"), Tone::Secondary)
                        .on_press(|s: &mut State| s.keep_worktree()),
                )
                .child(
                    theme::button(th, "worktree-delete", yes, Tone::Secondary)
                        .on_press(|s: &mut State| s.delete_worktree()),
                );
        }
        glass::sheet(
            th,
            el().key(DIALOG_GLASS)
                .on_mount(|s: &mut State, _: &mut Tx| admit_dialog(s)),
        )
        .child(
            col()
                .key("worktree-dialog")
                .role("dialog")
                .label(title.clone())
                .w(size::DIALOG)
                .padding(space::X6)
                .gap(space::X3)
                .modal(true, |s: &mut State| s.cancel_remove())
                .child(text::para(th, title, text::TITLE).color(th.ink))
                .child(text::para(th, body, text::READ).color(th.ink2))
                .child(buttons),
        )
    });
    glass::float_layer(th, "worktree-question", panel, |place| {
        place.absolute(0.0, 0.0).w_full().h_full().center()
    })
    .raise()
}
