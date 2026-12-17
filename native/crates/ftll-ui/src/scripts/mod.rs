//! A project's own scripts, cloning a repository, restoring a turn's files, and review comments
//! on diff lines, all through the commander: nothing here touches a machine.
//!
//! - **Scripts.** The thread's bar shows a Scripts control when its repository names scripts
//!   (`ftll.json`, or T3 Code's `t3.json`). Its menu runs and stops them, shows the ports a
//!   running one listens on as links and opens the config in Files. A script uses the thread's
//!   terminal (`script-<id>`), so the Terminal tab shows it. The list is asked when a thread opens, and
//!   again every second only while its menu is open or one of its scripts runs.
//! - **Add a repo.** Pick a repository from the commander's GitHub list or enter its address.
//!   The commander clones it onto the chosen machine. The app also follows any background clone
//!   jobs the machines report when it connects.
//! - **Restore.** A finished turn's Restore asks the machine what restoring its files would
//!   change and shows it in a confirmation that says plainly which files hold work no turn made;
//!   the restore names the plan, so files that changed since are refused rather than lost.
//! - **Review comments** ([`review`]): select diff lines, comment, and the comments ride the next
//!   message as context, shown as a chip in the composer until then.
//!
//! Every answer is bound to the request (and thread) that asked; any other is dropped.

use crate::i18n::Translate;
pub mod keys;
pub mod review;
pub(crate) mod running;
pub mod scenes;
pub mod view;

use std::collections::HashMap;

use ftll_client::Update;
use ftll_protocol::repo::{self, CloneJob, CloneState, HostRepo, RestorePlan, ScriptRun, Scripts};
use ftll_protocol::terminal::Status;
use ftll_protocol::{Command, MachineId, ProjectId, Reply, RequestId, RunId, ThreadId};
use rune::{TextEdit, Tx};

use crate::app::State;
use crate::theme::glass;

/// How often a thread's scripts are asked again while its menu is open or one runs, in seconds.
const SCRIPTS_EVERY: f64 = 1.0;
/// How often clones are asked again while one runs, in seconds.
const CLONES_EVERY: f64 = 0.5;
/// The glass key of the clone dialog and the restore confirmation, for the window's blur.
pub const GLASS: &str = "scripts-glass";

/// Scripts belong to a thread's checkout, even when opened from the project heading.
struct Menu {
    thread: ThreadId,
    project: Option<ProjectId>,
}

/// What the app knows and is doing about scripts, clones, restores and review comments.
#[derive(Default)]
pub struct ScriptsUi {
    /// Each thread's scripts, as the machine last listed them.
    pub listed: HashMap<ThreadId, Scripts>,
    /// The listing on its way, for which thread.
    listing: Option<(RequestId, ThreadId)>,
    /// Which thread's scripts were last asked, and when, on the app clock.
    pub(crate) asked: Option<(ThreadId, f64)>,
    menu: Option<Menu>,
    /// Edit only the viewer opened by the menu, once its read finishes.
    editing: Option<(ThreadId, u64)>,
    /// Runs, stops and pulls on their way, by request: the thread they were for.
    acting: HashMap<RequestId, ThreadId>,
    /// What the last action said, under the scripts in the menu.
    pub said: Option<String>,
    pub clone: Option<CloneDialog>,
    init: Option<Init>,
    /// Clones the machines reported, running first.
    pub clones: Vec<CloneJob>,
    clones_asking: Option<RequestId>,
    clones_at: Option<f64>,
    /// Asked once per connection.
    clones_known: bool,
    pub restore: Option<Restore>,
    /// An undo of a restore on its way.
    undoing: Option<RequestId>,
    pub review: review::Review,
    /// The dialogs' glass admission into the window's blur.
    pub admission: glass::Admission,
    /// The clock, for polls.
    now: f64,
}

/// Make a migrated folder a repository on its original machine.
struct Init {
    project: ftll_protocol::ProjectId,
    remote: TextEdit,
    request: Option<RequestId>,
    error: Option<String>,
}

