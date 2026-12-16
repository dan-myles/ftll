//! New and publish (N1): a project from nothing (a folder, `git init`, a README and a first
//! commit, on the machine the person picks), and a project's repository made on GitHub and
//! pushed, through that machine's `gh`. Both are asked of the commander; nothing here touches a
//! machine.

use crate::i18n::Translate;
pub mod scenes;
pub mod view;

use ftll_client::Update;
use ftll_protocol::repo::{self, Command as RepoCommand, Reply as RepoReply};
use ftll_protocol::{Command, MachineId, ProjectId, Reply, RequestId};
use rune::TextEdit;

use crate::app::State;
use crate::keys::actions::{Action, Group};
use crate::theme::glass;

/// The glass key of this module's dialogs.
pub const GLASS: &str = "create-glass";

pub const NEW: &str = "project.new";
pub const PUBLISH: &str = "project.publish";

/// The palette's New project and Publish.
pub const ACTIONS: &[Action] = &[
    Action {
        id: NEW,
        title: "New project",
        group: Group::Threads,
        keys: &[],
        when: Some("connected"),
        palette: true,
        run: |s, _| s.open_new_project(),
    },
    Action {
        id: PUBLISH,
        title: "Publish this project to GitHub",
        group: Group::Threads,
        keys: &[],
        when: Some("threadOpen && connected"),
        palette: true,
        run: |s, _| {
            if let Some(project) = s
                .selected
                .as_ref()
                .and_then(|id| s.store.shell.thread(id))
                .map(|t| t.project.clone())
            {
                s.open_publish(project);
            }
        },
    },
];

#[derive(Debug, Default)]
pub struct CreateUi {
    pub new: Option<NewProject>,
    pub publish: Option<Publish>,
    pub admission: glass::Admission,
}

impl CreateUi {
    pub fn dialog(&self) -> bool {
        self.new.is_some() || self.publish.is_some()
    }
}

#[derive(Debug, Default)]
pub struct NewProject {
    pub name: TextEdit,
    /// The parent folder on that machine; empty is `~/Developer`.
    pub folder: TextEdit,
    /// `None` is the home machine.
    pub machine: Option<MachineId>,
    pub sending: Option<RequestId>,
    pub error: Option<String>,
}

#[derive(Debug)]
pub struct Publish {
    pub project: ProjectId,
    /// `name` or `owner/name`; starts as the project's folder name.
    pub name: TextEdit,
    pub private: bool,
    pub hooks: Option<ftll_protocol::git::PushHooks>,
    pub remember_hooks: bool,
    pub hook_options: bool,
    pub sending: Option<RequestId>,
    pub error: Option<String>,
    /// The new repository's address, once published.
    pub url: Option<String>,
    /// Whose accounts it can land under, as the machine's `gh` says.
    pub owners: Owners,
    /// The owner picked; `None` is the sign-in itself.
    pub owner: Option<String>,
}

/// Where a publish can land, as the machine said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Owners {
    /// Asked under this request.
    Asking(Option<RequestId>),
    Known {
        login: Option<String>,
        orgs: Vec<String>,
    },
    /// No `gh`, or not signed in: why.
    Unavailable(String),
}

/// The most organizations the sheet offers as a choice; more are typed as `owner/name`.
pub const OWNER_CHOICES: usize = 4;

impl Publish {
    /// The name to send: as typed when it names its owner, else under the owner picked.
    pub fn full_name(&self) -> Option<String> {
        let typed = self.name.text.trim();
        if typed.is_empty() {
            return None;
        }
        Some(match &self.owner {
            Some(owner) if !typed.contains('/') => format!("{owner}/{typed}"),
            _ => typed.to_owned(),
        })
    }

    /// Whether Publish can be pressed: the account is known and nothing is on its way.
    pub fn ready(&self) -> bool {
        matches!(self.owners, Owners::Known { .. })
            && self.sending.is_none()
            && self.url.is_none()
            && !self.name.text.trim().is_empty()
    }
}

impl State {
    pub fn open_new_project(&mut self) {
        let mut name = TextEdit::new("");
        name.focused = true;
        self.create.new = Some(NewProject {
            name,
            ..NewProject::default()
        });
    }

    pub fn new_project_on(&mut self, machine: Option<MachineId>) {
        if let Some(dialog) = &mut self.create.new {
            dialog.machine = machine;
        }
    }

    /// Asks the machine to make the project.
    pub fn submit_new_project(&mut self) {
        let language = self.keys.remembered.language;
        let Some(dialog) = &self.create.new else { return };
        if dialog.sending.is_some() {
            return;
        }
        let name = dialog.name.text.trim().to_owned();
        if repo::project_slug(&name).is_none() {
            if let Some(dialog) = &mut self.create.new {
                dialog.error = Some(language.tr("Use letters or digits in the project's name.").into());
            }
            return;
        }
        let parent = Some(dialog.folder.text.trim().to_owned()).filter(|f| !f.is_empty());
        let machine = dialog.machine.clone();
        let request = self.send(Command::Repo(RepoCommand::ProjectCreate {
            name,
            parent,
            machine,
        }));
        if let Some(dialog) = &mut self.create.new {
            dialog.sending = request;
            dialog.error = None;
        }
    }

