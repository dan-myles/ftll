//! What scripts, clones and restores draw: the bar's Scripts control and its menu, the clone
//! dialog, the restore confirmation, and a finished turn's Restore button.

use crate::i18n::Translate;
use ftll_design::theme::brand;
use ftll_protocol::repo::{CloneState, Icon, ScriptRun};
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
/// Rows the restore confirmation lists before it says how many more.
const LISTED: usize = 12;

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
            open: self.scripts.menu,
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
    .on_press(|s: &mut State| s.toggle_scripts_menu());
    if info.open { glass::lit(th, button) } else { button }
}

fn icon_of(i: Icon) -> &'static rune::Icon {
    match i {
        Icon::Play => &icon::TERMINAL,
        Icon::Test => &icon::FILE_SEARCH,
        Icon::Lint => &icon::LIST_FILTER,
        Icon::Configure => &icon::SETTINGS,
        Icon::Build => &icon::WRENCH,
        Icon::Debug => &icon::SEARCH,
    }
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

fn item(th: &Theme, key: String, name: &str, glyph: &'static rune::Icon) -> El {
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
            .radius(brand::RADIUS_CARD),
        p.input,
    )
    .child(icon::icon(glyph, p.muted_foreground))
    .child(
        text::clipped(th, name, brand::geist(14., 450., 21.))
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
    let glyph = icon_of(script.icon);
    if let Some(run) = run.filter(|_| running) {
        let terminal = run.terminal.clone();
        let show = item(th, format!("script-show-{id}"), &script.name, glyph)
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
        let mut action = item(th, format!("script-run-{id}"), &script.name, glyph);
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
            action = action.child(text::line(th, hint, text::FIGURE).color(th.ink3));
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

/// The scripts menu, under the bar control.
fn menu(s: &State, th: &Theme) -> Option<El> {
    if !s.scripts.menu {
        return None;
    }
    let thread = s.selected.as_ref()?;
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
    list = list.child(parts::hairline(th).my(space::X1));
    if listed.is_some_and(|l| l.config.is_some()) {
        list = list.child(
            item(
                th,
                "scripts-edit".into(),
                &localized!(th, "Edit scripts…", "Editar scripts…"),
                &icon::PENCIL,
            )
            .on_press(State::edit_scripts),
        );
    }
    list = list
        .child(item(th, "scripts-pull".into(), th.tr("Pull"), &icon::GIT_BRANCH).on_press(State::pull))
        .children(s.scripts.said.clone().map(|said| {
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
        .anchored_fit(CONTROL.to_owned(), Side::Bottom, Align::End, space::X1)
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

/// The same address field in setup and Add a repo.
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

/// Add a repo, or follow a background clone that was already running.
fn clone_dialog(s: &State, th: &Theme) -> Option<El> {
    let dialog = s.scripts.clone.as_ref()?;
    if let Some(job_id) = &dialog.job {
        return Some(clone_progress(s, th, job_id));
    }
    let field = repo_field(th, &dialog.url)
        .key("clone-url")
        .on_edit(|s: &mut State| match &mut s.scripts.clone {
            Some(dialog) => &mut dialog.url,
            None => &mut s.git.scratch,
        })
        .on_submit(|s: &mut State, _| s.start_clone());
    // The picker: the commander's repositories that match what is typed.
    let typed = dialog.url.text.trim().to_lowercase();
    let mut picker = col().key("clone-repos").w_full().gap(1.0);
    let mut shown = 0;
    for repo in dialog
        .repos
        .iter()
        .filter(|r| typed.is_empty() || r.name.to_lowercase().contains(&typed))
        .take(6)
    {
        shown += 1;
        let url = repo.url.clone();
        picker = picker.child(
            motion::hover(
                row()
                    .key(format!("clone-repo-{}", repo.name))
                    .role("button")
                    .label(repo.name.clone())
                    .focusable(true)
                    .hit()
                    .w_full()
                    .h(size::ROW)
                    .px(space::X2)
                    .gap(space::X2)
                    .center_y()
                    .radius(radius::CONTROL),
                th.hover,
            )
            .child(
                text::clipped(th, repo.name.clone(), text::UI)
                    .color(th.ink)
                    .shrink(),
            )
            .child(
                text::clipped(th, repo.description.clone(), text::UI)
                    .color(th.ink3)
                    .grow(1.0)
                    .shrink(),
            )
            .children(
                repo.private
                    .then(|| text::line(th, th.tr("Private"), text::FIGURE).color(th.ink3)),
            )
            .on_press(move |s: &mut State| s.pick_repo(url.clone())),
        );
    }
    let picker_note = match (dialog.retry_at, &dialog.repos_why, shown) {
        (Some(at), _, _) if at > s.sidebar.now() => Some(localized!(
            th,
            "GitHub limited requests until {}. Paste an address or type owner/name to add a repo now.",
            "GitHub limitó las solicitudes hasta las {}. Pega una dirección o escribe propietario/nombre para añadir un repositorio ahora.",
            crate::sidebar::threads::clock(at)
        )),
        (Some(_), _, _) => Some(localized!(
            th,
            "Reopen this sheet to load the GitHub list, or type owner/name.",
            "Vuelve a abrir este panel para cargar la lista de GitHub o escribe propietario/nombre."
        )),
        (_, Some(why), _) => Some(why.clone()),
        (_, None, 0) if dialog.asking_repos.is_some() => {
            Some(th.tr("Loading GitHub repositories…").to_owned())
        }
        (_, None, 0) if dialog.repos.is_empty() => Some(
            th.tr("No GitHub repositories found. Paste a repository address.")
                .to_owned(),
        ),
        _ => None,
    };
    // Machines, when there is more than one to choose from.
    let machines: Vec<(Option<ftll_protocol::MachineId>, String)> = s
        .store
        .fleet
        .as_ref()
        .map(|fleet| {
            fleet
                .machines
                .iter()
                .filter(|m| m.machine.status == ftll_protocol::machine::MachineStatus::Online)
                .map(|m| (Some(m.machine.id.clone()), m.machine.name.clone()))
                .collect()
        })
        .unwrap_or_default();
    let home = s.store.fleet.as_ref().and_then(|f| f.home.clone());
    let chooser = (machines.len() > 1).then(|| {
        // No choice made: the home machine, where a new project goes by default.
        let on = machines
            .iter()
            .position(|(id, _)| dialog.machine == *id || (dialog.machine.is_none() && *id == home))
            .unwrap_or(0);
        let names: Vec<&str> = machines.iter().map(|(_, name)| name.as_str()).collect();
        let ids: Vec<Option<ftll_protocol::MachineId>> = machines.iter().map(|(id, _)| id.clone()).collect();
        row()
            .key("clone-machines")
            .w_full()
            .gap(space::X3)
            .center_y()
            .child(text::line(th, th.tr("On"), text::UI).color(th.ink2))
            .child(parts::segmented_with(
                th,
                "clone-machine",
                &names,
                on,
                move |s: &mut State, i| s.clone_on(ids[i].clone()),
            ))
    });
    let busy = dialog.starting.is_some();
    let go = parts::Button::new(th.tr("Add repo"))
        .tone(Tone::Primary)
        .keys(Keys::Return)
        .look(if busy {
            Look::Busy
        } else if dialog.url.text.trim().is_empty() {
            Look::Disabled
        } else {
            Look::Rest
        })
        .build(th)
        .key("clone-go")
        .on_press(State::start_clone);
    Some(
        col()
            .key("clone-dialog")
            .role("dialog")
            .label(th.tr("Add a repo"))
            .w(size::DIALOG)
            .gap(space::X3)
            .child(title(th, th.tr("Add a repo")))
            .child(
                text::para(th, where_it_goes(s, th, dialog.machine.as_ref()), text::READ)
                    .key("clone-where")
                    .color(th.ink2),
            )
            .child(field)
            .child(picker)
            .children(picker_note.map(|note| {
                text::para(th, note, text::UI)
                    .key("clone-repos-note")
                    .color(th.ink3)
            }))
            .children(chooser)
            .children(dialog.error.clone().map(|e| failed_line(th, "clone-error", e)))
            .child(
                parts::sheet_actions(th)
                    .child(
                        theme::button_keys(
                            th,
                            "clone-cancel",
                            th.tr("Cancel"),
                            Tone::Quiet,
                            Keys::Text("esc"),
                        )
                        .on_press(State::close_clone),
                    )
                    .child(go),
            ),
    )
}

/// Name the first checkout, even when the commander chose the home machine.
fn where_it_goes(s: &State, th: &Theme, machine: Option<&ftll_protocol::MachineId>) -> String {
    let fleet = s.store.fleet.as_ref();
    let id = machine.cloned().or_else(|| fleet.and_then(|f| f.home.clone()));
    let name = id
        .as_ref()
        .and_then(|id| fleet.and_then(|f| f.machine(id)))
        .map(|m| m.machine.name.clone())
        .or_else(|| id.map(|id| id.to_string()));
    match name {
        Some(name) => localized!(
            th,
            "{name} clones it from the construct's copy. You can start threads on any machine.",
            "{name} lo clona desde la copia del constructo. Puedes iniciar hilos en cualquier equipo."
        ),
        None => th
            .tr("The construct keeps a copy, and any machine can run it.")
            .to_owned(),
    }
}

fn clone_progress(s: &State, th: &Theme, id: &str) -> El {
    let job = s.scripts.followed();
    let name = job
        .and_then(|j| ftll_protocol::repo::repo_name(&j.url))
        .unwrap_or_else(|| th.tr("the repository").into());
    let (state, words) = match job.map(|j| j.state) {
        Some(CloneState::Done) => (Status::Done, localized!(th, "Cloned {name}", "Se clonó {name}")),
        Some(CloneState::Failed) => (
            Status::Failed,
            localized!(th, "Couldn't clone {name}", "No se pudo clonar {name}"),
        ),
        Some(CloneState::Cancelled) => (
            Status::Idle,
            localized!(th, "Stopped cloning {name}", "Se detuvo la clonación de {name}"),
        ),
        _ => (
            Status::Running,
            localized!(th, "Cloning {name}", "Clonando {name}"),
        ),
    };
    let running = job.is_none_or(|j| j.state == CloneState::Running);
    let stage = job.map(|j| th.tr(j.stage.label())).unwrap_or(th.tr("Connecting"));
    let percent = job.and_then(|j| j.percent);
    let progress = percent.map_or(0.0, |p| f32::from(p) / 100.0);
    let mut body = col().key("clone-progress").w_full().gap(space::X3);
    if running {
        body = body
            .child(parts::progress(
                th,
                9101,
                progress,
                job.is_some(),
                s.appearance.pacer.tick(),
            ))
            .child(
                row()
                    .w_full()
                    .gap(space::X2)
                    .child(text::line(th, stage, text::UI).color(th.ink2).grow(1.0))
                    .children(percent.map(|p| text::line(th, format!("{p}%"), text::FIGURE).color(th.ink3))),
            );
    }
    if let Some(job) = job {
        body = body.child(
            text::clipped(th, job.path.clone(), text::CODE)
                .color(th.ink3)
                .w_full(),
        );
        if let Some(error) = &job.error {
            body = body.child(failed_line(th, "clone-failed", error.clone()));
        }
    }
    let buttons = if running {
        vec![
            theme::button(th, "clone-hide", th.tr("Hide"), Tone::Quiet).on_press(State::close_clone),
            theme::button(th, "clone-stop", th.tr("Stop clone"), Tone::Secondary)
                .on_press(State::cancel_clone),
        ]
    } else {
        vec![
            theme::button_keys(
                th,
                "clone-close",
                th.tr("Close"),
                Tone::Secondary,
                Keys::Text("esc"),
            )
            .on_press(State::close_clone),
        ]
    };
    col()
        .key(format!("clone-job-{id}"))
        .role("dialog")
        .label(words.clone())
        .w(size::DIALOG)
        .gap(space::X4)
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, state))
                .child(title(th, words)),
        )
        .child(body)
        .child(parts::sheet_actions(th).children(buttons))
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
    let mut lines = col().key("restore-files").w_full().gap(1.0);
    for file in plan.files.iter().take(LISTED) {
        lines = lines.child(
            row()
                .key(format!("restore-file-{}", file.path))
                .w_full()
                .h(size::TOOL_LINE)
                .gap(space::X2)
                .center_y()
                .child(
                    text::clipped(th, file.path.clone(), text::CODE)
                        .color(th.ink)
                        .grow(1.0)
                        .shrink(),
                )
                .children(
                    file.yours
                        .then(|| text::line(th, th.tr("your edits"), text::FIGURE).color(th.ink2)),
                )
                .child(text::line(th, th.tr(change_word(file.change)), text::FIGURE).color(th.ink3)),
        );
    }
    let left = total.saturating_sub(LISTED);
    if left > 0 {
        lines = lines.child(
            text::line(th, localized!(th, "and {left} more", "y {left} más"), text::UI).color(th.ink3),
        );
    }
    let n = |count: usize, one: &str, many: &str| format!("{count} {}", if count == 1 { one } else { many });
    let mut about = localized!(
        th,
        "{} go back to before this turn.",
        "{} volverán al estado anterior al turno.",
        n(total, th.tr("file"), th.tr("files"))
    );
    if plan.later_turns > 0 {
        about.push_str(&localized!(
            th,
            " Changes from {} after it go too.",
            " También se descartarán los cambios posteriores de {}.",
            n(
                plan.later_turns as usize,
                th.tr("later turn"),
                th.tr("later turns")
            )
        ));
    }
    about.push_str(th.tr(" Your current versions are saved; you can undo this."));
    // Rewind with files (U6)
    if restore.then_edit.is_some() {
        about.push_str(th.tr(
            " Then the conversation goes back to before this message, and its text returns to the field.",
        ));
    }
    // Not a warning: nothing is lost. It says which files hold the user's own edits.
    let yours = (plan.yours > 0).then(|| {
        text::para(
            th,
            localized!(
                th,
                "{} {} your own edits since the last turn ended. {} saved too.",
                "{} {} cambios propios desde que terminó el último turno. {} guardados también.",
                n(plan.yours as usize, th.tr("file"), th.tr("files")),
                if plan.yours == 1 { "has" } else { "have" },
                if plan.yours == 1 {
                    th.tr("It is")
                } else {
                    th.tr("They are")
                },
            ),
            text::UI,
        )
        .key("restore-yours")
        .color(th.ink2)
    });
    let label = localized!(
        th,
        "Restore {}",
        "Restaurar {}",
        n(total, th.tr("file"), th.tr("files"))
    );
    let go = parts::Button::new(label)
        .tone(Tone::Primary)
        .look(if restore.busy() { Look::Busy } else { Look::Rest })
        .build(th)
        .key("restore-yes")
        .on_press(State::confirm_restore);
    Some(
        col()
            .key("restore-dialog")
            .role("dialog")
            .label(th.tr("Restore files to before this turn"))
            .w(size::DIALOG)
            .gap(space::X3)
            .child(title(th, th.tr("Restore files to before this turn?")))
            .child(text::para(th, about, text::READ).color(th.ink2))
            .children(yours)
            .child(lines)
            .child(
                parts::sheet_actions(th)
                    .child(
                        theme::button_keys(
                            th,
                            "restore-cancel",
                            th.tr("Cancel"),
                            Tone::Quiet,
                            Keys::Text("esc"),
                        )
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
    s.scripts.init = None;
    s.close_clone();
    s.close_restore();
}

/// The menu and the dialogs, over the window.
pub fn overlays(s: &State, th: &Theme) -> Vec<El> {
    let mut out: Vec<El> = menu(s, th).into_iter().collect();
    let leaving = s.appearance.blur.holder() == Some(super::GLASS);
    if s.scripts.dialog() || leaving {
        let th = glass::admitted(th, s.scripts.admission);
        let th = &th;
        let content = init_dialog(s, th)
            .or_else(|| clone_dialog(s, th))
            .or_else(|| restore_dialog(s, th));
        out.push(widgets::sheet(
            th,
            "scripts-dialog",
            super::GLASS,
            content,
            close_dialogs,
            State::admit_scripts,
        ));
    }
    out
}

/// Escape closes the menu or a dialog.
pub fn on_key(s: &mut State, key: &rune::KeyEvent, _: &mut Tx) -> bool {
    if s.scripts.menu
        && key.key == rune::Key::Command('r')
        && !key.mods.shift
        && !key.mods.alt
        && let Some(id) = first_manual(s).map(str::to_owned)
    {
        if !s.scripts.acting.values().any(|t| Some(t) == s.selected.as_ref()) {
            s.run_script(&id);
        }
        return true;
    }
    if key.key != rune::Key::Escape {
        return false;
    }
    if s.scripts.menu {
        s.scripts.menu = false;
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
