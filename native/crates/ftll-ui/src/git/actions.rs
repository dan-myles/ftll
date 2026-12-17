//! Git actions in the app: the thread bar's actions control (a quick action and a menu of the
//! rest), the message sheet every commit and pull request passes through, the thread's pull
//! request in the panel's Pull request tab, and Work on a pull request.
//!
//! Nothing runs without the user seeing it: an action that commits or opens a pull request opens
//! the sheet, the text model drafts the message there (`git.message`), and only the sheet's
//! button sends `git.action` with what the fields hold then. Every reply is bound to the thread
//! and the sheet generation that asked; a reply for anything else is dropped.
//!
//! - this module: the state, what the control offers for a status (pure, after T3 Code's
//!   `GitActionsControl.logic.ts`), and the actions.
//! - [`super::actions_view`]: the control, the menu, the sheet, the Pull request tab and the
//!   Work on a pull request dialog.

use crate::i18n::Translate;
use std::collections::{HashMap, HashSet};

use ftll_client::Update;
use ftll_protocol::git::{
    CommitMessage, Forge, GitAction, GitActionDone, GitStatus, PrInfo, PrState, PrText, ThreadPr,
    WorkspaceChoice,
};
use ftll_protocol::{Command, ProjectId, Reply, RequestId, ThreadId};
use rune::TextEdit;

use crate::app::State;

/// What the quick action button offers for a status.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Quick {
    pub label: &'static str,
    /// What pressing it runs; `None` when it can't run now, and `hint` says why.
    pub action: Option<GitAction>,
    pub hint: Option<&'static str>,
}

/// One entry of the actions menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub action: GitAction,
    pub label: &'static str,
    /// Why it can't run now.
    pub disabled: Option<&'static str>,
}

/// What the control decides from.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    pub status: &'a GitStatus,
    pub pr: Option<&'a ThreadPr>,
    /// Pull requests can be opened from this machine.
    pub forge: bool,
    /// A git action is running for this thread.
    pub busy: bool,
}

impl Facts<'_> {
    fn has_changes(&self) -> bool {
        self.status.changed() > 0
    }

    fn open_pr(&self) -> bool {
        self.pr.is_some_and(|p| p.state.is_open())
    }

    /// On the branch pull requests go into.
    fn on_base(&self) -> bool {
        let Some(branch) = &self.status.branch else {
            return false;
        };
        self.status
            .base
            .as_deref()
            .is_some_and(|b| b == branch || b.rsplit_once('/').is_some_and(|(_, local)| local == branch))
    }

    fn tracked(&self) -> bool {
        self.status.upstream.is_some()
    }

    /// Commits a push would send: ahead of the upstream, or (without one) any of the branch's own.
    fn unpushed(&self) -> bool {
        if self.tracked() {
            self.status.ahead > 0
        } else {
            self.status.ahead_of_base.unwrap_or(1) > 0
        }
    }

    /// A pull request would carry commits.
    fn for_pr(&self) -> bool {
        self.status.ahead_of_base.unwrap_or(self.status.ahead) > 0
    }
}

const BUSY: &str = "A git action is running.";
const NO_BRANCH: &str = "Check out a branch to commit and push.";
const UP_TO_DATE: &str = "The branch is up to date.";

/// The split button, sheet title and submit button describe the same sequence.
pub(super) fn label(action: GitAction) -> &'static str {
    match action {
        GitAction::CommitPushPr => "Commit, push and open PR",
        GitAction::CommitPush => "Commit and push",
        GitAction::CreatePr => "Push and open PR",
        GitAction::Commit | GitAction::Push => action.label(),
    }
}

/// The one action the control offers first, after T3 Code's `resolveQuickAction`.
pub fn quick(f: &Facts) -> Quick {
    let off = |label, hint| Quick {
        label,
        action: None,
        hint: Some(hint),
    };
    let on = |action: GitAction| Quick {
        label: label(action),
        action: Some(action),
        hint: None,
    };
    if f.busy {
        return off("Commit", BUSY);
    }
    if f.status.branch.is_none() {
        return off("Commit", NO_BRANCH);
    }
    let remote = f.status.remote.is_some();
    let pr_ok = f.forge && !f.open_pr() && !f.on_base();
    if f.has_changes() {
        if f.status.behind > 0 || !remote {
            return on(GitAction::Commit);
        }
        return on(if pr_ok {
            GitAction::CommitPushPr
        } else {
            GitAction::CommitPush
        });
    }
    if !remote {
        return off("Commit", "There are no changes to commit.");
    }
    if f.status.ahead > 0 && f.status.behind > 0 {
        return off(
            "Push",
            "The branch has diverged from its upstream. Rebase or merge first.",
        );
    }
    if f.status.behind > 0 {
        return off("Push", "The branch is behind its upstream. Pull first.");
    }
    if f.unpushed() {
        return on(if pr_ok && f.for_pr() {
            GitAction::CreatePr
        } else {
            GitAction::Push
        });
    }
    if pr_ok && f.for_pr() {
        return on(GitAction::CreatePr);
    }
    off("Commit", UP_TO_DATE)
}

