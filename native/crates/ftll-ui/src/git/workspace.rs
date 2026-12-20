//! Branch selection in the thread bar, workspace and change summary below the composer.

use crate::i18n::Translate;
use crate::theme::font;
use ftll_design::theme::brand;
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

const PICKER_WIDTH: f32 = 650.0;
const PICKER_ROWS: f32 = 400.0;

/// What the bar shows of git, hashed into its memo.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BarInfo {
    /// "Local checkout", or the worktree's folder name.
    pub workspace: String,
    pub worktree: bool,
    pub grouped: bool,
    pub branch: Option<String>,

    pub changed: u32,
    /// The narrow bar moves the branch below the composer.
    pub compact: bool,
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

            changed: status.changed(),
            compact: false,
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

pub fn control(th: &Theme, info: &BarInfo) -> El {
    let Some(branch) = &info.branch else { return el() };
    bar_button(
        th,
        "git-branch",
        localized!(th, "Branch: {branch}", "Rama: {branch}"),
        &icon::GIT_BRANCH,
        branch,
        true,
    )
    .max_w(200.)
    .shrink()
    .min_w(0.)
    .child(icon::small(&icon::CHEVRON_DOWN, th.ink3))
    .on_press(State::open_branch_picker)
}

pub fn checkout_footer(s: &State, th: &Theme, measure: f32) -> Option<El> {
    let info = s.git_bar()?;
    let p = brand::palette(th);
    let name = if info.worktree && !info.grouped {
        th.tr("Worktree")
    } else {
        &info.workspace
    };
    let workspace = if s.sidebar.compact() && info.branch.is_some() {
        row()
            .shrink()
            .min_w(0.)
            .center_y()
            .child(control(th, &info))
            .child(
                parts::icon_button(th, &icon::FOLDER, &info.workspace)
                    .key("git-workspace")
                    .on_press(State::open_workspace_menu),
            )
    } else {
        bar_button(
            th,
            "git-workspace",
            info.workspace.clone(),
            &icon::GIT_BRANCH,
            name,
            false,
        )
        .on_press(State::open_workspace_menu)
    };
    let mut line = row()
        .key("git-control")
        .h(24.)
        .w_full()
        .max_w(measure)
        .center_y()
        .child(workspace.shrink().min_w(0.))
        .child(el().grow(1.));
    let pr = s.current_thread().and_then(|t| t.pr.as_ref());
    let stats = s.git.shown.as_ref().filter(|d| {
        Some(&d.thread) == s.selected.as_ref()
            && d.kind == ftll_protocol::git::DiffKind::Uncommitted
            && matches!(s.git.load, super::Load::Shown)
            && !s.git.stale
            && !s.git_busy()
            && d.status_at == s.git_status().map(|g| g.at)
    });
    let action = row()
        .key("workspace-changes")
        .role("button")
        .hit()
        .focusable(true)
        .center_y()
        .gap(10.)
        .px(6.)
        .h_full()
        .radius(brand::RADIUS_CARD);
    let label = brand::geist(12., 400., 20.);
    let mono = font::META;
    if info.changed == 0
        && let Some(pr) = pr
    {
        let state = if s.merge_ready() {
            localized!(th, "Ready to merge", "Listo para fusionar")
        } else {
            th.tr(super::actions::state_text(pr.state)).to_owned()
        };
        let number = format!("#{}  {state}", pr.number);
        line = line.child(
            action
                .label(number.clone())
                .child(icon::small(&icon::GIT_PULL_REQUEST, p.sage))
                .child(text::line(th, number, label).color(p.sage))
                .on_press(|s: &mut State| s.toggle_panel(super::Tab::Pr)),
        );
    } else {
        let count = info.changed;
        let words = match (count, stats) {
            (0, _) => localized!(th, "No changes", "Sin cambios"),
            (_, Some(d)) if d.files == 1 => localized!(th, "1 file", "1 archivo"),
            (_, Some(d)) => localized!(th, "{} files", "{} archivos", d.files),
            _ => localized!(th, "{count} changed", "{count} con cambios"),
        };
        let button = action
            .label(words.clone())
            .child(text::line(th, words, label).color(th.ink2))
            .children(stats.filter(|_| count > 0).map(|d| {
                row()
                    .gap(8.)
                    .center_y()
                    .child(text::line(th, format!("+{}", d.additions), mono).color(p.sage))
                    .child(text::line(th, format!("−{}", d.deletions), mono).color(th.fail))
            }))
            .children((count > 0).then(|| icon::small(&icon::PANEL_RIGHT, th.ink3)))
            .on_press(|s: &mut State| {
                s.show_changes(super::Choice::Uncommitted);
            });
        line = line.child(motion::hover(button, th.hover));
    }
    Some(line)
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
    if s.git.menu == Some(Menu::Workspace) && s.workspace_movable() {
        out.push(workspace_choices(s, th, window));
    } else if let Some(open) = s.git.menu {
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
    if s.git.picker.is_some() || s.appearance.blur.holder() == Some(PICKER_GLASS) {
        let th = glass::admitted(th, s.git.admission.picker);
        let panel = s.git.picker.as_ref().map(|picker| {
            let content = if picker.listing() {
                branch_picker(&th, picker, window)
            } else {
                branch_sheet(s, &th, picker, window)
            };
            content
                .key(PICKER_GLASS)
                .on_mount(|s: &mut State, _: &mut Tx| admit_picker(s))
                .modal(true, |s: &mut State| s.close_branch_picker())
        });
        out.push(
            glass::float_layer(&th, "branch-choice", panel, |place| {
                place.absolute(0., 0.).w_full().h_full().center()
            })
            .raise(),
        );
    }
    let leaving = s.appearance.blur.holder() == Some(DIALOG_GLASS);
    if s.git.remove.is_some() || leaving {
        out.push(remove_dialog(s, th, window));
    }
    out
}

fn workspace_entries(s: &State) -> Vec<Entry<State>> {
    let mut entries = vec![Entry::Heading(s.tr("Workspace").into()), repositories(s)];
    entries.push(Entry::item(
        "worktree-open",
        localized!(s, "Open folder", "Abrir carpeta"),
        |s: &mut State, _| {
            if !s.git.open || s.git.tab != super::Tab::Files {
                s.toggle_panel(super::Tab::Files);
            }
        },
    ));
    if !s.repositories().is_empty() {
        entries.extend(s.repositories().iter().map(|m| Entry::Heading(m.folder.clone())));
        return entries;
    }
    let reason = if !s.plain_draft()
        && s.thread()
            .is_some_and(|t| t.runs.is_empty() && t.items.is_empty())
    {
        localized!(
            s,
            "Remove the attached context before moving this draft.",
            "Quita el contexto adjunto antes de mover este borrador."
        )
    } else {
        s.tr("A thread's workspace is set once it has messages. Start a new thread to work elsewhere.")
            .into()
    };
    entries.push(Entry::Heading(reason));
    entries
}

fn workspace_choices(s: &State, th: &Theme, window: (f32, f32)) -> El {
    use ftll_protocol::WorkspaceChoice;
    let th = &glass::admitted(th, s.git.admission.menu);
    let main = s.git.worktrees.iter().find(|w| w.main);
    let status = s.git_status();
    let local = status.is_some_and(|st| !st.worktree);
    let base = main
        .and_then(|w| w.branch.as_deref())
        .or_else(|| status.filter(|_| local)?.branch.as_deref())
        .unwrap_or("HEAD");
    let path = main
        .map(|w| w.path.as_str())
        .or_else(|| status.filter(|_| local).map(|st| st.workspace.as_str()))
        .unwrap_or("");
    let mut list = col()
        .w_full()
        .child(heading(th, &localized!(th, "New thread", "Hilo nuevo")))
        .child(
            option(
                th,
                "workspace-new",
                th.tr("New worktree"),
                &localized!(th, "Start from {base}", "Partir de {base}"),
                &icon::GIT_FORK,
                false,
            )
            .on_press(|s: &mut State| s.move_workspace(WorkspaceChoice::NewWorktree { base: None })),
        )
        .child(
            option(
                th,
                "workspace-local",
                th.tr("Local checkout"),
                path,
                &icon::FOLDER,
                local,
            )
            .on_press(move |s: &mut State| {
                if local {
                    close_menu(s)
                } else {
                    s.move_workspace(WorkspaceChoice::Local)
                }
            }),
        );
    for (i, w) in s.git.worktrees.iter().filter(|w| !w.main).enumerate() {
        let path = w.path.clone();
        let current = status.is_some_and(|st| st.workspace == path);
        list = list.child(
            option(
                th,
                &format!("workspace-reuse-{i}"),
                &localized!(th, "Existing worktree", "Árbol de trabajo existente"),
                w.branch.as_deref().unwrap_or(&path),
                &icon::GIT_FORK,
                current,
            )
            .on_press(move |s: &mut State| {
                if current {
                    close_menu(s)
                } else {
                    s.move_workspace(WorkspaceChoice::Worktree { path: path.clone() })
                }
            }),
        );
    }
    list = list.child(
        option(
            th,
            "git-repositories",
            &localized!(th, "Repositories", "Repositorios"),
            "",
            &icon::FOLDER,
            false,
        )
        .on_press(|s: &mut State| s.open_repositories()),
    );
    glass::menu(
        th,
        col()
            .key(MENU_GLASS)
            .role("menu")
            .w(440_f32.min(window.0 - 32.))
            .padding(12.),
    )
    .child(
        col()
            .key("workspace-choices")
            .w_full()
            .max_h((window.1 - 140.).min(470.))
            .scroll(rune::ScrollSpec { stick_bottom: false })
            .child(list),
    )
    .motion(motion::FLOAT_IN)
    .transition(motion::float_in(th))
    .transition_motion(motion::FLOAT_IN, motion::FLOAT_OUT)
    .on_mount(|s: &mut State, _: &mut Tx| admit_menu(s))
    .anchored_fit("git-control", Side::Top, Align::Start, space::X1)
    .raise()
    .modal(true, close_menu)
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

fn heading(th: &Theme, label: &str) -> El {
    text::line(th, label, text::TIME)
        .color(th.ink2)
        .px(10.)
        .pt(12.)
        .pb(6.)
}

fn option(
    th: &Theme,
    key: &str,
    label: &str,
    detail: &str,
    glyph: &'static rune::Icon,
    selected: bool,
) -> El {
    let p = brand::palette(th);
    let item = row()
        .key(key.to_owned())
        .role("option")
        .label(label)
        .a11y_selected(selected)
        .focusable(true)
        .hit()
        .w_full()
        .px(12.)
        .py(10.)
        .gap(12.)
        .center_y()
        .radius(brand::RADIUS_CARD);
    let item = if selected {
        item.fill(p.input)
    } else {
        motion::hover(item, p.input)
    };
    item.child(icon::small(glyph, p.muted_foreground)).child(
        col()
            .gap(1.)
            .grow(1.)
            .shrink()
            .min_w(0.)
            .child(text::clipped(th, label, text::TURN_TITLE).color(p.foreground))
            .children(
                (!detail.is_empty())
                    .then(|| text::clipped(th, detail, text::TURN_DETAIL).color(p.muted_foreground)),
            ),
    )
}

fn picker_key(s: &mut State, key: &rune::KeyEvent, tx: &mut Tx) -> bool {
    match key.key {
        rune::Key::Down => s.picker_move(1, tx),
        rune::Key::Up => s.picker_move(-1, tx),
        rune::Key::Enter => s.picker_pick(),
        rune::Key::Escape => s.close_branch_picker(),
        _ => return false,
    }
    true
}

fn branch_picker(th: &Theme, picker: &Picker, window: (f32, f32)) -> El {
    let p = brand::palette(th);
    let prompt = if picker.choosing_base {
        localized!(th, "Start from", "Partir de")
    } else {
        localized!(th, "Find a branch", "Buscar una rama")
    };
    let field = text_input(&picker.query, th.text(text::REPLY))
        .key("branch-query")
        .label(prompt.clone())
        .placeholder(prompt, th.ink3)
        .color(th.ink)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .h(44.)
        .py(10.5)
        .on_edit(|s: &mut State| match &mut s.git.picker {
            Some(p) => &mut p.query,
            None => &mut s.git.scratch,
        })
        .single_line()
        .on_mount(|_: &mut State, tx: &mut Tx| tx.focus("branch-query", false))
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
            picker.choosing_base,
            theme::key(th),
        )
            .hash(&mut h);
        h.finish()
    };
    glass::menu(
        th,
        col()
            .role("dialog")
            .label(th.tr("Branches"))
            .w(PICKER_WIDTH.min(window.0 - 40.))
            .padding(16.),
    )
    .child(
        row()
            .key("branch-field")
            .w_full()
            .center_y()
            .gap(12.)
            .h(46.)
            .px(14.)
            .fill(p.well)
            .border(1., p.input)
            .radius(brand::RADIUS_FIELD)
            .child(icon::small(&icon::SEARCH, th.ink2))
            .child(field)
            .children(crate::search::clear_button(
                th,
                "branch-query",
                &picker.query,
                |s| {
                    if let Some(p) = &mut s.git.picker {
                        p.query = Default::default();
                        p.cursor = 0;
                    }
                },
            ))
            .child(text::line(th, "Esc", text::TURN_META).color(th.ink2)),
    )
    .child(
        col()
            .key("branch-scroll")
            .w_full()
            .max_h(PICKER_ROWS.min((window.1 - 210.).max(70.)))
            .scroll(rune::ScrollSpec { stick_bottom: false })
            .child(memo("branch-list", version, || rows(th, picker))),
    )
    .children(create_row(th, picker))
    .child(
        row()
            .w_full()
            .center_y()
            .gap(12.)
            .mt(9.)
            .pt(12.)
            .px(10.)
            .border_sides(glass::TOP, p.border)
            .child(
                text::line(th, localized!(th, "↑ ↓ Navigate", "↑ ↓ Navegar"), text::TURN_META).color(th.ink2),
            )
            .child(text::line(th, localized!(th, "↵ Open", "↵ Abrir"), text::TURN_META).color(th.ink2)),
    )
}