/// The clone dialog.
#[derive(Default)]
pub struct CloneDialog {
    /// The two tabs keep independent drafts. Only the visible one can start a clone.
    pub url: TextEdit,
    /// Present on the destination sheet. Blank uses the remote machine's default.
    destination: Option<TextEdit>,
    machines_open: bool,
    stopping: Option<RequestId>,
    github: bool,
    query: TextEdit,
    picked: Option<String>,
    /// The machine it runs on; `None` is the home machine.
    pub machine: Option<MachineId>,
    pub repos: Vec<HostRepo>,
    /// Why the commander could not list repositories.
    pub repos_why: Option<String>,
    /// GitHub paused the list. The address field still works.
    retry_at: Option<ftll_protocol::Millis>,
    asking_repos: Option<RequestId>,
    starting: Option<RequestId>,
    /// An existing background clone job, if this is its progress sheet.
    pub job: Option<String>,
    pub error: Option<String>,
}

impl CloneDialog {
    fn matches(&self) -> impl Iterator<Item = &HostRepo> {
        let query = self.query.text.trim().to_lowercase();
        self.repos
            .iter()
            .filter(move |repo| query.is_empty() || repo.name.to_lowercase().contains(&query))
    }

    fn address(&self) -> Option<&str> {
        if self.github {
            let picked = self.picked.as_deref()?;
            self.matches()
                .find(|repo| repo.url == picked)
                .map(|repo| repo.url.as_str())
        } else {
            let url = self.url.text.trim();
            (!url.is_empty()).then_some(url)
        }
    }
}

/// A restore being reviewed.
pub struct Restore {
    pub thread: ThreadId,
    pub run: RunId,
    asking: Option<RequestId>,
    pub plan: Option<RestorePlan>,
    pub excluded: std::collections::HashSet<String>,
    restoring: Option<RequestId>,
    pub error: Option<String>,
    // Rewind with files (U6)
    /// The message to edit from once the files are back: "Edit from here" with files.
    pub then_edit: Option<ftll_protocol::TurnItemId>,
}

impl Restore {
    pub fn busy(&self) -> bool {
        self.asking.is_some() || self.restoring.is_some()
    }
}

impl ScriptsUi {
    /// Motion (A1): whether `request` is an act the user waits on (a script run, stop or pull, a
    /// clone started, a restore or its undo), or the clone jobs read again over a list shown.
    /// Not the lists the dialogs read first.
    pub(crate) fn waits_on(&self, request: &RequestId) -> bool {
        let is = |r: &Option<RequestId>| r.as_ref() == Some(request);
        // The clone jobs read again while one runs: its progress moves on, after the first list.
        (is(&self.clones_asking) && !self.clones.is_empty())
            || self.acting.contains_key(request)
            || is(&self.undoing)
            || self.init.as_ref().is_some_and(|i| is(&i.request))
            || self
                .clone
                .as_ref()
                .is_some_and(|c| is(&c.starting) || is(&c.stopping))
            || self.restore.as_ref().is_some_and(|r| is(&r.restoring))
    }

    pub(crate) fn initializing(&self, request: &RequestId) -> bool {
        self.init.as_ref().and_then(|init| init.request.as_ref()) == Some(request)
    }

    /// The selected thread's runs going.
    pub fn running<'a>(&'a self, thread: &ThreadId) -> impl Iterator<Item = &'a ScriptRun> {
        self.listed
            .get(thread)
            .into_iter()
            .flat_map(|s| s.runs.iter())
            .filter(|r| r.status == Status::Running)
    }

    /// The job the clone dialog follows.
    pub fn followed(&self) -> Option<&CloneJob> {
        let id = self.clone.as_ref()?.job.as_ref()?;
        self.clones.iter().find(|j| &j.id == id)
    }

    /// The progress edge moves only while the open dialog follows a running clone.
    pub(crate) fn clone_live(&self) -> bool {
        self.followed()
            .is_some_and(|job| job.state == CloneState::Running)
    }

    /// A dialog of this module is open.
    pub fn dialog(&self) -> bool {
        self.review.sheet.is_some()
            || self.clone.is_some()
            || self.init.is_some()
            || self
                .restore
                .as_ref()
                .is_some_and(|r| r.plan.is_some() || r.error.is_some())
    }
}

fn repo_reply(reply: &Reply) -> Option<&repo::Reply> {
    match reply {
        Reply::Repo(reply) => Some(reply),
        _ => None,
    }
}

