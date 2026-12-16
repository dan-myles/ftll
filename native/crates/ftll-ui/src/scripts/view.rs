//! What scripts, clones and restores draw: the bar's Scripts control and its menu, the clone
//! dialog, the restore confirmation, and a finished turn's Restore button.

use crate::i18n::Translate;
use ftll_design::theme::brand;
use ftll_protocol::repo::{CloneState, ScriptRun};
use ftll_protocol::terminal::Status as RunStatus;
use ftll_protocol::{Run, RunId};
use rune::{Align, El, Side, Tx, col, row, text_input};

use crate::app::State;
use crate::theme::parts::{self, Keys, Look, Tone};
use crate::theme::{self, Status, Theme, glass, icon, motion, radius, size, space, text};
use crate::widgets;

/// The bar control's key: the menu opens under it.
pub const CONTROL: &str = "scripts-control";
const MENU_WIDTH: f32 = 256.;

/// What the bar control shows, hashed into the bar's memo.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ScriptsInfo {
    pub running: usize,
    /// The lowest port a running script listens on.
    pub port: Option<u16>,
    pub open: bool,
}

impl State {
    /// The control, when the selected thread's repository names scripts.
    pub fn scripts_bar(&self) -> Option<ScriptsInfo> {
        let thread = self.selected.as_ref()?;
        let listed = self.scripts.listed.get(thread)?;
        let any = listed.config.as_ref().is_some_and(|c| !c.scripts.is_empty());
        if !any && listed.runs.is_empty() {
            return None;
        }
        let running: Vec<&ScriptRun> = self.scripts.running(thread).collect();
        Some(ScriptsInfo {
            running: running.len(),
            port: running.iter().flat_map(|r| r.ports.iter().copied()).min(),
            open: self.scripts.menu.as_ref().is_some_and(|m| m.project.is_none()),
        })
    }
}

/// The bar's Scripts control: a terminal glyph and "Scripts", or what runs and where.
pub fn control(th: &Theme, info: &ScriptsInfo) -> El {
    let label = match (info.running, info.port) {
        (0, _) => "Scripts".to_owned(),
        (_, Some(port)) => format!(":{port}"),
        (n, None) => localized!(th, "{n} running", "{n} en ejecución"),
    };
    let button = motion::hover(
        row()
            .key(CONTROL)
            .role("button")
            .label(th.tr("Project scripts"))
            .focusable(true)
            .hit()
            .h(size::CONTROL)
            .px(space::X2)
            .gap(space::X1 + 2.0)
            .center_y()
            .radius(radius::CONTROL),
        th.hover,
    )
    .children((info.running > 0).then(|| parts::mark(th, Status::Running)))
    .child(icon::small(&icon::TERMINAL, th.ink2))
    .child(text::line(th, label, text::UI).color(th.ink2))
    .on_press(|s: &mut State| s.open_scripts_menu(None));
    if info.open { glass::lit(th, button) } else { button }
}

/// A link that opens `url` in the browser.
fn link(th: &Theme, key: String, label: String, url: String) -> El {
    let language = th.language;
    parts::link_chip(th, &label, true)
        .key(key)
        .label(localized!(language, "Open {url}", "Abrir {url}"))
        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
            if tx.open_url(&url).is_err() {
                s.scripts.said = Some(localized!(
                    language,
                    "Couldn't open {url}",
                    "No se pudo abrir {url}"
                ));
            }
        })
}

fn item(th: &Theme, key: String, name: &str) -> El {
    let p = brand::palette(th);
    motion::hover(
        row()
            .key(key)
            .role("menuitem")
            .label(name.to_owned())
            .hit()
            .focusable(true)
            .w_full()
            .h(34.)
            .px(11.)
            .gap(space::X3)
            .center_y()
            .radius(radius::EXCERPT),
        p.input,
    )
    .child(
        text::clipped(th, name, text::SCRIPT_MENU)
            .color(p.foreground)
            .grow(1.)
            .shrink()
            .min_w(0.),
    )
}