fn branch_detail(th: &Theme, r: &ftll_protocol::git::GitRef) -> String {
    if r.current {
        return localized!(th, "Current worktree", "Árbol de trabajo actual");
    }
    if let Some(path) = &r.worktree {
        return localized!(th, "Checked out in {path}", "En uso en {path}");
    }
    let Some(t) = r.tracking else {
        return r
            .upstream
            .clone()
            .or_else(|| r.remote.clone())
            .unwrap_or_default();
    };
    let (a, b) = (t.ahead, t.behind);
    match (a, b) {
        (0, 0) => localized!(th, "Up to date", "Al día"),
        (1, 0) => localized!(th, "1 commit ahead", "1 commit por delante"),
        (_, 0) => localized!(th, "{a} commits ahead", "{a} commits por delante"),
        (0, 1) => localized!(th, "1 commit behind", "1 commit por detrás"),
        (0, _) => localized!(th, "{b} commits behind", "{b} commits por detrás"),
        _ => localized!(th, "{a} ahead, {b} behind", "{a} por delante, {b} por detrás"),
    }
}

fn create_row(th: &Theme, picker: &Picker) -> Option<El> {
    if picker.creatable() && !picker.failed && picker.answered.as_deref() == Some(picker.query.text.trim()) {
        let name = picker.query.text.trim();
        let label = if name.is_empty() {
            localized!(th, "Create branch…", "Crear rama…")
        } else {
            localized!(th, "Create branch {name}", "Crear rama {name}")
        };
        Some(
            option(
                th,
                "branch-create",
                &label,
                "",
                &icon::PLUS,
                picker.cursor == picker.refs.len(),
            )
            .on_press(|s: &mut State| s.begin_branch()),
        )
    } else {
        None
    }
}