impl State {
    fn send_repo(&mut self, command: repo::Command) -> Option<RequestId> {
        self.send(Command::Repo(command))
    }

    /// Asks for `thread`'s scripts, unless an ask is on its way.
    fn list_scripts(&mut self, thread: ThreadId) {
        if self.scripts.listing.is_some() {
            return;
        }
        self.scripts.asked = Some((thread.clone(), self.scripts.now));
        if let Some(request) = self.send_repo(repo::Command::ScriptsList {
            thread: thread.clone(),
        }) {
            self.scripts.listing = Some((request, thread));
        }
    }

    pub(crate) fn open_scripts_menu(&mut self, project: Option<ProjectId>) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        if project.is_some() && project != self.selected_project() {
            return;
        }
        self.scripts.said = None;
        self.scripts.menu = Some(Menu {
            thread: thread.clone(),
            project,
        });
        self.list_scripts(thread);
    }

    pub fn close_scripts_menu(&mut self) {
        self.scripts.menu = None;
    }

    pub(crate) fn edit_scripts(&mut self) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        let Some(file) = self
            .scripts
            .listed
            .get(&thread)
            .and_then(|l| l.config.as_ref())
            .map(|c| c.file.clone())
        else {
            return;
        };
        self.close_scripts_menu();
        if self.files_editing() {
            return;
        }
        self.files_open(&file, None);
        self.scripts.editing = self.files.viewer.as_ref().map(|v| (thread, v.file));
    }

    /// Runs `script` in the selected thread. Until the project is trusted, the trust card asks
    /// and runs it once the user chose.
    pub fn run_script(&mut self, script: &str) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        self.run_script_in(thread, script);
    }

    pub(crate) fn run_script_in(&mut self, thread: ThreadId, script: &str) {
        self.scripts.said = None;
        if let Some(request) = self.send_repo(repo::Command::ScriptsRun {
            thread: thread.clone(),
            script: script.to_owned(),
        }) {
            self.scripts.acting.insert(request, thread);
        }
    }

    pub fn stop_script(&mut self, script: &str) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        if let Some(request) = self.send_repo(repo::Command::ScriptsStop {
            thread: thread.clone(),
            script: script.to_owned(),
        }) {
            self.scripts.acting.insert(request, thread);
        }
    }

    /// Pulls the selected thread's branch.
    pub fn pull(&mut self) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        self.scripts.said = Some(self.tr("Pulling").into());
        if let Some(request) = self.send_repo(repo::Command::GitPull {
            thread: thread.clone(),
        }) {
            self.scripts.acting.insert(request, thread);
        }
    }

    pub(crate) fn init_changed(&mut self) {
        if let Some(init) = &self.scripts.init
            && !self
                .store
                .shell
                .projects
                .iter()
                .any(|p| p.id == init.project && p.git == Some(false) && !p.sidebar.scratch)
        {
            self.scripts.init = None;
        }
    }

    /// A folder from before repository placement needs an explicit git init.
    pub(crate) fn needs_init(&mut self, project: &ftll_protocol::ProjectId) -> bool {
        if !self
            .store
            .shell
            .projects
            .iter()
            .any(|p| &p.id == project && p.git == Some(false) && !p.sidebar.scratch)
        {
            return false;
        }
        self.scripts.init = Some(Init {
            project: project.clone(),
            remote: TextEdit::default(),
            request: None,
            error: None,
        });
        true
    }

    fn confirm_init(&mut self) {
        let Some(init) = &mut self.scripts.init else {
            return;
        };
        if init.request.is_some() {
            return;
        }
        let project = init.project.clone();
        let remote = if init.remote.text.trim().is_empty() {
            None
        } else if let Some(url) = repo::github_url(&init.remote.text)
            .filter(|url| ftll_protocol::repos::RepoKey::parse(url).is_some())
        {
            Some(url)
        } else {
            init.error = Some(localized!(
                self.keys.remembered.language,
                "Enter a repository address or leave the origin blank.",
                "Escribe la dirección del repositorio o deja el origen en blanco."
            ));
            return;
        };
        let request = self.send_repo(repo::Command::GitInit { project, remote });
        if let Some(init) = &mut self.scripts.init {
            init.request = request;
            init.error = self.notice.clone();
        }
    }

    /// Makes the selected thread's project folder a repository.
    pub fn git_init(&mut self) {
        let Some(project) = self.selected_project() else {
            return;
        };
        if self.needs_init(&project) {
            return;
        }
        self.send_repo(repo::Command::GitInit {
            project,
            remote: None,
        });
    }

    /// Shows the Terminal tab on `run`'s terminal, attaching it when this app hasn't yet.
    pub fn show_script(&mut self, terminal: &ftll_protocol::terminal::TerminalId, tx: &mut Tx) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        self.close_scripts_menu();
        self.git.open = true;
        self.git.tab = crate::git::Tab::Terminal;
        self.terminal_reveal(&thread, terminal, tx);
    }

    // Clone
    /// Ask once when the sheet opens. Typing and changing machines reuse this list.
    pub fn open_clone(&mut self) {
        let asking_repos = self.send(Command::Placement(ftll_protocol::placement::Command::GitHubRepos));
        // If home is offline or unset, use the same first online machine the picker shows.
        let machine = self.store.fleet.as_ref().and_then(|fleet| {
            let mut online = fleet
                .machines
                .iter()
                .filter(|m| m.machine.status == ftll_protocol::machine::MachineStatus::Online);
            if online.clone().any(|m| Some(&m.machine.id) == fleet.home.as_ref()) {
                None
            } else {
                online.next().map(|m| m.machine.id.clone())
            }
        });
        self.scripts.clone = Some(CloneDialog {
            machine,
            asking_repos,
            ..Default::default()
        });
    }

    pub fn close_clone(&mut self) {
        self.scripts.clone = None;
    }

    /// Picks the machine the first clone lands on. The list is the commander's, so it stays.
    pub fn clone_on(&mut self, machine: Option<MachineId>) {
        if let Some(dialog) = &mut self.scripts.clone {
            dialog.machine = machine;
            dialog.machines_open = false;
        }
    }

    /// Select a visible row without overwriting the URL tab.
    pub fn pick_repo(&mut self, url: String) {
        if let Some(dialog) = &mut self.scripts.clone {
            dialog.picked = Some(url);
            dialog.error = None;
        }
    }

    pub(crate) fn choose_clone_folder(&mut self) {
        let Some(dialog) = &mut self.scripts.clone else {
            return;
        };
        if dialog.starting.is_some() {
            return;
        }
        let address = dialog.address().unwrap_or_default();
        let url = repo::github_url(address).unwrap_or_else(|| address.to_owned());
        dialog.url = TextEdit::new(url);
        dialog.github = false;
        dialog.destination = Some(TextEdit::default());
        dialog.error = None;
    }

    /// Starts the clone the dialog describes.
    pub fn start_clone(&mut self) {
        let Some(dialog) = &self.scripts.clone else { return };
        if dialog.starting.is_some() || dialog.job.is_some() {
            return;
        }
        let Some(address) = dialog.address() else { return };
        let Some(url) = repo::github_url(address) else {
            let error = self
                .tr("Paste a repository's address, such as https://github.com/owner/name, or type owner/name")
                .to_owned();
            if let Some(dialog) = &mut self.scripts.clone {
                dialog.error = Some(error);
            }
            return;
        };
        // Repos, not folders (G1): the commander clones it onto the machine from its mirror.
        let machine = dialog.machine.clone();
        let destination = match dialog.destination.as_ref().map(|edit| edit.text.trim()) {
            None => None,
            Some("") => Some(ftll_protocol::placement::CloneDestination::default()),
            Some(path) => {
                let Some((parent, folder)) = path
                    .trim_end_matches('/')
                    .rsplit_once('/')
                    .filter(|_| path.starts_with('/') || path.starts_with("~/"))
                else {
                    let message = localized!(
                        self.keys.remembered.language,
                        "Enter a path starting with / or ~/",
                        "Escribe una ruta que empiece por / o ~/"
                    );
                    if let Some(dialog) = &mut self.scripts.clone {
                        dialog.error = Some(message);
                    }
                    return;
                };
                Some(ftll_protocol::placement::CloneDestination {
                    parent: Some(match parent {
                        "" => "/".into(),
                        "~" => "~/".into(),
                        _ => parent.to_owned(),
                    }),
                    folder: Some(folder.to_owned()),
                })
            }
        };
        let request = self.send(Command::Placement(ftll_protocol::placement::Command::RepoAdd {
            destination,
            url,
            machine,
        }));
        if let Some(dialog) = &mut self.scripts.clone {
            dialog.starting = request;
            dialog.error = None;
        }
    }

    /// Stops the clone the dialog follows.
    pub fn cancel_clone(&mut self) {
        let Some(job) = self.scripts.followed().cloned() else {
            return;
        };
        if job.state.ended() || self.scripts.clone.as_ref().is_some_and(|d| d.stopping.is_some()) {
            return;
        }
        let request = self.send_repo(repo::Command::CloneCancel {
            job: job.id,
            machine: job.machine,
        });
        if let Some(dialog) = &mut self.scripts.clone {
            dialog.stopping = request;
            dialog.error = None;
        }
    }

    /// Follows a clone already running (one the app found on connecting).
    pub fn follow_clone(&mut self, job: String) {
        self.scripts.clone = Some(CloneDialog {
            job: Some(job),
            ..CloneDialog::default()
        });
    }

    fn ask_clones(&mut self) {
        if self.scripts.clones_asking.is_some() {
            return;
        }
        self.scripts.clones_at = Some(self.scripts.now);
        self.scripts.clones_asking = self.send_repo(repo::Command::CloneList { machine: None });
    }

    // Restore
    /// Asks what restoring `run`'s files would change; the confirmation opens with the answer.
    pub fn review_restore(&mut self, run: RunId) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        let asking = self.send_repo(repo::Command::GitRestorePlan {
            thread: thread.clone(),
            run: run.clone(),
        });
        self.scripts.restore = Some(Restore {
            excluded: Default::default(),
            thread,
            run,
            asking,
            plan: None,
            restoring: None,
            error: None,
            then_edit: None,
        });
    }

    // Rewind with files (U6)
    /// "Edit from here" with files: the files go back to before the message's turn, through
    /// the restore's confirmation, then the conversation is rewound and the text returns to the
    /// field. Files first, so a refused restore leaves the conversation as it was.
    pub fn edit_from_with_files(&mut self, item: ftll_protocol::TurnItemId) {
        let run = self
            .thread()
            .and_then(|view| view.items.iter().find(|i| i.id == item))
            .and_then(|i| i.run.clone());
        let Some(run) = run else {
            self.transcript.toast = Some(
                self.tr("This message started no turn whose files can go back")
                    .into(),
            );
            return;
        };
        self.review_restore(run);
        if let Some(restore) = &mut self.scripts.restore {
            restore.then_edit = Some(item);
        }
    }

    /// The registry's Restore: the open thread's last finished turn, through the same
    /// confirmation as its button.
    pub fn restore_last_turn(&mut self) {
        let run = self.thread().and_then(|view| {
            view.runs
                .iter()
                .rev()
                .find(|r| r.status != ftll_protocol::RunStatus::Running)
                .map(|r| r.id.clone())
        });
        match run {
            Some(run) => self.review_restore(run),
            None => {
                self.transcript.toast = Some(self.tr("This thread has no finished turn to restore").into())
            }
        }
    }

    /// The registry's Undo restore: the open thread's newest restore notice. Pressing Undo on a
    /// restore already undone is refused by the machine, which says so.
    pub fn undo_last_restore(&mut self) {
        let found = self.thread().and_then(|view| {
            view.items.iter().rev().find_map(|item| match &item.body {
                ftll_protocol::TurnItemBody::SystemNotice { message } => {
                    repo::restore_ref(message).map(|kept| (view.thread.id.clone(), kept.to_owned()))
                }
                _ => None,
            })
        });
        match found {
            Some((thread, kept)) => self.undo_restore(thread, kept),
            None => self.transcript.toast = Some(self.tr("This thread has no restore to undo").into()),
        }
    }

    /// Undoes the restore that saved files under `kept`.
    pub fn undo_restore(&mut self, thread: ThreadId, kept: String) {
        if self.scripts.undoing.is_some() {
            return;
        }
        self.scripts.undoing = self.send_repo(repo::Command::GitRestoreUndo { thread, kept });
    }

    pub fn close_restore(&mut self) {
        self.scripts.restore = None;
    }

    /// Restores the files the confirmation shows.
    pub fn confirm_restore(&mut self) {
        let Some(restore) = &self.scripts.restore else {
            return;
        };
        let Some(plan) = &restore.plan else { return };
        if restore.busy() {
            return;
        }
        let selected: Vec<_> = plan
            .files
            .iter()
            .filter(|f| !restore.excluded.contains(&f.path))
            .map(|f| f.path.clone())
            .collect();
        if selected.is_empty() {
            return;
        }
        let command = repo::Command::GitRestore {
            paths: Some(selected),
            thread: restore.thread.clone(),
            run: restore.run.clone(),
            expect: plan.now.clone(),
        };
        let request = self.send_repo(command);
        if let Some(restore) = &mut self.scripts.restore {
            restore.restoring = request;
        }
    }

    pub(crate) fn admit_scripts(&mut self) {
        glass::BlurSlot::admit(self, GLASS, |s: &mut State| {
            (&mut s.appearance.blur, &mut s.scripts.admission)
        });
    }

    /// What replies and failures mean here. Before the store takes the update.
    pub(crate) fn scripts_update(&mut self, update: &Update) {
        match update {
            Update::Connected { .. } => {
                self.scripts.clones_known = false;
                self.scripts.listing = None;
                self.scripts.asked = None;
                self.scripts.clones_asking = None;
            }
            Update::Replied { request, reply } => self.scripts_replied(request, reply),
            Update::Failed { request, error, .. } => self.scripts_failed(request, error),
            _ => {}
        }
    }

    fn scripts_replied(&mut self, request: &RequestId, reply: &Reply) {
        let language = self.keys.remembered.language;
        let ui = &mut self.scripts;
        if ui.initializing(request) {
            ui.init = None;
            return;
        }
        if ui.listing.as_ref().is_some_and(|(r, _)| r == request) {
            let (_, thread) = ui.listing.take().expect("checked");
            if let Some(repo::Reply::Scripts { scripts }) = repo_reply(reply) {
                ui.listed.insert(thread.clone(), scripts.clone());
                if self.selected.as_ref() == Some(&thread)
                    && let Some(run) = scripts
                        .runs
                        .iter()
                        .filter(|r| r.status == Status::Running)
                        .max_by_key(|r| r.started_at)
                {
                    self.terminal_adopt(&thread, &run.terminal);
                }
            }
            return;
        }
        if let Some(thread) = ui.acting.remove(request) {
            // A listing requested before this action may arrive after it.
            if ui.listing.as_ref().is_some_and(|(_, t)| t == &thread) {
                ui.listing = None;
            }
            let selected = self.selected.as_ref() == Some(&thread);
            match repo_reply(reply) {
                Some(repo::Reply::ScriptRun { run }) => {
                    let listed = ui.listed.entry(thread.clone()).or_default();
                    listed.runs.retain(|r| r.script != run.script);
                    listed.runs.push(run.clone());
                    if selected {
                        ui.menu = None;
                        self.terminal_adopt(&thread, &run.terminal);
                    }
                }
                Some(repo::Reply::Pulled { pulled }) if selected => {
                    ui.said = Some(if pulled.changed() {
                        localized!(
                            language,
                            "Pulled {}: {} to {}",
                            "Se actualizó {} de {} a {}",
                            pulled.branch,
                            short(&pulled.before),
                            short(&pulled.after)
                        )
                    } else {
                        localized!(language, "{} is up to date", "{} está al día", pulled.branch)
                    });
                }
                _ => {}
            }
            // Asked again at once, so the menu shows the change.
            self.scripts.asked = None;
            return;
        }
        if let Some(repo::Reply::Clone { job }) = repo_reply(reply) {
            // A list sent before this reply might omit the new job or undo a cancellation.
            ui.clones_asking = None;
            ui.clones_at = None;
            ui.clones_known = true;
            ui.clones.retain(|old| old.id != job.id);
            ui.clones.insert(0, job.clone());
            if let Some(dialog) = &mut ui.clone {
                if dialog.starting.as_ref() == Some(request) {
                    dialog.starting = None;
                    dialog.job = Some(job.id.clone());
                }
                if dialog.stopping.as_ref() == Some(request) {
                    dialog.stopping = None;
                }
            }
            return;
        }
        if ui.clones_asking.as_ref() == Some(request) {
            ui.clones_asking = None;
            if let Some(repo::Reply::Clones { jobs }) = repo_reply(reply) {
                if let Some(error) = jobs.iter().find_map(|job| {
                    (job.state == CloneState::Failed
                        && ui.followed().is_none_or(|open| open.id != job.id)
                        && ui.clones.iter().any(|old| old.id == job.id && !old.state.ended()))
                    .then_some(job.error.as_ref())
                    .flatten()
                }) {
                    self.transcript.toast = Some(error.clone());
                }
                ui.clones = jobs.clone();
                ui.clones
                    .sort_by_key(|j| (j.state != CloneState::Running, std::cmp::Reverse(j.started_at)));
                // Found on connecting: one still running opens its progress.
                if !ui.clones_known {
                    ui.clones_known = true;
                    let running = ui
                        .clones
                        .iter()
                        .find(|j| j.state == CloneState::Running)
                        .map(|j| j.id.clone());
                    if ui.clone.is_none()
                        && let Some(id) = running
                    {
                        self.follow_clone(id);
                    }
                }
            }
            return;
        }
        if let Some(dialog) = &mut ui.clone {
            if dialog.asking_repos.as_ref() == Some(request) {
                dialog.asking_repos = None;
                if let Reply::Repos(ftll_protocol::repos::Reply::GitHub { repos, why, budget }) = reply {
                    dialog.retry_at = budget.waiting_until;
                    dialog.repos.clone_from(repos);
                    dialog.repos_why = why.clone();
                }
                return;
            }
            if dialog.starting.as_ref() == Some(request) {
                dialog.starting = None;
                // Repos, not folders (G1): added; it shows in the sidebar like any project.
                if let Reply::Project { project } = reply {
                    let name = project
                        .repo
                        .as_ref()
                        .map_or(project.name.clone(), |k| k.short().to_owned());
                    ui.clone = None;
                    self.transcript.toast = Some(localized!(language, "Added {name}", "{name} añadido"));
                }
                return;
            }
        }
        if ui.undoing.as_ref() == Some(request) {
            ui.undoing = None;
            if let Some(repo::Reply::Restored { restored }) = repo_reply(reply) {
                let n = restored.files;
                self.transcript.toast = Some(localized!(
                    language,
                    "Undid the restore: {n} {} back",
                    "Restauración deshecha: {n} {} recuperados",
                    language.tr(if n == 1 { "file" } else { "files" })
                ));
            }
            return;
        }
        if let Some(restore) = &mut ui.restore {
            if restore.asking.as_ref() == Some(request) {
                restore.asking = None;
                if let Some(repo::Reply::RestorePlan { plan }) = repo_reply(reply) {
                    restore.excluded = plan
                        .files
                        .iter()
                        .filter(|f| f.yours)
                        .map(|f| f.path.clone())
                        .collect();
                    restore.plan = Some(plan.clone());
                }
                return;
            }
            if restore.restoring.as_ref() == Some(request) {
                let then_edit = restore.then_edit.take();
                let restored = repo_reply(reply).and_then(|r| match r {
                    repo::Reply::Restored { restored } => Some(restored.files),
                    _ => None,
                });
                if let Some(n) = restored {
                    self.transcript.toast = Some(localized!(
                        language,
                        "Restored {n} {}",
                        "Se restauraron {n} {}",
                        language.tr(if n == 1 { "file" } else { "files" })
                    ));
                }
                self.scripts.restore = None;
                // Rewind with files (U6): the files are back; now the conversation.
                if let (Some(item), Some(_)) = (then_edit, restored) {
                    self.edit_from(item);
                }
            }
        }
    }

    fn scripts_failed(&mut self, request: &RequestId, error: &ftll_protocol::RpcError) {
        let ui = &mut self.scripts;
        if ui.listing.as_ref().is_some_and(|(r, _)| r == request) {
            let (_, thread) = ui.listing.take().expect("checked");
            ui.listed.insert(
                thread,
                Scripts {
                    error: Some(error.message.clone()),
                    ..Scripts::default()
                },
            );
            return;
        }
        if let Some(thread) = ui.acting.remove(request) {
            if self.selected.as_ref() != Some(&thread) {
                return;
            }
            // The trust card asks about an untrusted project, with the menu out of its way;
            // anything else is said in the menu.
            if error.code == ftll_protocol::ErrorCode::Untrusted {
                ui.menu = None;
            } else {
                ui.said = Some(error.message.clone());
            }
            return;
        }
        if ui.clones_asking.as_ref() == Some(request) {
            ui.clones_asking = None;
            return;
        }
        if let Some(init) = &mut ui.init
            && init.request.as_ref() == Some(request)
        {
            init.request = None;
            init.error = Some(error.message.clone());
            return;
        }
        if ui.undoing.as_ref() == Some(request) {
            ui.undoing = None;
            self.transcript.toast = Some(error.message.clone());
            return;
        }
        if let Some(dialog) = &mut ui.clone {
            if dialog.stopping.as_ref() == Some(request) {
                dialog.stopping = None;
                dialog.error = Some(error.message.clone());
                return;
            }
            if dialog.asking_repos.as_ref() == Some(request) {
                dialog.asking_repos = None;
                dialog.repos_why = Some(error.message.clone());
                return;
            }
            if dialog.starting.as_ref() == Some(request) {
                dialog.starting = None;
                dialog.error = Some(error.message.clone());
                return;
            }
        }
        if let Some(restore) = &mut ui.restore
            && (restore.asking.as_ref() == Some(request) || restore.restoring.as_ref() == Some(request))
        {
            restore.asking = None;
            restore.restoring = None;
            restore.error = Some(error.message.clone());
        }
    }
}