fn first_manual(s: &State) -> Option<&str> {
    let listed = s.scripts.listed.get(s.selected.as_ref()?)?;
    listed
        .config
        .as_ref()?
        .scripts
        .iter()
        .find(|script| !script.run_on_worktree_create && !script.run_on_settle)
        .map(|script| script.id.as_str())
}

fn script_row(
    th: &Theme,
    script: &ftll_protocol::repo::Script,
    run: Option<&ScriptRun>,
    shortcut: bool,
) -> El {
    let id = script.id.clone();
    let running = run.is_some_and(|r| r.status == RunStatus::Running);
    let mut group = col().key(format!("script-{id}")).w_full();
    if let Some(run) = run.filter(|_| running) {
        let terminal = run.terminal.clone();
        let show = item(th, format!("script-show-{id}"), &script.name)
            .help(script.command.clone())
            .shrink()
            .min_w(0.)
            .on_press_tx(move |s: &mut State, tx: &mut Tx| s.show_script(&terminal, tx));
        let stop = id.clone();
        group = group.child(
            row().w_full().center_y().child(show).child(
                theme::button(th, &format!("script-stop-{id}"), th.tr("Stop"), Tone::Quiet)
                    .on_press(move |s: &mut State| s.stop_script(&stop)),
            ),
        );
    } else {
        let mut action = item(th, format!("script-run-{id}"), &script.name).help(script.command.clone());
        if let Some(RunStatus::Exited { code }) = run.map(|r| r.status) {
            let note = match code {
                Some(0) => th.tr("Finished").to_owned(),
                Some(code) => localized!(th, "Exited {code}", "Terminó con código {code}"),
                None => th.tr("Stopped").to_owned(),
            };
            action = action.child(text::line(th, note, text::FIGURE).color(th.ink3));
        } else if shortcut {
            let hint = if cfg!(target_os = "macos") {
                "⌘ R"
            } else {
                "Ctrl R"
            };
            action = action
                .child(text::line(th, hint, text::TURN_META).color(brand::palette(th).muted_foreground));
        }
        return group.child(action.on_press(move |s: &mut State| s.run_script(&id)));
    }
    let mut links = row()
        .key(format!("script-links-{id}"))
        .gap(space::X1)
        .wrap()
        .w_full();
    if let Some(run) = run.filter(|_| running) {
        for port in &run.ports {
            links = links.child(link(
                th,
                format!("script-port-{id}-{port}"),
                format!("localhost:{port}"),
                format!("http://localhost:{port}"),
            ));
        }
        // A preview at one of those ports is that link already.
        if let Some(url) = &run.preview_url
            && !run
                .ports
                .iter()
                .any(|p| url.trim_end_matches('/').ends_with(&format!(":{p}")))
        {
            links = links.child(link(
                th,
                format!("script-preview-{id}"),
                th.tr("Preview").into(),
                url.clone(),
            ));
        }
    }
    group.child(links)
}