/// Every action the menu lists, with why each that can't run now can't.
pub fn items(f: &Facts) -> Vec<Item> {
    let busy = f.busy.then_some(BUSY);
    let no_branch = f.status.branch.is_none().then_some(NO_BRANCH);
    let commit = busy.or_else(|| (!f.has_changes()).then_some("There are no changes to commit."));
    let push = busy.or(no_branch).or_else(|| {
        if f.status.remote.is_none() {
            Some("This repository has no remote to push to.")
        } else if f.status.behind > 0 {
            Some("The branch is behind its upstream. Pull first.")
        } else if !f.unpushed() {
            Some("There are no commits to push.")
        } else {
            None
        }
    });
    let mut out = vec![
        Item {
            action: GitAction::Commit,
            label: "Commit",
            disabled: commit,
        },
        Item {
            action: GitAction::Push,
            label: "Push",
            disabled: push,
        },
    ];
    if f.forge && !f.open_pr() && f.status.remote.is_some() {
        let pr = busy.or(no_branch).or_else(|| {
            if f.on_base() {
                Some("This is the base branch. Make a branch for the work first.")
            } else if f.status.behind > 0 {
                Some("The branch is behind its upstream. Pull first.")
            } else if !f.for_pr() && !f.has_changes() {
                Some("The branch has no commits for a pull request.")
            } else {
                None
            }
        });
        let action = if f.has_changes() {
            GitAction::CommitPushPr
        } else {
            GitAction::CreatePr
        };
        out.push(Item {
            action,
            label: "Create pull request",
            disabled: pr,
        });
    }
    out
}

#[derive(Debug)]
pub struct CommitFile {
    pub path: String,
    pub old: Option<String>,
    pub additions: u32,
    pub deletions: u32,
    pub checked: bool,
}

/// The message sheet: an action's messages, editable before it runs.
#[derive(Debug)]
pub struct Sheet {
    pub preview: Option<Box<ftll_protocol::git::PushPreview>>,
    pub files: Vec<CommitFile>,
    pub reading: Option<RequestId>,
    pub connect: bool,
    pub details: bool,
    pub thread: ThreadId,
    pub action: GitAction,
    pub subject: TextEdit,
    pub body: TextEdit,
    pub title: TextEdit,
    pub pr_body: TextEdit,
    pub base: TextEdit,
    pub default_base: String,
    pub bases: Option<Vec<String>>,
    pub draft: bool,
    /// The model is writing; its answer fills only fields still untouched.
    pub writing: bool,
    /// Bumped by Write again and by closing, so an older draft is dropped.
    pub generation: u64,
    /// Why nothing was written, from the satellite.
    pub unwritten: Option<String>,
    /// Why the action failed; the sheet stays open to fix it.
    pub error: Option<String>,
    pub running: bool,
    /// No step has run yet. The next press must explicitly approve this exact push.
    pub hooks: Option<ftll_protocol::git::PushHooks>,
    pub remember_hooks: bool,
    /// Only replace the model's own words. Edits belong to the user across retries too.
    written: [String; 4],
}

impl Sheet {
    pub(crate) fn new(thread: ThreadId, action: GitAction) -> Self {
        Self {
            thread,
            action,
            preview: None,
            files: Vec::new(),
            reading: None,
            connect: false,
            details: false,
            subject: TextEdit::default(),
            body: TextEdit::default(),
            title: TextEdit::default(),
            pr_body: TextEdit::default(),
            base: TextEdit::default(),
            default_base: String::new(),
            bases: None,
            draft: false,
            writing: false,
            generation: 0,
            unwritten: None,
            error: None,
            running: false,
            hooks: None,
            remember_hooks: false,
            written: Default::default(),
        }
    }

    pub(super) fn has_selection(&self) -> bool {
        let count = self
            .files
            .iter()
            .filter(|f| f.checked)
            .map(|f| 1 + usize::from(f.old.is_some()))
            .sum::<usize>();
        (1..=ftll_protocol::repo::MAX_RESTORE_FILES).contains(&count)
    }

    /// Everything the action needs is filled in.
    pub fn ready(&self) -> bool {
        self.reading.is_none()
            && !self.connect
            && (self.action != GitAction::Push || (self.preview.is_some() && self.error.is_none()))
            && (!self.action.commits()
                || (!self.subject.text.trim().is_empty() && (self.action.opens_pr() || self.has_selection())))
            && (!self.action.opens_pr() || !self.title.text.trim().is_empty())
    }
}

/// Work on a pull request: find it, then make a thread on it.
#[derive(Debug)]
pub struct Work {
    pub project: ProjectId,
    pub field: TextEdit,
    pub finding: bool,
    pub found: Option<PrInfo>,
    pub error: Option<String>,
    pub making: bool,
    pub setup: Option<WorkSetup>,
}

/// Opened from a known review. Only offer checkouts on that branch at that commit.
#[derive(Debug, Default)]
pub struct WorkSetup {
    pub head: String,
    pub oid: String,
    pub message: TextEdit,
    pub paths: Option<Result<Vec<String>, String>>,
    pub path: Option<String>,
    pub choosing: bool,
}

impl Work {
    pub fn new(project: ProjectId) -> Self {
        Self {
            project,
            field: TextEdit::default(),
            finding: false,
            found: None,
            error: None,
            making: false,
            setup: None,
        }
    }
}

/// A line under the bar saying how the last action went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub thread: ThreadId,
    pub text: String,
    pub failed: bool,
}