    /// Opens Publish for `project`, named after its folder.
    pub fn open_publish(&mut self, project: ProjectId) {
        self.sidebar.menu = None;
        let folder = self
            .store
            .shell
            .projects
            .iter()
            .find(|p| p.id == project)
            .and_then(|p| p.path.rsplit('/').next().map(str::to_owned))
            .unwrap_or_default();
        let mut name = TextEdit::new(&folder);
        name.set_selection(0, folder.len());
        name.focused = true;
        let asking = self.send(Command::Repo(RepoCommand::GitPublishOwners {
            project: project.clone(),
        }));
        self.create.publish = Some(Publish {
            project,
            name,
            private: true,
            hooks: None,
            remember_hooks: false,
            hook_options: false,
            sending: None,
            error: None,
            url: None,
            owners: Owners::Asking(asking),
            owner: None,
        });
    }

    /// Picks the account it lands under; `None` is the sign-in.
    pub fn set_publish_owner(&mut self, owner: Option<String>) {
        if let Some(dialog) = self
            .create
            .publish
            .as_mut()
            .filter(|d| d.sending.is_none() && d.hooks.is_none() && d.url.is_none())
        {
            dialog.owner = owner;
        }
    }

    pub fn set_publish_private(&mut self, private: bool) {
        if let Some(dialog) = self
            .create
            .publish
            .as_mut()
            .filter(|d| d.sending.is_none() && d.hooks.is_none() && d.url.is_none())
        {
            dialog.private = private;
        }
    }

    pub fn submit_publish(&mut self) {
        self.publish_with_hooks(None);
    }

    pub(super) fn publish_with_hooks(&mut self, approve: Option<ftll_protocol::git::HookChoice>) {
        let Some(dialog) = &self.create.publish else {
            return;
        };
        if !dialog.ready() || approve.is_some() != dialog.hooks.is_some() {
            return;
        }
        let name = dialog.full_name();
        let command = RepoCommand::GitPublish {
            project: dialog.project.clone(),
            name,
            private: dialog.private,
            approved_hooks: dialog.hooks.as_ref().zip(approve).map(|(h, choice)| {
                ftll_protocol::git::HookApproval {
                    digest: h.digest.clone(),
                    choice,
                }
            }),
        };
        let request = self.send(Command::Repo(command));
        if let Some(dialog) = &mut self.create.publish {
            dialog.sending = request;
            dialog.error = None;
        }
    }

    pub fn close_new_publish(&mut self) {
        // A request on its way still lands: its project shows, or its repository is made. Only
        // the dialog goes.
        self.create.new = None;
        self.create.publish = None;
    }

    pub(crate) fn admit_new_publish(&mut self) {
        glass::BlurSlot::admit(self, GLASS, |s: &mut State| {
            (&mut s.appearance.blur, &mut s.create.admission)
        });
    }

    /// Replies to the dialogs' requests. Before the store takes the update.
    pub(crate) fn new_publish_update(&mut self, update: &Update) {
        match update {
            Update::Replied { request, reply } => self.new_publish_replied(request, reply),
            Update::Failed { request, error, .. } => {
                let message = error.message.clone();
                if let Some(dialog) = self
                    .create
                    .new
                    .as_mut()
                    .filter(|d| d.sending.as_ref() == Some(request))
                {
                    dialog.sending = None;
                    dialog.error = Some(sentence(&message));
                }
                if let Some(dialog) = self
                    .create
                    .publish
                    .as_mut()
                    .filter(|d| d.sending.as_ref() == Some(request))
                {
                    dialog.sending = None;
                    dialog.hooks = None;
                    dialog.error = Some(sentence(&message));
                }
                if let Some(dialog) = self
                    .create
                    .publish
                    .as_mut()
                    .filter(|d| d.owners == Owners::Asking(Some(request.clone())))
                {
                    dialog.owners = Owners::Unavailable(sentence(&message));
                }
            }
            _ => {}
        }
    }

    fn new_publish_replied(&mut self, request: &RequestId, reply: &Reply) {
        if let Some(dialog) = self
            .create
            .publish
            .as_mut()
            .filter(|d| d.sending.as_ref() == Some(request))
        {
            dialog.hooks = None;
            if let Reply::PushHooks { hooks } = reply {
                dialog.sending = None;
                self.git.actions.hook_preview = None;
                dialog.remember_hooks = false;
                dialog.hook_options = false;
                dialog.hooks = Some(hooks.clone());
                return;
            }
        }
        let Reply::Repo(reply) = reply else { return };
        match reply {
            RepoReply::Created { project, note }
                if self.create.new.as_ref().and_then(|d| d.sending.as_ref()) == Some(request) =>
            {
                self.create.new = None;
                // Start where the person would next: a new thread in it.
                self.new_thread(project.id.clone());
                if let Some(note) = note {
                    self.notice = Some(note.clone());
                }
            }
            RepoReply::PublishOwners { login, orgs, why } => {
                if let Some(dialog) = self
                    .create
                    .publish
                    .as_mut()
                    .filter(|d| d.owners == Owners::Asking(Some(request.clone())))
                {
                    dialog.owners = match why {
                        Some(why) => Owners::Unavailable(why.clone()),
                        None => Owners::Known {
                            login: login.clone(),
                            orgs: orgs.clone(),
                        },
                    };
                }
            }
            RepoReply::Published { url } => {
                if let Some(dialog) = self
                    .create
                    .publish
                    .as_mut()
                    .filter(|d| d.sending.as_ref() == Some(request))
                {
                    dialog.sending = None;
                    dialog.url = Some(url.clone());
                }
            }
            _ => {}
        }
    }
}

/// An error as the dialog says it: a sentence with a full stop.
fn sentence(message: &str) -> String {
    let message = message.trim();
    if message.ends_with(['.', '!', '?']) {
        message.to_owned()
    } else {
        format!("{message}.")
    }
}

#[cfg(test)]
mod tests;