/// Open by the selected project or under the thread bar control.
fn menu(s: &State, th: &Theme) -> Option<El> {
    let menu = s.scripts.menu.as_ref()?;
    let thread = s.selected.as_ref().filter(|t| *t == &menu.thread)?;
    let listed = s.scripts.listed.get(thread);
    let mut list = col()
        .key("scripts-list")
        .w_full()
        .max_h(size::MENU)
        .scroll(Default::default())
        .gap(1.);
    match listed {
        None => {
            list = list.child(
                text::para(th, th.tr("Reading this repository's scripts."), text::UI)
                    .color(th.ink3)
                    .px(space::X2)
                    .py(space::X2),
            );
        }
        Some(listed) => {
            if let Some(config) = &listed.config {
                let first = first_manual(s);
                for script in &config.scripts {
                    let run = listed.runs.iter().find(|r| r.script == script.id);
                    list = list.child(script_row(th, script, run, first == Some(script.id.as_str())));
                    if !listed.trusted {
                        list = list.child(
                            text::para(th, script.command.clone(), brand::CODE)
                                .wrap_anywhere()
                                .color(th.ink2)
                                .px(space::X2),
                        );
                    }
                }
                for skipped in &config.skipped {
                    list = list.child(
                        text::para(th, skipped.clone(), text::UI)
                            .color(th.ink3)
                            .px(space::X2),
                    );
                }
                if !listed.trusted {
                    list = list.child(
                        text::para(
                            th,
                            th.tr("These come from the repository. They run once you trust this folder; Run asks."),
                            text::UI,
                        )
                        .key("scripts-untrusted")
                        .color(th.ink3)
                        .px(space::X2)
                        .py(space::X1),
                    );
                }
            } else {
                let words = listed
                    .error
                    .clone()
                    .unwrap_or_else(|| th.tr("This repository has no ftll.json. Add one at its root to name scripts; FTLL reads T3 Code's t3.json too.").into());
                list = list.child(
                    text::para(th, words, text::UI)
                        .color(th.ink2)
                        .px(space::X2)
                        .py(space::X2),
                );
            }
        }
    }
    if listed.is_some_and(|l| l.config.is_some()) {
        list = list.child(parts::hairline(th));
        list = list.child(
            item(
                th,
                "scripts-edit".into(),
                &localized!(th, "Edit scripts…", "Editar scripts…"),
            )
            .on_press(State::edit_scripts),
        );
    }
    let (anchor, align) = if let Some(project) = &menu.project {
        (format!("project-menu-{project}"), Align::Start)
    } else {
        list = list.child(item(th, "scripts-pull".into(), th.tr("Pull")).on_press(State::pull));
        (CONTROL.to_owned(), Align::End)
    };
    list = list.children(s.scripts.said.clone().map(|said| {
        text::para(th, said, text::UI)
            .key("scripts-said")
            .color(th.ink2)
            .px(space::X2)
            .py(space::X1)
    }));
    Some(
        glass::menu(
            th,
            col().key("scripts-menu").role("menu").w(MENU_WIDTH).padding(6.),
        )
        .motion(motion::FLOAT_IN)
        .transition(motion::float_in(th))
        .transition_motion(motion::FLOAT_IN, motion::FLOAT_OUT)
        .radius(brand::RADIUS_CARD)
        .anchored_fit(anchor, Side::Bottom, align, space::X1)
        .raise()
        .modal(true, State::close_scripts_menu)
        .child(list),
    )
}

fn title(th: &Theme, words: impl Into<String>) -> El {
    text::para(th, words, text::TITLE).color(th.ink)
}

fn failed_line(th: &Theme, key: &str, message: String) -> El {
    row()
        .key(key.to_owned())
        .w_full()
        .gap(space::X2)
        .center_y()
        .child(parts::mark(th, Status::Failed))
        .child(text::para(th, message, text::UI).color(th.ink).grow(1.0).shrink())
}

/// The address field in setup and repository initialization.
pub(crate) fn repo_field(th: &Theme, edit: &rune::TextEdit) -> El {
    text_input(edit, th.text(text::CODE))
        .label(th.tr("Repository"))
        .placeholder(th.tr("https://github.com/owner/name or owner/name"), th.ink3)
        .color(th.ink)
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .radius(radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line_strong)
        .single_line()
}

mod checkout;
mod picker;

/// Add a repo, or follow a background clone that was already running.
fn clone_dialog(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    let dialog = s.scripts.clone.as_ref()?;
    if let Some(job_id) = &dialog.job {
        return Some(checkout::progress(s, th, job_id, window));
    }
    if dialog.destination.is_some() {
        return Some(checkout::destination(s, th, dialog, window));
    }
    Some(picker::sheet(s, th, dialog, window))
}

fn change_word(change: ftll_protocol::git::FileChange) -> &'static str {
    use ftll_protocol::git::FileChange as F;
    match change {
        F::Added => "brought back",
        F::Deleted => "removed",
        _ => "restored",
    }
}