fn rows(th: &Theme, picker: &Picker) -> El {
    let mut list = col().key("branch-rows").w_full();
    if picker.answered.as_deref() != Some(picker.query.text.trim()) {
        return list.child(
            text::line(th, th.tr("Loading branches"), text::ACTIVITY)
                .key("branch-empty")
                .color(th.ink2)
                .padding(12.),
        );
    }
    if picker.failed {
        return list.child(
            row()
                .w_full()
                .center_y()
                .padding(12.)
                .gap(8.)
                .child(
                    text::clipped(th, th.tr("Couldn’t load branches."), text::ACTIVITY)
                        .color(th.ink2)
                        .grow(1.)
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
    let mut remote = None;
    for (i, r) in picker.refs.iter().enumerate() {
        let group = r.remote.is_some();
        if remote != Some(group) {
            list = list.child(heading(th, if group { th.tr("Remote") } else { th.tr("Local") }));
            remote = Some(group);
        }
        list = list.child(
            option(
                th,
                &format!("branch-{i}"),
                &r.name,
                &branch_detail(th, r),
                &icon::GIT_BRANCH,
                i == picker.cursor,
            )
            .children(r.current.then(|| icon::small(&icon::CHECK, th.ink)))
            .on_press(move |s: &mut State| s.select_ref(i)),
        );
    }
    if !picker.creatable() && picker.refs.is_empty() {
        list = list.child(heading(th, th.tr("No branches found")));
    }
    if picker.truncated {
        list = list.child(heading(th, th.tr("Type to narrow the list")).key("branch-more"));
    }
    list
}

pub(crate) fn check(th: &Theme, key: &str, label: &str, checked: bool) -> El {
    let p = brand::palette(th);
    let mut square = row()
        .w(16.)
        .h(16.)
        .center()
        .radius(radius::CHECKBOX)
        .border(1., p.input);
    if checked {
        square = square
            .fill(p.foreground)
            .child(icon::small(&icon::CHECK, p.background));
    }
    row()
        .key(key.to_owned())
        .role("checkbox")
        .checked(checked)
        .label(label)
        .focusable(true)
        .hit()
        .center_y()
        .gap(10.)
        .child(square)
        .child(
            text::para(th, label, text::ACTIVITY)
                .wrap_anywhere()
                .color(p.foreground)
                .shrink(),
        )
}

pub(crate) fn footer(th: &Theme) -> El {
    row()
        .w_full()
        .border_sides(glass::TOP, th.line)
        .gap(9.)
        .pt(18.)
        .center_y()
        .child(el().grow(1.))
}

fn sheet(th: &Theme, window: (f32, f32), key: &str, title: &str) -> El {
    col()
        .key(key.to_owned())
        .role("dialog")
        .label(title)
        .w(568_f32.min(window.0 - 40.))
        .padding(28.)
        .gap(21.)
        .child(text::para(th, title, text::IMAGE_TITLE).color(th.ink))
}

fn branch_sheet(s: &State, th: &Theme, picker: &Picker, window: (f32, f32)) -> El {
    let p = brand::palette(th);
    let cancel = theme::button(th, "branch-cancel", th.tr("Cancel"), Tone::Quiet)
        .on_press(|s: &mut State| s.close_branch_picker());
    let branch = s
        .git_status()
        .and_then(|st| st.branch.as_deref())
        .unwrap_or("HEAD");
    let (mut body, action, label) = if let Some(target) = &picker.blocked {
        let title = localized!(th, "Couldn’t switch branches", "No se pudo cambiar de rama");
        let reason = match picker.edits.files.first() {
            Some((path, ..)) if picker.edits.count == 1 => localized!(
                th,
                "You have local edits to {path}. Commit or stash them before switching to {target}.",
                "Hay cambios locales en {path}. Confírmalos o guárdalos antes de cambiar a {target}."
            ),
            _ => localized!(
                th,
                "Commit or stash your local edits before switching to {target}.",
                "Confirma o guarda los cambios locales antes de cambiar a {target}."
            ),
        };
        let body = sheet(th, window, "branch-conflict", &title)
            .child(text::para(th, reason, text::REPLY).color(p.foreground))
            .child(
                row()
                    .center_y()
                    .gap(8.)
                    .child(icon::small(&icon::GIT_BRANCH, th.ink2))
                    .child(text::clipped(th, branch, brand::CODE).color(th.ink).shrink()),
            );
        (
            body,
            "branch-review",
            localized!(th, "Review changes", "Revisar cambios"),
        )
    } else {
        let draft = picker.draft.as_ref().expect("creating a branch");
        let title = localized!(th, "Create branch", "Crear rama");
        let name = localized!(th, "Branch name", "Nombre de la rama");
        let start = localized!(th, "Start from", "Partir de");
        let well = || {
            row()
                .w_full()
                .h(44.)
                .px(14.)
                .center_y()
                .gap(12.)
                .fill(p.well)
                .border(1., p.input)
                .radius(brand::RADIUS_FIELD)
        };
        let field = text_input(&draft.name, th.text(text::ACTIVITY.mono()))
            .key("branch-name")
            .label(name.clone())
            .color(th.ink)
            .grow(1.)
            .shrink()
            .min_w(0.)
            .h(42.)
            .py(10.5)
            .single_line()
            .on_edit(
                |s: &mut State| match s.git.picker.as_mut().and_then(|p| p.draft.as_mut()) {
                    Some(d) => &mut d.name,
                    None => &mut s.git.scratch,
                },
            )
            .on_mount(|_: &mut State, tx: &mut Tx| tx.focus("branch-name", false))
            .on_input_key(picker_key);
        let body = sheet(th, window, "branch-form", &title)
            .child(
                col()
                    .gap(8.)
                    .child(text::line(th, name, text::LIST_STRONG).color(th.ink))
                    .child(well().child(field)),
            )
            .child(
                col()
                    .gap(8.)
                    .child(text::line(th, start.clone(), text::LIST_STRONG).color(th.ink))
                    .child(
                        well()
                            .key("branch-base")
                            .role("button")
                            .label(start)
                            .hit()
                            .focusable(true)
                            .child(
                                text::clipped(th, draft.from.as_deref().unwrap_or(branch), text::ACTIVITY)
                                    .color(th.ink)
                                    .grow(1.)
                                    .shrink(),
                            )
                            .child(icon::small(&icon::CHEVRON_DOWN, th.ink2))
                            .on_press(|s: &mut State| s.choose_base()),
                    ),
            )
            .child(
                check(
                    th,
                    "branch-switch",
                    &localized!(th, "Switch to the new branch", "Cambiar a la rama nueva"),
                    draft.switch,
                )
                .on_press(|s: &mut State| {
                    if let Some(d) = s.git.picker.as_mut().and_then(|p| p.draft.as_mut()) {
                        d.switch = !d.switch;
                    }
                }),
            );
        (body, "branch-confirm", title)
    };
    let disabled = picker.checkout.is_some()
        || (picker.blocked.is_none()
            && picker
                .draft
                .as_ref()
                .is_some_and(|d| d.name.text.trim().is_empty()));
    body = body.child(
        footer(th).child(cancel).child(
            theme::button_keys(th, action, &label, Tone::Primary, Keys::Return)
                .disabled(disabled)
                .on_press(|s: &mut State| s.picker_pick()),
        ),
    );
    glass::sheet(th, el()).child(body)
}

fn remove_dialog(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let th = &glass::admitted(th, s.git.admission.dialog);
    let panel = s.git.remove.as_ref().map(|remove| {
        let body = match remove {
            Remove::Ask { path, .. } => remove_question(s, th, window, path),
            Remove::Removing { path, .. } => worktree_sheet(th, window, th.tr("Deleting the worktree"))
                .child(text::clipped(th, path, brand::CODE).color(th.ink2)),
            Remove::Dirty { .. } => dirty_worktree(s, th, window),
        };
        glass::sheet(
            th,
            el().key(DIALOG_GLASS)
                .on_mount(|s: &mut State, _: &mut Tx| admit_dialog(s)),
        )
        .child(body)
    });
    glass::float_layer(th, "worktree-question", panel, |place| {
        place.absolute(0., 0.).w_full().h_full().center()
    })
    .raise()
}

fn worktree_sheet(th: &Theme, window: (f32, f32), title: &str) -> El {
    sheet(th, window, "worktree-dialog", title).modal(true, |s: &mut State| s.cancel_remove())
}

fn cancel_remove(th: &Theme) -> El {
    theme::button(th, "worktree-cancel", th.tr("Cancel"), Tone::Quiet).on_press(State::cancel_remove)
}

fn remove_question(s: &State, th: &Theme, window: (f32, f32), path: &str) -> El {
    let p = brand::palette(th);
    let title = localized!(th, "Remove this worktree?", "¿Eliminar este árbol de trabajo?");
    let body = localized!(
        th,
        "This is the only thread using the worktree. Choose whether to keep the folder when you delete the thread.",
        "Solo este hilo usa el árbol de trabajo. Elige si quieres conservar la carpeta al eliminar el hilo."
    );
    let toggle = localized!(
        th,
        "Remove the worktree too",
        "Eliminar también el árbol de trabajo"
    );
    let key = if s.git.remove_folder {
        "worktree-delete"
    } else {
        "worktree-keep"
    };
    let confirm = theme::button_keys(th, key, th.tr("Delete thread"), Tone::Primary, Keys::Return)
        .on_press(State::confirm_worktree);
    worktree_sheet(th, window, &title)
        .child(text::para(th, body, text::REPLY).color(p.foreground))
        .child(
            col()
                .w_full()
                .fill(p.well)
                .border(1., p.border)
                .radius(brand::RADIUS_FIELD)
                .py(14.)
                .px(16.)
                .child(text::clipped(th, path, brand::CODE).color(p.foreground)),
        )
        .child(
            check(th, "worktree-toggle", &toggle, s.git.remove_folder)
                .on_press(|s: &mut State| s.git.remove_folder = !s.git.remove_folder),
        )
        .child(footer(th).child(cancel_remove(th)).child(confirm))
}

fn dirty_worktree(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let p = brand::palette(th);
    let title = localized!(th, "Keep local changes?", "¿Conservar los cambios locales?");
    let edits = &s.git.remove_edits;
    let count = match edits.count {
        0 => localized!(
            th,
            "This worktree has uncommitted changes",
            "Hay cambios sin confirmar"
        ),
        1 => localized!(
            th,
            "1 file has uncommitted changes",
            "1 archivo tiene cambios sin confirmar"
        ),
        n => localized!(
            th,
            "{n} files have uncommitted changes",
            "{n} archivos tienen cambios sin confirmar"
        ),
    };
    let warning = localized!(
        th,
        "Removing the worktree will discard these edits.",
        "Si eliminas el árbol de trabajo, se perderán estos cambios."
    );
    let mut files = col().w_full();
    for (i, (path, adds, dels)) in edits.files.iter().enumerate() {
        files = files.child(
            row()
                .key(format!("worktree-edit-{i}"))
                .w_full()
                .h(70.)
                .border_sides(glass::TOP, p.border)
                .gap(10.)
                .center_y()
                .child(
                    text::clipped(th, path, text::TURN_TITLE)
                        .color(p.foreground)
                        .grow(1.)
                        .shrink(),
                )
                .child(text::line(th, format!("+{adds}"), brand::CODE).color(p.live))
                .child(text::line(th, format!("−{dels}"), brand::CODE).color(p.destructive)),
        );
    }
    if edits.count > edits.files.len() {
        let n = edits.count - edits.files.len();
        files = files.child(heading(th, &localized!(th, "{n} more files", "{n} archivos más")));
    }
    let changed = (!edits.files.is_empty()).then(|| {
        col()
            .key("worktree-edits")
            .w_full()
            .max_h((window.1 - 340.).clamp(70., 280.))
            .scroll(rune::ScrollSpec { stick_bottom: false })
            .child(files)
    });
    let discard = theme::button(
        th,
        "worktree-delete",
        th.tr("Discard and delete"),
        Tone::Destructive,
    )
    .on_press(State::delete_worktree);
    let keep = theme::button_keys(
        th,
        "worktree-keep",
        th.tr("Keep worktree"),
        Tone::Primary,
        Keys::Return,
    )
    .on_press(State::keep_worktree);
    worktree_sheet(th, window, &title)
        .child(
            row()
                .w_full()
                .border_sides(glass::TOP, p.border)
                .gap(14.)
                .pt(18.)
                .child(parts::lamp(th, parts::Lamp::Signal, 7.))
                .child(
                    col()
                        .gap(3.)
                        .shrink()
                        .child(text::para(th, count, text::TURN_TITLE).color(p.foreground))
                        .child(text::para(th, warning, text::ACTIVITY).color(p.muted_foreground)),
                ),
        )
        .children(changed)
        .child(footer(th).child(discard).child(cancel_remove(th)).child(keep))
}