fn short(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}

/// Asks for the selected thread's scripts when it opens, and again while its menu is open or a
/// script of it runs; asks for clones once connected and while one runs. True when anything
/// drawn changed.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let previous = s.scripts.now;
    s.scripts.now = now;
    let mut changed = false;
    if s.scripts
        .menu
        .as_ref()
        .is_some_and(|m| s.selected.as_ref() != Some(&m.thread))
    {
        s.close_scripts_menu();
        changed = true;
    }
    if let Some((thread, file)) = s.scripts.editing.take()
        && s.selected.as_ref() == Some(&thread)
        && s.git.open
        && s.git.tab == crate::git::Tab::Files
        && let Some(v) = s.files.viewer.as_ref().filter(|v| v.file == file)
    {
        if v.shown == crate::files::viewer::Shown::Loading {
            s.scripts.editing = Some((thread, file));
        } else if v.editable() {
            s.files_edit(tx);
            changed = true;
        }
    }
    if s.outbox.is_none() || !matches!(s.store.connection, ftll_client::Connection::Connected { .. }) {
        return changed;
    }
    if let Some(thread) = s.selected.clone() {
        let running = s.scripts.running(&thread).next().is_some();
        let live = s.scripts.menu.is_some() || running;
        if live {
            tx.wake_at(now.floor() + SCRIPTS_EVERY);
            changed |= running && previous.floor() != now.floor();
        }
        let due = match &s.scripts.asked {
            Some((asked, at)) if *asked == thread => live && now - at >= SCRIPTS_EVERY,
            _ => true,
        };
        // An archived transcript can outlive its checkout. Listing scripts
        // there would report a missing folder while reading the archive.
        if due && !s.selected_archived() {
            s.list_scripts(thread);
        }
    }
    let waiting = s.scripts.clone.as_ref().is_some_and(|d| d.job.is_some()) && s.scripts.followed().is_none();
    let cloning = waiting || s.scripts.clones.iter().any(|j| j.state == CloneState::Running);
    let due = s.scripts.clones_at.is_none_or(|at| now - at >= CLONES_EVERY);
    if (!s.scripts.clones_known || cloning) && due {
        s.ask_clones();
    }
    changed
}

#[cfg(test)]
mod tests;