/// The restore confirmation: every file that changes, and plainly whose work goes.
fn restore_dialog(s: &State, th: &Theme) -> Option<El> {
    let restore = s.scripts.restore.as_ref()?;
    if let Some(error) = &restore.error {
        return Some(
            col()
                .key("restore-dialog")
                .role("dialog")
                .label(th.tr("Restore files"))
                .w(size::DIALOG)
                .gap(space::X3)
                .child(title(th, th.tr("Couldn't restore these files")))
                .child(failed_line(th, "restore-error", error.clone()))
                .child(
                    parts::sheet_actions(th).child(
                        theme::button_keys(
                            th,
                            "restore-close",
                            th.tr("Close"),
                            Tone::Secondary,
                            Keys::Text("esc"),
                        )
                        .on_press(State::close_restore),
                    ),
                ),
        );
    }
    let plan = restore.plan.as_ref()?;
    let total = plan.files.len() + plan.more as usize;
    if total == 0 {
        return Some(
            col()
                .key("restore-dialog")
                .role("dialog")
                .label(th.tr("Restore files"))
                .w(size::DIALOG)
                .gap(space::X3)
                .child(title(th, th.tr("Nothing to restore")))
                .child(
                    text::para(
                        th,
                        th.tr("The files are already as they were before this turn."),
                        text::READ,
                    )
                    .color(th.ink2),
                )
                .child(
                    parts::sheet_actions(th).child(
                        theme::button_keys(
                            th,
                            "restore-close",
                            th.tr("Close"),
                            Tone::Secondary,
                            Keys::Text("esc"),
                        )
                        .on_press(State::close_restore),
                    ),
                ),
        );
    }
    use crate::git::workspace::{check, footer};
    let mut lines = col().w_full().gap(13.);
    for file in &plan.files {
        let path = file.path.clone();
        let label = if file.yours {
            localized!(th, "{path} · Your edits", "{path} · Tus cambios")
        } else {
            path.clone()
        };
        let checked = !restore.excluded.contains(&path);
        lines = lines.child(
            check(th, &format!("restore-file-{path}"), &label, checked)
                .label(format!("{label}, {}", th.tr(change_word(file.change))))
                .on_press(move |s: &mut State| {
                    if let Some(r) = &mut s.scripts.restore
                        && !r.busy()
                        && !r.excluded.remove(&path)
                    {
                        r.excluded.insert(path.clone());
                    }
                }),
        );
    }
    let count = plan.files.len().saturating_sub(restore.excluded.len());
    let heading = localized!(
        th,
        "Restore before this turn?",
        "¿Restaurar al estado anterior al turno?"
    );
    let mut panel = col()
        .key("restore-dialog")
        .role("dialog")
        .label(heading.clone())
        .w(512.)
        .gap(21.)
        .child(text::para(th, heading, text::IMAGE_TITLE).color(th.ink));
    if let Some(file) = plan.files.iter().find(|f| f.yours) {
        let path = &file.path;
        let note = if plan.yours == 1 {
            localized!(
                th,
                "Restoring {path} will replace your changes.",
                "Restaurar {path} reemplazará tus cambios."
            )
        } else {
            localized!(
                th,
                "{} files include edits you made after the last turn.",
                "{} archivos tienen cambios tuyos posteriores al último turno.",
                plan.yours
            )
        };
        panel = panel.child(
            row()
                .key("restore-yours")
                .w_full()
                .gap(14.)
                .py(18.)
                .border_sides([1., 0., 1., 0.], th.line)
                .child(parts::lamp(th, parts::Lamp::Signal, 7.))
                .child(
                    col()
                        .gap(3.)
                        .shrink()
                        .child(
                            text::para(
                                th,
                                localized!(
                                    th,
                                    "Your edits overlap this turn",
                                    "Tus cambios coinciden con este turno"
                                ),
                                text::TURN_TITLE,
                            )
                            .color(th.ink),
                        )
                        .child(text::para(th, note, text::ACTIVITY).color(th.ink2)),
                ),
        );
    }
    if plan.later_turns > 0 {
        panel = panel.child(
            text::para(
                th,
                localized!(
                    th,
                    "Selected files will also lose changes from later turns.",
                    "Los archivos seleccionados también perderán los cambios de turnos posteriores."
                ),
                text::ACTIVITY,
            )
            .color(th.ink2),
        );
    }
    if restore.then_edit.is_some() {
        panel=panel.child(text::para(th,th.tr(" Then the conversation goes back to before this message, and its text returns to the field.").trim(),text::ACTIVITY).color(th.ink2));
    }
    if plan.more > 0 {
        lines = lines.child(
            text::para(
                th,
                localized!(
                    th,
                    "{} more files will stay unchanged.",
                    "Otros {} archivos no cambiarán.",
                    plan.more
                ),
                text::ACTIVITY,
            )
            .color(th.ink2),
        );
    }
    let label = if count == 1 {
        localized!(th, "Restore 1 file", "Restaurar 1 archivo")
    } else {
        localized!(th, "Restore {count} files", "Restaurar {count} archivos")
    };
    let look = if restore.busy() {
        Look::Busy
    } else if count == 0 {
        Look::Disabled
    } else {
        Look::Rest
    };
    let go = parts::Button::new(label)
        .tone(Tone::Primary)
        .keys(Keys::Return)
        .look(look)
        .build(th)
        .key("restore-yes")
        .on_press(State::confirm_restore);
    Some(
        panel
            .child(
                col()
                    .key("restore-files")
                    .w_full()
                    .max_h(190.)
                    .scroll(rune::ScrollSpec { stick_bottom: false })
                    .child(lines),
            )
            .child(
                footer(th)
                    .child(
                        theme::button(th, "restore-cancel", th.tr("Cancel"), Tone::Quiet)
                            .on_press(State::close_restore),
                    )
                    .child(go),
            ),
    )
}

