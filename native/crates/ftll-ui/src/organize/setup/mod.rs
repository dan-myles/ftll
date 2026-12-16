//! Project setup. The checkout and the Construct have separate revisions. A retry
//! writes only the part that hasn't been acknowledged.

use crate::State;
use crate::i18n::Translate;
use ftll_client::Update;
use ftll_protocol::repo::{self, ProjectScripts};
use ftll_protocol::settings::{self, Level, PROJECT_WORKSPACE, ProjectWorkspace};
use ftll_protocol::{Command, LogId, ProjectId, Reply, RequestId, WorkspaceChoice};
use rune::{Key, KeyEvent, TextEdit};

mod view;
pub(crate) use view::page;

#[derive(Debug)]
pub(crate) struct Setup {
    project: ProjectId,
    log: Option<LogId>,
    scripts: Option<ProjectScripts>,
    workspace: Option<ProjectWorkspace>,
    rev: Option<u64>,
    script_request: Option<RequestId>,
    defaults_request: Option<RequestId>,
    refs_request: Option<RequestId>,
    refs: Vec<String>,
    choosing: bool,
    setup: TextEdit,
    run: TextEdit,
    base: TextEdit,
    worktree: bool,
    saving: bool,
    error: Option<String>,
    scripts_saved: bool,
    defaults_saved: bool,
}

impl Setup {
    fn new(s: &State, project: ProjectId) -> Self {
        let worktree = matches!(
            s.new_thread_workspace(&project),
            WorkspaceChoice::NewWorktree { .. }
        );
        Self {
            project,
            log: s.store.log.clone(),
            scripts: None,
            workspace: None,
            rev: None,
            script_request: None,
            defaults_request: None,
            refs_request: None,
            refs: vec![],
            choosing: false,
            setup: TextEdit::default(),
            run: TextEdit::default(),
            base: TextEdit::default(),
            worktree,
            saving: false,
            error: None,
            scripts_saved: false,
            defaults_saved: false,
        }
    }

    fn current(&self, s: &State) -> bool {
        self.log == s.store.log
            && s.store.shell.projects.iter().any(|p| {
                p.id == self.project && !p.sidebar.archived && !p.sidebar.scratch && p.git != Some(false)
            })
    }

    fn waiting(&self) -> bool {
        self.script_request.is_some() || self.defaults_request.is_some()
    }

    fn loaded(&self) -> bool {
        self.scripts.is_some() && self.rev.is_some()
    }

    fn commands(&self) -> (String, String) {
        (self.setup.text.trim().to_owned(), self.run.text.trim().to_owned())
    }

    fn choice(&self) -> ProjectWorkspace {
        let branch = self.base.text.trim();
        ProjectWorkspace {
            worktree: self.worktree,
            base: (!branch.is_empty()).then(|| branch.to_owned()),
        }
    }

    fn read_scripts(&mut self, scripts: &ProjectScripts) {
        self.setup = TextEdit::new(&scripts.setup);
        self.run = TextEdit::new(&scripts.run);
        self.scripts = Some(scripts.clone());
    }

    fn read_defaults(&mut self, values: &settings::Values) {
        self.rev = Some(values.rev);
        self.workspace = values.project_workspace(&self.project);
        if let Some(choice) = &self.workspace {
            self.worktree = choice.worktree;
            self.base = TextEdit::new(choice.base.as_deref().unwrap_or_default());
        }
    }
}

impl State {
    pub(crate) fn open_project_setup(&mut self, project: ProjectId) {
        self.sidebar.menu = None;
        if self.organize.setup.as_ref().is_some_and(|d| d.saving) {
            return;
        }
        let mut d = Setup::new(self, project.clone());
        if !d.current(self) {
            return;
        }
        self.close_settings();
        self.close_machines();
        self.close_feedback();
        self.close_pulls();
        self.swarms.open = false;
        self.hub.open = None;
        self.hub.automations.open = false;
        self.close_entry();
        self.git.open = false;
        d.script_request = self.send(Command::Repo(repo::Command::ScriptsSetup { project }));
        d.defaults_request = self.send(Command::Settings(settings::Command::Get));
        if !d.waiting() {
            d.error = self.notice.take();
        }
        self.organize.setup = Some(d);
    }

    fn setup_branches(&mut self) {
        let Some(mut d) = self.organize.setup.take() else {
            return;
        };
        d.choosing = !d.choosing;
        if d.choosing && d.refs_request.is_none() && d.refs.is_empty() {
            // A project can be configured before its first thread. A typed branch and the
            // checkout's branches are available even then.
            let thread = self.store.shell.threads.iter().find(|t| t.project == d.project);
            let command = match thread {
                Some(t) => Command::GitRefs {
                    thread: t.id.clone(),
                    query: None,
                    limit: 100,
                },
                None => Command::GitWorktrees {
                    project: d.project.clone(),
                },
            };
            d.refs_request = self.send(command);
        }
        self.organize.setup = Some(d);
    }