#[derive(Debug, Clone)]
enum Pending {
    Review {
        thread: ThreadId,
    },
    HookPreview {
        digest: String,
        index: u32,
    },
    Message {
        thread: ThreadId,
        generation: u64,
    },
    Bases {
        thread: ThreadId,
        generation: u64,
        remote: String,
    },
    Run {
        thread: ThreadId,
        generation: u64,
    },
    Forge {
        thread: ThreadId,
    },
    Link {
        thread: ThreadId,
    },
    Change {
        thread: ThreadId,
    },
    Resolve {
        query: String,
    },
    Worktrees,
    Make {
        brief: String,
        start: Option<u64>,
    },
    LinkWork {
        thread: ThreadId,
        message: String,
    },
}

#[derive(Debug, Default)]
pub struct Actions {
    pub autopilot: super::autopilot::Controls,
    pub menu: bool,
    pub hook_preview: Option<(String, u32, String)>,
    pub sheet: Option<Sheet>,
    pub work: Option<Work>,
    /// Whether each thread's machine can open pull requests, as last asked.
    pub forge: HashMap<ThreadId, Forge>,
    forge_asked: HashSet<ThreadId>,
    /// Push-only actions running, by thread (the others run in the sheet).
    pub running: HashSet<ThreadId>,
    pub said: Option<Said>,
    /// The Pull request tab's link field.
    pub link: TextEdit,
    pub link_error: Option<String>,
    pending: HashMap<RequestId, Pending>,
    generation: u64,
    /// What its floats drew with.
    pub admission: super::actions_view::Admissions,
}