fn init_dialog(s: &State, th: &Theme) -> Option<El> {
    let init = s.scripts.init.as_ref()?;
    let project = s.store.shell.projects.iter().find(|p| p.id == init.project)?;
    let name = &project.name;
    let busy = init.request.is_some();
    let make = localized!(th, "Make it a repo", "Crear repositorio");
    let explanation = localized!(
        th,
        "Initialize Git in {name} to start new threads. Other machines can clone it once you push to the origin.",
        "Inicializa Git en {name} para iniciar hilos. Otros equipos podrán clonarlo cuando subas los cambios al origen."
    );
    let field = repo_field(th, &init.remote)
        .key("init-remote")
        .disabled(busy)
        .on_edit(|s: &mut State| match &mut s.scripts.init {
            Some(init) => &mut init.remote,
            None => &mut s.git.scratch,
        })
        .on_submit(|s: &mut State, _| s.confirm_init());
    let cancel = theme::button_keys(th, "init-cancel", th.tr("Cancel"), Tone::Quiet, Keys::Text("esc"))
        .on_press(close_dialogs);
    let go = parts::Button::new(make.clone())
        .tone(Tone::Primary)
        .keys(Keys::Return)
        .look(if busy { Look::Busy } else { Look::Rest })
        .build(th)
        .key("init-go")
        .on_press(State::confirm_init);
    Some(
        col()
            .key("init-dialog")
            .role("dialog")
            .label(make)
            .w(size::DIALOG)
            .gap(space::X3)
            .child(title(
                th,
                localized!(th, "Not a git repo", "No es un repositorio Git"),
            ))
            .child(
                text::para(th, explanation, text::READ)
                    .color(th.ink2)
                    .wrap_anywhere(),
            )
            .child(text::caption(
                th,
                localized!(th, "Origin (optional)", "Origen (opcional)"),
            ))
            .child(field)
            .children(init.error.clone().map(|e| failed_line(th, "init-error", e)))
            .child(parts::sheet_actions(th).child(cancel).child(go)),
    )
}