    fn save_project_setup(&mut self) {
        let Some(mut d) = self.organize.setup.take() else {
            return;
        };
        if !d.current(self) {
            return;
        }
        if d.waiting() || !d.loaded() {
            self.organize.setup = Some(d);
            return;
        }
        d.choosing = false;
        d.error = None;
        let choice = d.choice();
        let value = serde_json::json!(choice);
        let level = Level::Project {
            project: d.project.clone(),
        };
        let (setup, run) = d.commands();
        if let Err(why) = settings::check_set(PROJECT_WORKSPACE, &level, Some(&value)) {
            d.error = Some(why);
        } else if [setup.as_str(), run.as_str()]
            .iter()
            .any(|cmd| cmd.len() > repo::MAX_COMMAND || cmd.contains('\0'))
        {
            d.error = Some(localized!(
                self,
                "Check the length of each script.",
                "Comprueba la longitud de cada script."
            ));
        } else if self.outbox.is_none() {
            d.error = Some(self.tr("Not connected to this machine yet.").into());
        } else {
            if let Some(saved) = &d.scripts
                && (saved.setup != setup || saved.run != run)
            {
                d.script_request = self.send(Command::Repo(repo::Command::ScriptsSaveSetup {
                    project: d.project.clone(),
                    expect: saved.revision.clone(),
                    setup,
                    run,
                }));
            }
            if d.workspace.as_ref() != Some(&choice) {
                d.defaults_request = self.send(Command::Settings(settings::Command::Set {
                    key: PROJECT_WORKSPACE.into(),
                    level,
                    value: Some(value),
                    expect: d.rev,
                }));
            }
            if !d.waiting() {
                return;
            }
            d.saving = true;
        }
        self.organize.setup = Some(d);
    }

    pub(crate) fn project_setup_update(&mut self, update: &Update) -> bool {
        if self.organize.setup.is_none() {
            return false;
        }
        let (request, result) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error.message.as_str())),
            _ => return false,
        };
        let language = self.language();
        let Some(d) = &mut self.organize.setup else {
            return false;
        };
        if d.refs_request.as_ref() == Some(request) {
            d.refs_request = None;
            match result {
                Ok(Reply::GitRefs { refs, .. }) => d.refs = refs.iter().map(|r| r.name.clone()).collect(),
                Ok(Reply::Worktrees { worktrees }) => {
                    d.refs = worktrees
                        .iter()
                        .filter_map(|w| w.branch.clone())
                        .take(100)
                        .collect()
                }
                _ => return false,
            }
            return true;
        }
        let scripts = d.script_request.as_ref() == Some(request);
        if !scripts && d.defaults_request.as_ref() != Some(request) {
            return false;
        }
        if scripts {
            d.script_request = None;
        } else {
            d.defaults_request = None;
        }
        match result {
            Ok(Reply::Repo(repo::Reply::ProjectScripts { scripts: saved })) if scripts => {
                d.read_scripts(saved);
                d.scripts_saved = d.saving;
            }
            Ok(Reply::Settings(settings::Reply::Values { values })) if !scripts => {
                d.read_defaults(values);
                d.defaults_saved = d.saving;
                if self
                    .settings
                    .commander
                    .as_ref()
                    .is_none_or(|v| v.rev <= values.rev)
                {
                    self.settings.commander = Some(values.clone());
                }
            }
            Err(why) => d.error = Some(why.to_owned()),
            _ => {
                d.error = Some(localized!(
                    language,
                    "Couldn't load project setup.",
                    "No se pudo cargar la configuración del proyecto."
                ))
            }
        }
        if d.saving && !d.waiting() {
            d.saving = false;
            if d.error.is_none() {
                self.organize.setup = None;
            }
        }
        true
    }
}

pub(crate) fn poll(s: &mut State) -> bool {
    if let Some(d) = &s.organize.setup
        && (!d.current(s)
            || s.sidebar.settings
            || s.machines.open
            || s.feedback.open
            || s.swarms.open
            || s.pulls.open.is_some()
            || s.hub.open.is_some()
            || s.hub.automations.open
            || s.queue.open.is_some())
    {
        s.organize.setup = None;
        return true;
    }
    false
}

pub(crate) fn on_key(s: &mut State, key: &KeyEvent) -> bool {
    if s.organize.setup.is_none() || s.modal_sheet() || s.palette.open || s.sidebar.menu.is_some() {
        return false;
    }
    let Some(d) = &mut s.organize.setup else {
        return false;
    };
    match key.key {
        Key::Escape if d.choosing => d.choosing = false,
        Key::Escape if !d.saving => s.organize.setup = None,
        Key::Enter if !d.choosing => s.save_project_setup(),
        _ => return false,
    }
    true
}

pub(crate) fn scene(s: &mut State) {
    crate::composer::scenes::idle(s);
    let mut d = Setup::new(s, "p-ftll".into());
    d.read_scripts(&ProjectScripts {
        file: "ftll.json".into(),
        revision: "example".into(),
        setup: "cargo fetch".into(),
        run: "cargo desktop".into(),
    });
    d.rev = Some(4);
    d.worktree = true;
    d.base = TextEdit::new("main");
    s.organize.setup = Some(d);
}