/// A brief of `pr` for the thread made to work on it: the user reads and sends it.
pub fn brief(pr: &PrInfo) -> String {
    let mut out = format!(
        "This thread works on pull request #{} ({}): {}.\nIts branch {} merges into {}",
        pr.number, pr.url, pr.title, pr.head, pr.base
    );
    if let Some(author) = &pr.author {
        out.push_str(&format!(", opened by {author}"));
    }
    out.push_str(&format!(
        ", and changes {} files (+{} -{}).",
        pr.files, pr.additions, pr.deletions
    ));
    let body = pr.body.trim();
    if !body.is_empty() {
        let excerpt: String = body.chars().take(1500).collect();
        out.push_str("\n\nIts description:\n\n");
        for line in excerpt.lines() {
            out.push_str("> ");
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str("\nRead the change, then wait for what I ask next.");
    out
}

/// What the result line says once an action is done.
pub fn done_text(language: crate::theme::Language, done: &GitActionDone) -> String {
    let mut parts = Vec::new();
    if let Some(commit) = &done.commit {
        parts.push(localized!(
            language,
            "Committed {commit}",
            "Commit creado: {commit}"
        ));
    }
    if let Some(pushed) = &done.pushed {
        parts.push(localized!(
            language,
            "pushed to {pushed}",
            "cambios enviados a {pushed}"
        ));
    }
    if let Some(pr) = &done.pr {
        parts.push(localized!(
            language,
            "pull request #{} is open",
            "solicitud de cambio #{} abierta",
            pr.number
        ));
    }
    if parts.is_empty() {
        return language.tr("Nothing to do").into();
    }
    let mut text = parts.join(", ");
    if let Some(first) = text.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    text
}

impl State {
    fn actions_send(&mut self, command: Command, pending: Pending) -> Option<RequestId> {
        let outbox = self.outbox.clone()?;
        let id = outbox.send(command);
        self.git.actions.pending.insert(id.clone(), pending);
        Some(id)
    }

    /// The selected thread's pull request, from the shell (or its open view).
    pub fn thread_pr(&self) -> Option<&ThreadPr> {
        let id = self.selected.as_ref()?;
        self.store
            .threads
            .get(id)
            .and_then(|v| v.thread.pr.as_ref())
            .or_else(|| self.store.shell.thread(id).and_then(|t| t.pr.as_ref()))
    }

    /// Whether the selected thread's machine can open pull requests; asks once per thread.
    pub fn thread_forge(&self) -> Forge {
        self.selected
            .as_ref()
            .and_then(|t| self.git.actions.forge.get(t))
            .cloned()
            .unwrap_or_default()
    }

    pub(super) fn check_forge_again(&mut self) {
        if let Some(thread) = &self.selected {
            if self
                .git
                .actions
                .pending
                .values()
                .any(|p| matches!(p, Pending::Forge { thread: t } if t == thread))
            {
                return;
            }
            self.git.actions.forge_asked.remove(thread);
            self.ask_forge();
        }
    }

    /// Asks the selected thread's machine about pull requests, once per thread.
    pub fn ask_forge(&mut self) {
        if !self.repositories().is_empty() {
            return;
        }
        let Some(thread) = self.selected.clone() else {
            return;
        };
        if self.git_status().is_none_or(|s| !s.repo) || !self.git.actions.forge_asked.insert(thread.clone()) {
            return;
        }
        let sent = self.actions_send(
            Command::GitForge {
                thread: thread.clone(),
            },
            Pending::Forge {
                thread: thread.clone(),
            },
        );
        if sent.is_none() {
            self.git.actions.forge_asked.remove(&thread);
        }
    }

    /// What the control decides from, for the selected thread.
    pub fn action_facts(&self) -> Option<Facts<'_>> {
        if !self.repositories().is_empty() {
            return None;
        }
        let status = self.git_status().filter(|s| s.repo)?;
        let thread = self.selected.as_ref()?;
        let busy = self.git.actions.running.contains(thread)
            || self
                .git
                .actions
                .sheet
                .as_ref()
                .is_some_and(|s| s.running && &s.thread == thread);
        Some(Facts {
            status,
            pr: self.thread_pr(),
            forge: self.thread_forge().ready(),
            busy,
        })
    }

    /// Push waits for a review. Commits read the file list separately from the model draft.
    pub fn git_act(&mut self, action: GitAction) {
        self.git.actions.menu = false;
        let Some(thread) = self.selected.clone() else {
            return;
        };
        let mut sheet = Sheet::new(thread.clone(), action);
        if matches!(
            action,
            GitAction::Push | GitAction::Commit | GitAction::CommitPush
        ) {
            let command = if action == GitAction::Push {
                Command::GitPushPreview {
                    thread: thread.clone(),
                }
            } else {
                Command::GitDiff {
                    thread: thread.clone(),
                    diff: ftll_protocol::git::DiffKind::Uncommitted,
                }
            };
            sheet.reading = self.actions_send(command, Pending::Review { thread });
            if sheet.reading.is_none() {
                sheet.error = Some(self.tr("Disconnected").into());
            }
        }
        if action == GitAction::Push {
            self.git.actions.generation += 1;
            sheet.generation = self.git.actions.generation;
            self.git.actions.sheet = Some(sheet);
            return;
        }
        if action == GitAction::CreatePr
            && let Some(status) = self.git_status()
            && let Some(base) = &status.base
        {
            let name = status
                .remote
                .as_deref()
                .and_then(|r| base.strip_prefix(&format!("{r}/")))
                .unwrap_or(base);
            sheet.base = TextEdit::new(name);
            sheet.default_base = name.to_owned();
        }
        let disconnected = sheet.error.is_some();
        self.git.actions.sheet = Some(sheet);
        if !disconnected {
            self.write_again();
        }
    }

    pub(super) fn git_connect(&mut self) {
        self.git.actions.menu = false;
        if let Some(thread) = self.selected.clone() {
            let mut sheet = Sheet::new(thread, GitAction::CreatePr);
            sheet.connect = true;
            self.git.actions.sheet = Some(sheet);
        }
    }

    pub(super) fn write_manually(&mut self) {
        self.git.actions.generation += 1;
        if let Some(sheet) = &mut self.git.actions.sheet {
            sheet.generation = self.git.actions.generation;
            sheet.writing = false;
        }
    }

    /// Runs the quick action, or opens the menu when it can't run (its reasons are there).
    pub fn git_quick(&mut self) {
        match self.action_facts().map(|f| quick(&f)) {
            Some(Quick {
                action: Some(action), ..
            }) => self.git_act(action),
            _ => self.git.actions.menu = true,
        }
    }

    pub fn toggle_actions_menu(&mut self) {
        self.git.actions.menu = !self.git.actions.menu;
    }

    pub fn close_actions_menu(&mut self) {
        self.git.actions.menu = false;
    }

    /// Leave the editor intact while choosing a text model, including the user's selections.
    pub(crate) fn visible_sheet(&self) -> Option<&Sheet> {
        self.git
            .actions
            .sheet
            .as_ref()
            .filter(|sheet| !self.sidebar.settings && self.selected.as_ref() == Some(&sheet.thread))
    }

    /// Asks the text model for the sheet's messages again.
    pub fn write_again(&mut self) {
        self.git.actions.generation += 1;
        let generation = self.git.actions.generation;
        let Some(sheet) = &mut self.git.actions.sheet else {
            return;
        };
        sheet.generation = generation;
        sheet.writing = true;
        sheet.unwritten = None;
        sheet.error = None;
        let command = Command::GitMessage {
            thread: sheet.thread.clone(),
            action: sheet.action,
        };
        let thread = sheet.thread.clone();
        if self
            .actions_send(command, Pending::Message { thread, generation })
            .is_none()
            && let Some(sheet) = &mut self.git.actions.sheet
        {
            sheet.writing = false;
        }
    }

    /// Closes the sheet. A draft or an action still out lands nowhere.
    pub fn close_sheet(&mut self) {
        if self.git.actions.sheet.as_ref().is_some_and(|s| s.running) {
            return;
        }
        self.git.actions.sheet = None;
        self.git.actions.hook_preview = None;
        self.git.actions.generation += 1;
    }

    pub(super) fn choose_pr_base(&mut self) {
        let Some(remote) = self.git_status().and_then(|s| s.remote.clone()) else {
            return;
        };
        let Some(sheet) = self.git.actions.sheet.as_mut() else {
            return;
        };
        if sheet.bases.take().is_some() {
            return;
        }
        let thread = sheet.thread.clone();
        let generation = sheet.generation;
        self.actions_send(
            Command::GitRefs {
                thread: thread.clone(),
                query: None,
                limit: 200,
            },
            Pending::Bases {
                thread,
                generation,
                remote,
            },
        );
    }

    pub fn toggle_pr_draft(&mut self) {
        if let Some(sheet) = &mut self.git.actions.sheet {
            sheet.draft = !sheet.draft;
        }
    }

    /// Runs the sheet's action with what its fields hold now.
    pub fn run_sheet(&mut self) {
        self.submit_sheet(None);
    }

    pub(super) fn toggle_hook(&mut self, hooks: ftll_protocol::git::PushHooks, index: u32) {
        let digest = hooks.digest.clone();
        if self
            .git
            .actions
            .hook_preview
            .take()
            .is_some_and(|(d, i, _)| d == digest && i == index)
        {
            return;
        }
        let sent = self.actions_send(
            Command::Repo(ftll_protocol::repo::Command::GitHookPreview { hooks, index }),
            Pending::HookPreview {
                digest: digest.clone(),
                index,
            },
        );
        self.git.actions.hook_preview = Some((
            digest,
            index,
            if sent.is_some() {
                self.tr("Reading…")
            } else {
                self.tr("Disconnected")
            }
            .into(),
        ));
    }

    pub(super) fn submit_sheet(&mut self, approve: Option<ftll_protocol::git::HookChoice>) {
        let Some(sheet) = self.visible_sheet() else {
            return;
        };
        if sheet.running || !sheet.ready() || approve.is_some() != sheet.hooks.is_some() {
            return;
        }
        let commit = sheet.action.commits().then(|| CommitMessage {
            subject: sheet.subject.text.trim().to_owned(),
            body: sheet.body.text.trim().to_owned(),
        });
        let pr = sheet.action.opens_pr().then(|| PrText {
            base: (!sheet.base.text.trim().is_empty()).then(|| sheet.base.text.trim().to_owned()),
            title: sheet.title.text.trim().to_owned(),
            body: sheet.pr_body.text.trim().to_owned(),
            draft: sheet.draft,
        });
        let command = Command::GitAction {
            paths: (!sheet.files.is_empty()).then(|| {
                sheet
                    .files
                    .iter()
                    .filter(|f| f.checked)
                    .flat_map(|f| std::iter::once(f.path.clone()).chain(f.old.clone()))
                    .collect()
            }),
            reviewed: sheet.preview.as_ref().map(|p| p.digest.clone()),
            thread: sheet.thread.clone(),
            action: sheet.action,
            commit,
            pr,
            approved_hooks: sheet.hooks.as_ref().zip(approve).map(|(h, choice)| {
                ftll_protocol::git::HookApproval {
                    digest: h.digest.clone(),
                    choice,
                }
            }),
        };
        let pending = Pending::Run {
            thread: sheet.thread.clone(),
            generation: sheet.generation,
        };
        if self.actions_send(command, pending).is_some()
            && let Some(sheet) = &mut self.git.actions.sheet
        {
            sheet.running = true;
            sheet.writing = false;
            sheet.error = None;
        }
    }

    /// Links the pull request typed in the Pull request tab.
    pub fn link_pr(&mut self) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        let pr = self.git.actions.link.text.trim().to_owned();
        if pr.is_empty() {
            return;
        }
        self.git.actions.link_error = None;
        self.actions_send(
            Command::GitPrLink {
                thread: thread.clone(),
                pr,
            },
            Pending::Link { thread },
        );
    }

    pub(super) fn pr_change(&mut self, make: impl FnOnce(ThreadId) -> Command) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        self.actions_send(make(thread.clone()), Pending::Change { thread });
    }

    pub fn unlink_pr(&mut self) {
        self.pr_change(|thread| Command::GitPrUnlink { thread });
    }

    pub fn refresh_pr(&mut self) {
        self.pr_change(|thread| Command::GitPrRefresh { thread });
    }

    /// Watches the linked pull request for the agent, or stops.
    pub fn toggle_pr_watch(&mut self) {
        let watch = !self.thread_pr().is_some_and(|p| p.watch);
        self.pr_change(|thread| Command::GitPrWatch { thread, watch });
    }

    /// Opens Work on a pull request for the selected thread's project.
    pub fn open_work_on_pr(&mut self) {
        self.git.actions.menu = false;
        let Some(project) = self.selected_project() else {
            return;
        };
        self.git.actions.work = Some(Work::new(project));
    }

    pub fn close_work_on_pr(&mut self) {
        if self.git.actions.work.as_ref().is_some_and(|w| w.making) {
            return;
        }
        self.git.actions.work = None;
        self.git
            .actions
            .pending
            .retain(|_, op| !matches!(op, Pending::Resolve { .. } | Pending::Worktrees));
    }

    pub(crate) fn work_from_review(&mut self) {
        let (Some(project), Some(page)) = (self.pulls.open.clone(), self.pulls.page.as_ref()) else {
            return;
        };
        let mut work = Work::new(project.clone());
        work.field = TextEdit::new(page.row.number.to_string());
        work.setup = Some(WorkSetup {
            head: page.row.head.clone(),
            oid: page.head_oid.clone(),
            ..Default::default()
        });
        self.git.actions.work = Some(work);
        self.find_pr();
        self.actions_send(
            Command::GitWorktrees {
                project,
                thread: None,
                machine: None,
            },
            Pending::Worktrees,
        );
    }

    /// Looks the typed pull request up.
    pub fn find_pr(&mut self) {
        let Some(work) = &mut self.git.actions.work else {
            return;
        };
        let query = work.field.text.trim().to_owned();
        if query.is_empty() || work.making {
            return;
        }
        work.finding = true;
        work.found = None;
        work.error = None;
        let project = work.project.clone();
        let command = Command::GitPrResolve {
            project,
            pr: query.clone(),
        };
        self.git
            .actions
            .pending
            .retain(|_, op| !matches!(op, Pending::Resolve { .. }));
        if self.actions_send(command, Pending::Resolve { query }).is_none()
            && let Some(work) = &mut self.git.actions.work
        {
            work.finding = false;
        }
    }

    /// A PR worktree is linked on creation. An existing checkout needs a separate link
    /// before the first message can reach the agent.
    pub fn work_on_pr(&mut self) {
        let language = self.language();
        let Some(work) = &mut self.git.actions.work else {
            return;
        };
        let Some(found) = &work.found else { return };
        if work.making {
            return;
        }
        let mut workspace = WorkspaceChoice::PullRequest { number: found.number };
        let (brief, start) = if let Some(setup) = &work.setup {
            let message = setup.message.text.trim();
            if message.is_empty() || message.chars().count() > ftll_protocol::composer::MAX_PROMPT_CHARS {
                work.error = Some(if message.is_empty() {
                    localized!(language, "Write a first message.", "Escribe un primer mensaje.")
                } else {
                    localized!(
                        language,
                        "Shorten the first message.",
                        "Acorta el primer mensaje."
                    )
                });
                return;
            }
            if let Some(path) = &setup.path {
                workspace = WorkspaceChoice::Worktree { path: path.clone() };
            }
            (message.to_owned(), Some(found.number))
        } else {
            (brief(found), None)
        };
        work.making = true;
        work.error = None;
        let command = Command::ThreadCreate {
            project: work.project.clone(),
            title: Some(format!("#{} {}", found.number, found.title)),
            model: None,
            workspace,
        };
        if self
            .actions_send(command, Pending::Make { brief, start })
            .is_none()
            && let Some(work) = &mut self.git.actions.work
        {
            work.making = false;
            work.error = Some(language.tr("Not connected to this machine yet.").to_owned());
        }
    }

    fn open_pr_thread(&mut self, thread: ThreadId, message: String, start: bool) {
        self.git.actions.work = None;
        self.select(thread);
        self.composer.set_draft(message);
        if start {
            self.send_message();
        }
    }

    /// Notes what an update means for git actions, before the store applies it.
    pub fn actions_update(&mut self, update: &Update) {
        let language = self.keys.remembered.language;
        let (request, reply) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error.message.clone())),
            _ => return,
        };
        super::autopilot::replied(self, request, &reply);
        let Some(pending) = self.git.actions.pending.remove(request) else {
            return;
        };
        let a = &mut self.git.actions;
        match pending {
            Pending::Review { thread } => {
                let Some(sheet) = a
                    .sheet
                    .as_mut()
                    .filter(|sheet| sheet.thread == thread && sheet.reading.as_ref() == Some(request))
                else {
                    return;
                };
                sheet.reading = None;
                match reply {
                    Ok(Reply::GitPushPreview { preview }) => sheet.preview = Some(preview.clone()),
                    Ok(Reply::Diff { diff }) => {
                        if diff.files.is_empty() {
                            sheet.error = Some(language.tr("There are no changes to commit.").into());
                        }
                        sheet.files = diff
                            .files
                            .iter()
                            .map(|file| CommitFile {
                                path: file.path.clone(),
                                old: file
                                    .old_path
                                    .clone()
                                    .filter(|_| file.change == ftll_protocol::git::FileChange::Renamed),
                                additions: file.additions,
                                deletions: file.deletions,
                                checked: true,
                            })
                            .collect();
                    }
                    Err(message) => sheet.error = Some(message),
                    _ => {}
                }
            }
            Pending::HookPreview { digest, index } => {
                if let Some((d, i, text)) = &mut a.hook_preview
                    && *d == digest
                    && *i == index
                {
                    *text = match reply {
                        Ok(Reply::Repo(ftll_protocol::repo::Reply::GitHookPreview { text })) => text.clone(),
                        Err(message) => message,
                        _ => language.tr("Could not read the hook.").into(),
                    };
                }
            }
            Pending::Forge { thread } => match reply {
                Ok(Reply::Forge { forge }) => {
                    if forge.ready() && a.sheet.as_ref().is_some_and(|s| s.thread == thread && s.connect) {
                        a.sheet = None;
                    }
                    a.forge.insert(thread, forge.clone());
                }
                // Ask again next time.
                _ => {
                    a.forge_asked.remove(&thread);
                }
            },
            Pending::Bases {
                thread,
                generation,
                remote,
            } => {
                let Some(sheet) = a
                    .sheet
                    .as_mut()
                    .filter(|s| s.thread == thread && s.generation == generation)
                else {
                    return;
                };
                match reply {
                    Ok(Reply::GitRefs { refs, .. }) => {
                        let prefix = format!("{remote}/");
                        let mut names = vec![sheet.default_base.clone()];
                        for r in refs.iter().filter(|r| !r.current) {
                            if let Some(name) = r.upstream.as_deref().unwrap_or(&r.name).strip_prefix(&prefix)
                                && ftll_protocol::repos::branch_ok(name)
                                && !names.iter().any(|v| v == name)
                            {
                                names.push(name.into());
                            }
                        }
                        names.retain(|n| !n.is_empty());
                        sheet.bases = Some(names);
                    }
                    Err(message) => sheet.error = Some(message),
                    _ => {}
                }
            }
            Pending::Message { thread, generation } => {
                let unwritten = match &reply {
                    Ok(Reply::GitMessage { message }) => message.unwritten.as_deref(),
                    Err(why) => Some(why.as_str()),
                    _ => None,
                }
                .map(|why| self.draft_problem(&thread, why));
                let Some(sheet) = self
                    .git
                    .actions
                    .sheet
                    .as_mut()
                    .filter(|s| s.thread == thread && s.generation == generation)
                else {
                    return;
                };
                sheet.writing = false;
                sheet.unwritten = unwritten;
                if let Ok(Reply::GitMessage { message }) = reply {
                    let mut fill = |i: usize, field: &mut TextEdit, text: &str| {
                        if !text.is_empty() && field.text == sheet.written[i] {
                            *field = TextEdit::new(text);
                            text.clone_into(&mut sheet.written[i]);
                        }
                    };
                    if let Some(c) = &message.commit {
                        fill(0, &mut sheet.subject, &c.subject);
                        fill(1, &mut sheet.body, &c.body);
                    }
                    if let Some(p) = &message.pr {
                        fill(2, &mut sheet.title, &p.title);
                        fill(3, &mut sheet.pr_body, &p.body);
                    }
                }
            }
            Pending::Run { thread, generation } => {
                a.running.remove(&thread);
                let in_sheet = a
                    .sheet
                    .as_ref()
                    .is_some_and(|s| s.thread == thread && s.generation == generation && s.running);
                match reply {
                    Ok(Reply::PushHooks { hooks }) => {
                        if self.selected.as_ref() != Some(&thread) {
                            if in_sheet {
                                a.sheet = None;
                            }
                            return;
                        }
                        if !in_sheet {
                            if a.sheet.is_some() || a.generation != generation {
                                return;
                            }
                            let mut sheet = Sheet::new(thread, GitAction::Push);
                            sheet.generation = generation;
                            a.sheet = Some(sheet);
                        }
                        a.hook_preview = None;
                        if let Some(sheet) = &mut a.sheet {
                            sheet.running = false;
                            sheet.remember_hooks = false;
                            if let Some(preview) = &hooks.preview {
                                sheet.preview = Some(preview.clone());
                            }
                            sheet.hooks = Some(hooks.clone());
                        }
                    }
                    Ok(Reply::GitActionDone { done }) => {
                        if in_sheet {
                            a.sheet = None;
                        }
                        a.said = Some(Said {
                            thread,
                            text: done_text(language, done),
                            failed: false,
                        });
                    }
                    Ok(_) => {}
                    Err(message) if in_sheet => {
                        if let Some(sheet) = &mut a.sheet {
                            sheet.running = false;
                            sheet.hooks = None;
                            sheet.error = Some(message);
                        }
                    }
                    Err(message) => {
                        a.said = Some(Said {
                            thread,
                            text: message,
                            failed: true,
                        });
                    }
                }
            }
            Pending::Link { thread } => match reply {
                Ok(_) => {
                    a.link = TextEdit::default();
                    a.link_error = None;
                }
                Err(message) if self.selected.as_ref() == Some(&thread) => a.link_error = Some(message),
                Err(_) => {}
            },
            Pending::Change { thread } => {
                if let Err(message) = reply {
                    a.said = Some(Said {
                        thread,
                        text: message,
                        failed: true,
                    });
                }
            }
            Pending::Worktrees => {
                if let Some(setup) = a.work.as_mut().and_then(|w| w.setup.as_mut()) {
                    setup.paths = Some(match reply {
                        Ok(Reply::Worktrees { worktrees }) => Ok(worktrees
                            .iter()
                            .filter(|t| {
                                !setup.oid.is_empty()
                                    && t.head.as_deref() == Some(&setup.oid)
                                    && t.branch.as_deref() == Some(&setup.head)
                            })
                            .map(|t| t.path.clone())
                            .collect()),
                        Err(message) => Err(message),
                        Ok(_) => return,
                    });
                }
            }
            Pending::Resolve { query } => {
                let Some(work) = a.work.as_mut().filter(|w| w.field.text.trim() == query) else {
                    return;
                };
                work.finding = false;
                match reply {
                    Ok(Reply::PullRequest { pr })
                        if work.setup.as_ref().is_some_and(|setup| {
                            !pr.state.is_open() || setup.head != pr.head || pr.number.to_string() != query
                        }) =>
                    {
                        work.error = Some(localized!(
                            language,
                            "The pull request changed. Open it again.",
                            "La solicitud cambió. Vuelve a abrirla."
                        ))
                    }
                    Ok(Reply::PullRequest { pr }) => work.found = Some(pr.clone()),
                    Ok(_) => {}
                    Err(message) => work.error = Some(message),
                }
            }
            Pending::LinkWork { thread, message } => {
                let linked = matches!(reply, Ok(Reply::Accepted));
                self.open_pr_thread(thread, message, linked);
                if !linked {
                    self.notice = Some(localized!(
                        language,
                        "The thread opened without a PR link. Your message is still a draft.",
                        "El hilo se abrió sin enlace. Tu mensaje sigue en borrador."
                    ));
                }
            }
            Pending::Make { brief, start } => match reply {
                Ok(Reply::Thread { thread }) => {
                    let id = thread.id.clone();
                    if let Some(number) = start
                        && thread.pr.as_ref().map(|p| p.number) != Some(number)
                    {
                        let command = Command::GitPrLink {
                            thread: id.clone(),
                            pr: number.to_string(),
                        };
                        if self
                            .actions_send(
                                command,
                                Pending::LinkWork {
                                    thread: id.clone(),
                                    message: brief.clone(),
                                },
                            )
                            .is_none()
                        {
                            self.open_pr_thread(id, brief, false);
                            self.notice = Some(language.tr("Not connected to this machine yet.").to_owned());
                        }
                    } else {
                        self.open_pr_thread(id, brief, start.is_some());
                    }
                }
                Ok(_) => {}
                Err(message) => {
                    if let Some(work) = &mut a.work {
                        work.making = false;
                        work.error = Some(message);
                    }
                }
            },
        }
    }

    /// Drops the result line once it is about another thread.
    pub fn dismiss_said(&mut self) {
        self.git.actions.said = None;
    }
}