fn close_dialogs(s: &mut State) {
    s.close_review();
    s.scripts.init = None;
    s.close_clone();
    s.close_restore();
}

/// The menu and the dialogs, over the window.
pub fn overlays(s: &State, th: &Theme, window: (f32, f32)) -> Vec<El> {
    let mut out: Vec<El> = menu(s, th).into_iter().collect();
    let leaving = s.appearance.blur.holder() == Some(super::GLASS);
    if s.scripts.dialog() || leaving {
        let th = glass::admitted(th, s.scripts.admission);
        let th = &th;
        let content = init_dialog(s, th)
            .or_else(|| clone_dialog(s, th, window))
            .or_else(|| restore_dialog(s, th))
            .or_else(|| super::review::comments(s, th));
        out.push(widgets::sheet_with(
            th,
            "scripts-dialog",
            super::GLASS,
            content,
            close_dialogs,
            State::admit_scripts,
            if s.scripts.clone.is_some() {
                glass::dialog
            } else {
                glass::sheet
            },
        ));
    }
    out
}

/// Escape closes the menu or a dialog.
pub fn on_key(s: &mut State, key: &rune::KeyEvent, _: &mut Tx) -> bool {
    if key.key == rune::Key::Enter && key.mods.cmd && s.scripts.review.sheet.is_some() {
        s.send_review();
        return true;
    }
    if key.key == rune::Key::Enter
        && s.scripts
            .restore
            .as_ref()
            .is_some_and(|r| r.plan.is_some() && r.error.is_none())
    {
        s.confirm_restore();
        return true;
    }
    if key.key == rune::Key::Enter && s.scripts.clone.as_ref().is_some_and(|d| d.job.is_some()) {
        s.close_clone();
        return true;
    }
    if s.scripts
        .menu
        .as_ref()
        .is_some_and(|m| s.selected.as_ref() == Some(&m.thread))
        && key.key == rune::Key::Command('r')
        && key.mods.cmd
        && !key.mods.shift
        && !key.mods.alt
        && let Some(id) = first_manual(s).map(str::to_owned)
    {
        let running = s
            .selected
            .as_ref()
            .is_some_and(|thread| s.scripts.running(thread).any(|run| run.script == id));
        if !running && !s.scripts.acting.values().any(|t| Some(t) == s.selected.as_ref()) {
            s.run_script(&id);
        }
        return true;
    }
    if key.key != rune::Key::Escape {
        return false;
    }
    if let Some(dialog) = &mut s.scripts.clone
        && dialog.machines_open
    {
        dialog.machines_open = false;
        return true;
    }
    if s.scripts.menu.is_some() {
        s.close_scripts_menu();
        return true;
    }
    if s.scripts.dialog() {
        close_dialogs(s);
        return true;
    }
    false
}

/// A finished turn's Restore: what restoring its files would change, to confirm.
pub fn restore_button(th: &Theme, run: &Run) -> El {
    let id: RunId = run.id.clone();
    parts::icon_button_at(
        th,
        &icon::UNDO_2,
        th.tr("Restore files to before this turn"),
        size::CHIP,
    )
    .key(format!("restore-{}", run.id))
    .on_press(move |s: &mut State| s.review_restore(id.clone()))
}

/// A restore's notice: Undo restore, naming the versions it saved.
pub fn undo_restore(th: &Theme, thread: &ftll_protocol::ThreadId, notice: &str) -> Option<El> {
    let kept = ftll_protocol::repo::restore_ref(notice)?.to_owned();
    let thread = thread.clone();
    Some(
        theme::button(th, &format!("undo-{kept}"), th.tr("Undo restore"), Tone::Quiet)
            .on_press(move |s: &mut State| s.undo_restore(thread.clone(), kept.clone())),
    )
}