impl Actions {
    /// Motion (A1): whether `request` is an act the user waits on (a message written, a commit or
    /// push done, a link, a pull request found, a thread made), not the forge check in the back.
    pub(crate) fn waits_on(&self, request: &RequestId) -> bool {
        self.pending
            .get(request)
            .is_some_and(|p| !matches!(p, Pending::Forge { .. }))
    }
}

/// How a pull request's state reads.
pub fn state_text(state: PrState) -> &'static str {
    match state {
        PrState::Open => "Open",
        PrState::Draft => "Draft",
        PrState::Merged => "Merged",
        PrState::Closed => "Closed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(branch: Option<&str>) -> GitStatus {
        GitStatus {
            repo: true,
            branch: branch.map(Into::into),
            upstream: branch.map(|b| format!("origin/{b}")),
            remote: Some("origin".into()),
            base: Some("origin/main".into()),
            ahead_of_base: Some(0),
            ..GitStatus::default()
        }
    }

    fn facts<'a>(status: &'a GitStatus, pr: Option<&'a ThreadPr>) -> Facts<'a> {
        Facts {
            status,
            pr,
            forge: true,
            busy: false,
        }
    }

    #[test]
    fn the_quick_action_follows_the_branch() {
        // Changes on a feature branch: commit, push and open a pull request.
        let mut s = status(Some("feat/x"));
        s.unstaged = 2;
        assert_eq!(quick(&facts(&s, None)).action, Some(GitAction::CommitPushPr));
        // With a pull request open already, commit and push.
        let pr = ThreadPr {
            number: 1,
            ..ThreadPr::default()
        };
        assert_eq!(quick(&facts(&s, Some(&pr))).action, Some(GitAction::CommitPush));
        // On the base branch: never a pull request.
        let mut main = status(Some("main"));
        main.unstaged = 1;
        assert_eq!(quick(&facts(&main, None)).action, Some(GitAction::CommitPush));
        // Without gh: commit and push.
        let no_forge = Facts {
            forge: false,
            ..facts(&s, None)
        };
        assert_eq!(quick(&no_forge).action, Some(GitAction::CommitPush));
        // Behind: commit only.
        s.behind = 1;
        assert_eq!(quick(&facts(&s, None)).action, Some(GitAction::Commit));
    }

    #[test]
    fn a_clean_branch_pushes_or_opens_a_pull_request_or_says_why_not() {
        let mut s = status(Some("feat/x"));
        assert_eq!(quick(&facts(&s, None)).hint, Some(UP_TO_DATE));
        s.ahead = 1;
        s.ahead_of_base = Some(1);
        assert_eq!(quick(&facts(&s, None)).action, Some(GitAction::CreatePr));
        s.behind = 2;
        assert!(quick(&facts(&s, None)).hint.unwrap().contains("diverged"));
        // Pushed already, no pull request yet.
        let mut pushed = status(Some("feat/x"));
        pushed.ahead_of_base = Some(3);
        assert_eq!(quick(&facts(&pushed, None)).action, Some(GitAction::CreatePr));
        // A new branch with no upstream and commits of its own.
        let mut new = status(Some("feat/y"));
        new.upstream = None;
        new.ahead_of_base = Some(2);
        assert_eq!(quick(&facts(&new, None)).action, Some(GitAction::CreatePr));
        // Detached.
        assert_eq!(quick(&facts(&status(None), None)).hint, Some(NO_BRANCH));
        // Busy.
        let busy = Facts {
            busy: true,
            ..facts(&s, None)
        };
        assert_eq!(quick(&busy).hint, Some(BUSY));
    }

    #[test]
    fn the_menu_says_why_each_action_cant_run() {
        let s = status(Some("main"));
        let listed = items(&facts(&s, None));
        let labels: Vec<_> = listed.iter().map(|i| i.label).collect();
        assert_eq!(labels, ["Commit", "Push", "Create pull request"]);
        assert!(listed.iter().all(|i| i.disabled.is_some()));
        assert!(listed[2].disabled.unwrap().contains("base branch"));
        // No pull request item while one is open, or without gh.
        let pr = ThreadPr {
            number: 1,
            ..ThreadPr::default()
        };
        assert_eq!(items(&facts(&s, Some(&pr))).len(), 2);
        let no_forge = Facts {
            forge: false,
            ..facts(&s, None)
        };
        assert_eq!(items(&no_forge).len(), 2);
    }

    #[test]
    fn results_and_briefs_read_as_sentences() {
        let done = GitActionDone {
            commit: Some("abc1234".into()),
            pushed: Some("origin/feat/x".into()),
            pr: Some(ThreadPr {
                number: 12,
                ..ThreadPr::default()
            }),
        };
        assert_eq!(
            done_text(crate::theme::Language::English, &done),
            "Committed abc1234, pushed to origin/feat/x, pull request #12 is open"
        );
        let pushed = GitActionDone {
            pushed: Some("origin/main".into()),
            ..GitActionDone::default()
        };
        assert_eq!(
            done_text(crate::theme::Language::English, &pushed),
            "Pushed to origin/main"
        );
        let info = PrInfo {
            number: 12,
            url: "https://github.com/o/r/pull/12".into(),
            title: "Add a thing".into(),
            head: "feat/x".into(),
            base: "main".into(),
            body: "Line one\nLine two".into(),
            ..PrInfo::default()
        };
        let text = brief(&info);
        assert!(text.starts_with("This thread works on pull request #12"));
        assert!(text.contains("> Line one\n> Line two\n"));
        assert!(!text.contains('—'));
    }
}
