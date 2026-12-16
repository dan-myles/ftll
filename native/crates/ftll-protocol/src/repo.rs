//! Repository work on a machine: a repository's own config and the scripts it names, cloning a
//! repository as a new project, pulling and starting one, and putting a thread's files back as
//! they were before a turn.
//!
//! - **Repo config.** `ftll.json` at the repository root, or T3 Code's `t3.json` when there is no
//!   `ftll.json`, so a repository set up for T3 Code works as it is. It names scripts: a setup run
//!   when a worktree is made, named ones (dev, test) run from the app, ones run each time a
//!   thread settles, and a preview address. A repository's scripts are its own code, so they run
//!   only once the user trusted the project ([`crate::ProjectTrust::Trusted`]), the same choice
//!   its OpenCode config waits on.
//! - **Scripts** run in the thread's terminals on its machine ([`crate::terminal`]), one terminal
//!   per script (`script-<id>`), so they keep running with no app attached and an app attaches to
//!   them again by that id. While one runs, the machine looks for the TCP ports its processes
//!   listen on. Stop ends its terminal and everything it started.
//! - **Clone** is a job on the machine that owns the new checkout: progress, cancel, and the
//!   project added when it is done. A job outlives the app that started it; `clone.list` finds it
//!   again.
//! - **Restore** puts a thread's files back as its checkpoint before a turn had them. The app
//!   asks for the plan first (`git.restore_plan`) and shows every file that changes, saying which
//!   hold work no turn made; the restore names the plan's `now`, so files that changed since are
//!   refused rather than lost. The files as they were are kept under a ref, and the thread's
//!   transcript records the restore.
//!
//! - **New and publish** (N1): a project from nothing (`project.create`: a folder, `git init`, a
//!   README and a first commit), and a project's repository made on GitHub and pushed
//!   (`git.publish`, through the machine's `gh`).
//!
//! Wire names: `scripts.*`, `clone.*`, `project.create`, and `git.pull`, `git.init`,
//! `git.restore_plan`, `git.restore`, `git.publish`.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{MachineId, ProjectId, RunId, ThreadId};
use crate::placement::Target;
use crate::terminal::{Status, TerminalId};

/// The repo config files, in the order they are looked for.
pub const CONFIG_FILES: [&str; 2] = ["ftll.json", "t3.json"];
/// The largest repo config a machine reads.
pub const MAX_CONFIG_BYTES: u64 = 256 * 1024;
/// The most scripts a repo config may name (T3 Code's limit).
pub const MAX_SCRIPTS: usize = 50;
/// The longest script command (T3 Code's limit).
pub const MAX_COMMAND: usize = 4096;
/// The longest script name.
pub const MAX_NAME: usize = 80;
/// The most listening ports reported for one script.
pub const MAX_PORTS: usize = 16;
/// The longest URL a clone or a preview may name.
pub const MAX_URL: usize = 2048;
/// The most files a restore plan lists; the rest are counted.
pub const MAX_RESTORE_FILES: usize = 1000;
/// The most repositories `clone.repos` lists.
pub const MAX_REPOS: u32 = 100;
/// Clones one machine runs at once.
pub const MAX_CLONES: usize = 4;
/// The longest a clone's progress detail or error is.
pub const MAX_DETAIL: usize = 1000;

/// Where a restore keeps the versions it replaced: `refs/ftll/restores/<thread>/<n>`.
pub const RESTORE_REFS: &str = "refs/ftll/restores/";

/// The ref a restore's notice names, so its Undo can name it back.
pub fn restore_ref(notice: &str) -> Option<&str> {
    let at = notice.find(RESTORE_REFS)?;
    let rest = &notice[at..];
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || "/_-".contains(c)))
        .unwrap_or(rest.len());
    Some(&rest[..end])
}

/// The prefix of a script's terminal id: `script-<id>`.
pub const SCRIPT_TERMINAL: &str = "script-";

/// The icon a script shows, as T3 Code names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Icon {
    #[default]
    Play,
    Test,
    Lint,
    Configure,
    Build,
    Debug,
}

/// One script of a repo config.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Script {
    /// Unique in its config: a slug of its name.
    pub id: String,
    pub name: String,
    /// A shell command, run in a terminal at the thread's folder.
    pub command: String,
    #[serde(default)]
    pub icon: Icon,
    /// Runs when a new thread's worktree is made.
    #[serde(default)]
    pub run_on_worktree_create: bool,
    /// Runs in a thread's worktree each time the thread settles (its turn ended). Threads in the
    /// project's own folder skip it.
    #[serde(default)]
    pub run_on_settle: bool,
    /// Stops when the thread settles.
    #[serde(default)]
    pub stop_on_settle: bool,
    /// Where the app it serves can be seen once it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_url: Option<String>,
}

impl Script {
    /// The terminal it runs in.
    pub fn terminal(&self) -> TerminalId {
        terminal_of(&self.id)
    }
}

/// The terminal script `id` runs in.
pub fn terminal_of(id: &str) -> TerminalId {
    TerminalId::parse(&format!("{SCRIPT_TERMINAL}{id}"))
        .unwrap_or_else(|| TerminalId::parse("script-x").expect("a terminal id"))
}

/// A repository's config, as read.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RepoConfig {
    /// The file it came from: `ftll.json` or `t3.json`.
    pub file: String,
    pub scripts: Vec<Script>,
    /// Entries left out, and why, in plain words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<String>,
}

impl RepoConfig {
    pub fn script(&self, id: &str) -> Option<&Script> {
        self.scripts.iter().find(|s| s.id == id)
    }
}

/// The two editable commands in the project's checkout. The revision includes
/// the selected file's name and every byte, including fields the sheet hides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectScripts {
    pub file: String,
    pub revision: String,
    pub setup: String,
    pub run: String,
}

/// Why a script runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// The user ran it.
    #[default]
    User,
    /// A new worktree was made.
    WorktreeCreated,
    /// The thread settled.
    Settled,
}

/// A script running, or that ran, in a thread's terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptRun {
    pub script: String,
    pub name: String,
    pub terminal: TerminalId,
    pub status: Status,
    /// TCP ports its processes listen on, lowest first, while it runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_url: Option<String>,
    pub why: Why,
    pub started_at: Millis,
}

/// A thread's scripts: what its repository names, whether they may run, and which run.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Scripts {
    pub config: Option<RepoConfig>,
    /// Why the config couldn't be read, when it couldn't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The user trusted the project, so its scripts may run.
    pub trusted: bool,
    pub runs: Vec<ScriptRun>,
}

/// How far a clone has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloneStage {
    #[default]
    Connecting,
    Counting,
    Compressing,
    Receiving,
    Resolving,
    Checkout,
}

impl CloneStage {
    pub fn label(self) -> &'static str {
        match self {
            CloneStage::Connecting => "Connecting",
            CloneStage::Counting => "Counting objects",
            CloneStage::Compressing => "Compressing objects",
            CloneStage::Receiving => "Receiving objects",
            CloneStage::Resolving => "Resolving deltas",
            CloneStage::Checkout => "Checking out files",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloneState {
    #[default]
    Running,
    /// Cloned, and added as `project`.
    Done,
    Failed,
    Cancelled,
}

impl CloneState {
    pub fn ended(self) -> bool {
        self != CloneState::Running
    }
}

/// One clone, on one machine.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CloneJob {
    pub id: String,
    /// The machine it runs on. A commander fills it in; a satellite leaves it empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineId>,
    pub url: String,
    /// The folder it clones into, on that machine.
    pub path: String,
    pub state: CloneState,
    pub stage: CloneStage,
    /// Of the current stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent: Option<u8>,
    /// Git's last progress line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub started_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Millis>,
}

/// A repository the machine's GitHub sign-in can see, for the clone dialog's picker.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HostRepo {
    /// `owner/name`.
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub url: String,
    pub private: bool,
}

/// What `git.pull` did.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Pulled {
    pub branch: String,
    pub before: String,
    pub after: String,
}

impl Pulled {
    pub fn changed(&self) -> bool {
        self.before != self.after
    }
}

/// One file a restore changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreFile {
    pub path: String,
    /// What the restore does to it: `Added` brings it back, `Deleted` removes it, `Modified`
    /// puts its old content back.
    pub change: crate::git::FileChange,
    /// It holds changes no turn made (the user's, since the thread's last turn ended), which
    /// the restore discards.
    pub yours: bool,
}

/// What restoring a thread's files to before a turn would do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestorePlan {
    pub run: RunId,
    /// The files as they are now (a tree): `git.restore` names it, and is refused if they changed
    /// since.
    pub now: String,
    /// At most [`MAX_RESTORE_FILES`], files holding work no turn made first.
    pub files: Vec<RestoreFile>,
    /// Files changed past the list.
    pub more: u32,
    /// How many files hold work no turn made.
    pub yours: u32,
    /// Turns after this one whose changes go too.
    pub later_turns: u32,
}

/// What `git.restore` did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restored {
    pub files: u32,
    /// The ref keeping the files as they were before the restore.
    pub kept: String,
}

/// Repository commands. Reading (`scripts.setup`, `scripts.list`, `clone.list`, `clone.repos`,
/// `git.restore_plan`) needs `read`; the rest needs `operate`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    // Project setup (P1)
    /// Read the checkout's setup and run commands, even before the first thread.
    #[serde(rename = "scripts.setup")]
    ScriptsSetup { project: ProjectId },
    /// Edit only these commands. An empty command clears that entry.
    #[serde(rename = "scripts.save_setup")]
    ScriptsSaveSetup {
        project: ProjectId,
        expect: String,
        setup: String,
        run: String,
    },
    /// The thread's repo config and its scripts' runs. Replies [`Reply::Scripts`].
    #[serde(rename = "scripts.list")]
    ScriptsList { thread: ThreadId },
    /// Runs `script` in its terminal, or answers the run already going. Refused with
    /// `Untrusted` until the user trusts the project. Replies [`Reply::ScriptRun`].
    #[serde(rename = "scripts.run")]
    ScriptsRun { thread: ThreadId, script: String },
    /// Stops `script`'s terminal and every process it started. Stopping one not running is
    /// accepted.
    #[serde(rename = "scripts.stop")]
    ScriptsStop { thread: ThreadId, script: String },
    /// Clones `url` into a new folder under `parent` (the machine's `~/Developer` when `None`)
    /// on `machine` (the home machine when `None`), then adds it as a project. Replies
    /// [`Reply::Clone`] at once; the job goes on in the background.
    #[serde(rename = "clone.start")]
    CloneStart {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
    },
    /// Clones on `machine`, or on every linked machine when `None` (asked of a commander).
    /// Replies [`Reply::Clones`].
    #[serde(rename = "clone.list")]
    CloneList {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
    },
    /// Stops a clone and removes what it wrote. Replies [`Reply::Clone`] as it ended.
    #[serde(rename = "clone.cancel")]
    CloneCancel {
        job: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
    },
    /// Repositories `machine`'s GitHub sign-in (`gh`) can see, matching `query`. Replies
    /// [`Reply::HostRepos`].
    #[serde(rename = "clone.repos")]
    CloneRepos {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        query: Option<String>,
    },
    /// Fast-forwards the thread's branch from its upstream. Refused while the thread's agent
    /// works there, and when the branch can't fast-forward. Replies [`Reply::Pulled`].
    #[serde(rename = "git.pull")]
    GitPull { thread: ThreadId },
    /// Makes the project's folder a git repository. One already is: accepted. With `remote`
    /// (G1), it becomes the repository's `origin` if it has none, so the project is that
    /// repository and any machine can run it.
    #[serde(rename = "git.init")]
    GitInit {
        project: ProjectId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        remote: Option<String>,
    },
    /// What restoring the thread's files to before `run` would change. Replies
    /// [`Reply::RestorePlan`].
    #[serde(rename = "git.restore_plan")]
    GitRestorePlan { thread: ThreadId, run: RunId },
    /// Puts the thread's files back as they were before `run`, if they are still as the plan
    /// named them (`expect`, its `now`). Refused while the agent works. Replies
    /// [`Reply::Restored`].
    #[serde(rename = "git.restore")]
    GitRestore {
        thread: ThreadId,
        run: RunId,
        expect: String,
    },
    /// Undoes a restore: the files go back to the versions it saved under `kept` (the ref its
    /// notice names), and the versions now are saved in turn, so the undo can be undone too.
    /// Refused while the agent works, and for a restore already undone. Replies
    /// [`Reply::Restored`].
    #[serde(rename = "git.restore_undo")]
    GitRestoreUndo { thread: ThreadId, kept: String },
    // New and publish (N1)
    /// A new project from nothing: the folder `parent/<slug of name>` (`parent` as for a clone),
    /// a git repository on `main` with a README and a first commit, added as a project on
    /// `machine` (the home machine when `None`). An empty or half-made folder from an earlier try
    /// is finished; any other folder there is refused. Replies [`Reply::Created`].
    #[serde(rename = "project.create")]
    ProjectCreate {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
    },
    /// Makes a repository for the project on its machine's forge (GitHub through `gh`), adds it
    /// as `origin` and pushes. Refused when the folder isn't a repository or has an `origin`
    /// already. Replies [`Reply::Published`].
    #[serde(rename = "git.publish")]
    GitPublish {
        project: ProjectId,
        /// The repository's name, `name` or `owner/name`; the project's folder name when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Private unless `false`.
        #[serde(default = "private")]
        private: bool,
        // Push hooks (N3)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        approved_hooks: Option<crate::git::HookApproval>,
    },
    /// Whose accounts a publish of the project can land under: its machine's GitHub sign-in
    /// and the organizations it belongs to. Replies [`Reply::PublishOwners`].
    #[serde(rename = "git.publish_owners")]
    GitPublishOwners { project: ProjectId },
    // Push hooks (N3)
    /// Fetch a bounded preview by index. No client-supplied path is read.
    #[serde(rename = "git.hook_preview")]
    GitHookPreview {
        hooks: crate::git::PushHooks,
        index: u32,
    },
}

/// The most organizations `git.publish_owners` lists.
pub const MAX_OWNERS: usize = 50;

fn private() -> bool {
    true
}

/// The longest name a new project or a published repository may have.
pub const MAX_PROJECT_NAME: usize = 100;

/// The folder a new project called `name` gets: lower case, words joined by `-`, only letters,
/// digits, `.`, `_` and `-`; `None` when nothing usable is left.
pub fn project_slug(name: &str) -> Option<String> {
    let mut slug = String::new();
    for c in name.trim().chars() {
        match c {
            c if c.is_ascii_alphanumeric() => slug.push(c.to_ascii_lowercase()),
            '.' | '_' | '-' => slug.push(c),
            c if c.is_whitespace() && !slug.ends_with('-') => slug.push('-'),
            _ => {}
        }
    }
    let slug = slug.trim_matches(['-', '.']).to_owned();
    (!slug.is_empty() && slug.len() <= MAX_PROJECT_NAME).then_some(slug)
}

impl Command {
    /// Reads keep no receipt, change nothing, and need `read`.
    pub fn is_read(&self) -> bool {
        matches!(
            self,
            Command::ScriptsSetup { .. }
                | Command::ScriptsList { .. }
                | Command::CloneList { .. }
                | Command::CloneRepos { .. }
                | Command::GitRestorePlan { .. }
                // New and publish (N1)
                | Command::GitPublishOwners { .. }
                | Command::GitHookPreview { .. }
        )
    }

    /// The machine a client named, for a commander to route to.
    pub fn machine(&self) -> Option<&MachineId> {
        match self {
            Command::CloneStart { machine, .. }
            | Command::CloneList { machine }
            | Command::CloneCancel { machine, .. }
            | Command::CloneRepos { machine, .. } => machine.as_ref(),
            // New and publish (N1)
            Command::ProjectCreate { machine, .. } => machine.as_ref(),
            _ => None,
        }
    }

    /// Where a commander sends it; a clone goes to [`Command::machine`] when it names one.
    pub fn target(&self) -> Target<'_> {
        match self {
            Command::ScriptsList { thread }
            | Command::ScriptsRun { thread, .. }
            | Command::ScriptsStop { thread, .. }
            | Command::GitPull { thread }
            | Command::GitRestorePlan { thread, .. }
            | Command::GitRestore { thread, .. }
            | Command::GitRestoreUndo { thread, .. } => Target::Thread(thread),
            Command::GitHookPreview { hooks, .. } => match &hooks.thread {
                Some(thread) => Target::Thread(thread),
                None => Target::Project(&hooks.project),
            },
            Command::ScriptsSetup { project }
            | Command::ScriptsSaveSetup { project, .. }
            | Command::GitInit { project, .. } => Target::Project(project),
            // New and publish (N1)
            Command::GitPublish { project, .. } | Command::GitPublishOwners { project } => {
                Target::Project(project)
            }
            Command::ProjectCreate { .. } => Target::Home,
            Command::CloneStart { .. }
            | Command::CloneList { .. }
            | Command::CloneCancel { .. }
            | Command::CloneRepos { .. } => Target::Home,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    // Push hooks (N3)
    #[serde(rename = "git.hook_preview")]
    GitHookPreview { text: String },
    // Project setup (P1)
    #[serde(rename = "repo.project_scripts")]
    ProjectScripts { scripts: ProjectScripts },
    #[serde(rename = "repo.scripts")]
    Scripts { scripts: Scripts },
    #[serde(rename = "repo.script_run")]
    ScriptRun { run: ScriptRun },
    #[serde(rename = "repo.clone")]
    Clone { job: CloneJob },
    #[serde(rename = "repo.clones")]
    Clones { jobs: Vec<CloneJob> },
    #[serde(rename = "repo.host_repos")]
    HostRepos {
        repos: Vec<HostRepo>,
        /// Why there are none to pick from (no `gh`, or not signed in), when that is why.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
    #[serde(rename = "repo.pulled")]
    Pulled { pulled: Pulled },
    #[serde(rename = "repo.restore_plan")]
    RestorePlan { plan: RestorePlan },
    #[serde(rename = "repo.restored")]
    Restored { restored: Restored },
    // New and publish (N1)
    #[serde(rename = "repo.created")]
    Created {
        project: crate::Project,
        /// What was left undone, in a sentence: no first commit when git has no name and email
        /// for its author.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    #[serde(rename = "repo.published")]
    Published {
        /// The new repository's web address.
        url: String,
    },
    #[serde(rename = "repo.publish_owners")]
    PublishOwners {
        /// The machine's GitHub sign-in, where a repository lands by default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        login: Option<String>,
        /// Organizations it belongs to, at most [`MAX_OWNERS`].
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        orgs: Vec<String>,
        /// Why there is nowhere to publish (no `gh`, or not signed in), when that is so.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
}

/// The name a clone of `url` gets: its last path part, without `.git`. `None` when there is
/// nothing usable.
pub fn repo_name(url: &str) -> Option<String> {
    let trimmed = url.trim().trim_end_matches('/');
    let last = trimmed.rsplit(['/', ':']).next()?;
    let name = last.strip_suffix(".git").unwrap_or(last);
    let ok = !name.is_empty()
        && name != "."
        && name != ".."
        && name.len() <= 100
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    ok.then(|| name.to_owned())
}

/// Whether `url` is one FTLL clones: https, ssh, `git@host:owner/repo`, or `file://`, with no
/// spaces or control characters and nothing git could read as an option.
pub fn clone_url_ok(url: &str) -> bool {
    let url = url.trim();
    // A scheme's URL names a path past its host.
    let scheme = ["https://", "http://", "ssh://", "git://", "file://"]
        .iter()
        .find_map(|s| url.strip_prefix(s))
        .is_some_and(|rest| rest.trim_end_matches('/').contains('/'));
    let scp = url.starts_with("git@") && url.contains(':');
    // A remote is copied to other machines. Allow an SSH user, never HTTP userinfo or a password.
    if let Some((scheme, rest)) = url.split_once("://")
        && let Some((user, _)) = rest.split('/').next().unwrap_or_default().rsplit_once('@')
        && (scheme != "ssh" || user.contains([':', '@']))
    {
        return false;
    }
    (scheme || scp)
        && url.len() <= MAX_URL
        && !url.starts_with('-')
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
        && !url.contains("::")
        && repo_name(url).is_some()
}

/// `owner/name` from a GitHub URL or shorthand, for a clone URL from the picker or a typed
/// `owner/name`.
pub fn github_url(text: &str) -> Option<String> {
    let text = text.trim();
    if clone_url_ok(text) {
        return Some(text.to_owned());
    }
    let (owner, name) = text.split_once('/')?;
    let part = |s: &str| {
        !s.is_empty()
            && s.len() <= 100
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            && !s.starts_with(['.', '-'])
    };
    (part(owner) && part(name)).then(|| format!("https://github.com/{owner}/{name}.git"))
}

/// A script id from its name: lowercase letters, digits and dashes.
pub fn script_id(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 40 {
            break;
        }
    }
    let out = out.trim_matches('-').to_owned();
    if out.is_empty() { "script".into() } else { out }
}

/// The scripts of a repo config file's text. `file` is its name. Entries that don't fit are
/// left out and said in [`RepoConfig::skipped`]; a file that isn't JSON at all is an error.
pub fn parse_config(file: &str, text: &str) -> Result<RepoConfig, String> {
    let value: serde_json::Value =
        serde_json::from_str(text).map_err(|error| format!("{file} isn't valid JSON: {error}"))?;
    let mut config = RepoConfig {
        file: file.to_owned(),
        ..RepoConfig::default()
    };
    let Some(entries) = value.get("scripts") else {
        return Ok(config);
    };
    let Some(entries) = entries.as_array() else {
        return Err(format!("{file}: \"scripts\" is a list"));
    };
    for (at, entry) in entries.iter().enumerate() {
        if config.scripts.len() >= MAX_SCRIPTS {
            config.skipped.push(format!(
                "{file} names more than {MAX_SCRIPTS} scripts; the rest are left out"
            ));
            break;
        }
        let text = |key: &str| {
            entry
                .get(key)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let flag = |key: &str| entry.get(key).and_then(|v| v.as_bool()).unwrap_or(false);
        let (Some(name), Some(command)) = (text("name"), text("command")) else {
            config
                .skipped
                .push(format!("script {} needs a name and a command", at + 1));
            continue;
        };
        if name.chars().count() > MAX_NAME || command.len() > MAX_COMMAND || command.contains('\0') {
            config.skipped.push(format!("“{name}” is too long"));
            continue;
        }
        let icon = entry
            .get("icon")
            .and_then(|v| serde_json::from_value::<Icon>(v.clone()).ok())
            .unwrap_or_default();
        let preview_url = text("previewUrl").filter(|url| {
            url.len() <= MAX_URL && (url.starts_with("http://") || url.starts_with("https://"))
        });
        let mut id = script_id(&name);
        let mut n = 2;
        while config.scripts.iter().any(|s| s.id == id) {
            id = format!("{}-{n}", script_id(&name));
            n += 1;
        }
        config.scripts.push(Script {
            id,
            name,
            command,
            icon,
            run_on_worktree_create: flag("runOnWorktreeCreate"),
            run_on_settle: flag("runOnSettle"),
            stop_on_settle: flag("stopOnSettle"),
            preview_url,
        });
    }
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_t3_json_reads_as_it_is_written_for_t3_code() {
        let text = r#"{
            "$schema": "https://t3.codes/schema/t3.json",
            "scripts": [
                { "name": "Setup", "command": "pnpm install", "icon": "configure", "runOnWorktreeCreate": true, "async": false },
                { "name": "Dev", "command": "pnpm dev", "previewUrl": "http://localhost:3000", "stopOnSettle": true },
                { "name": "Dev", "command": "pnpm dev --other" },
                { "name": "Clean", "command": "cargo clean", "icon": "nope", "runOnSettle": true },
                { "name": "", "command": "x" },
                { "name": "Bad preview", "command": "x", "previewUrl": "javascript:alert(1)" }
            ]
        }"#;
        let config = parse_config("t3.json", text).unwrap();
        let ids: Vec<&str> = config.scripts.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["setup", "dev", "dev-2", "clean", "bad-preview"]);
        assert!(config.scripts[0].run_on_worktree_create);
        assert_eq!(config.scripts[0].icon, Icon::Configure);
        assert_eq!(
            config.scripts[1].preview_url.as_deref(),
            Some("http://localhost:3000")
        );
        assert!(config.scripts[1].stop_on_settle);
        assert_eq!(
            config.scripts[3].icon,
            Icon::Play,
            "an unknown icon is the default"
        );
        assert!(config.scripts[3].run_on_settle);
        assert_eq!(
            config.scripts[4].preview_url, None,
            "only http and https previews"
        );
        assert_eq!(config.skipped.len(), 1, "{:?}", config.skipped);
        assert_eq!(config.scripts[1].terminal().as_str(), "script-dev");
        assert!(parse_config("ftll.json", "{").is_err());
        assert!(parse_config("ftll.json", "{}").unwrap().scripts.is_empty());
    }

    #[test]
    fn clone_urls_are_checked_and_named() {
        for good in [
            "https://github.com/octocat/Hello-World",
            "https://github.com/octocat/Hello-World.git",
            "git@github.com:octocat/Hello-World.git",
            "ssh://git@host/x/y.git",
            "file:///tmp/repo.git",
        ] {
            assert!(clone_url_ok(good), "{good}");
        }
        for bad in [
            "-uhttps://x/y",
            "https://x/y z",
            "ext::sh -c touch% /tmp/pwned",
            "/tmp/repo",
            "https://github.com/",
            "https://x/..",
        ] {
            assert!(!clone_url_ok(bad), "{bad}");
        }
        assert_eq!(
            repo_name("git@github.com:octocat/Hello-World.git").as_deref(),
            Some("Hello-World")
        );
        assert_eq!(
            github_url("octocat/Hello-World").as_deref(),
            Some("https://github.com/octocat/Hello-World.git")
        );
        assert_eq!(github_url("../etc"), None);
        assert_eq!(
            restore_ref("Saved at refs/ftll/restores/thr_1/2; Undo puts them back."),
            Some("refs/ftll/restores/thr_1/2")
        );
    }

    #[test]
    fn commands_sit_flat_under_their_names_and_name_their_target() {
        let run: crate::Command =
            serde_json::from_str(r#"{"command":"scripts.run","thread":"t1","script":"dev"}"#).unwrap();
        assert_eq!(
            run,
            crate::Command::Repo(Command::ScriptsRun {
                thread: "t1".into(),
                script: "dev".into()
            })
        );
        let thread: ThreadId = "t1".into();
        assert_eq!(run.target(), Target::Thread(&thread));
        let clone = crate::Command::Repo(Command::CloneStart {
            url: "https://github.com/octocat/Hello-World".into(),
            parent: None,
            machine: Some("studio".into()),
        });
        let json = serde_json::to_string(&clone).unwrap();
        assert_eq!(serde_json::from_str::<crate::Command>(&json).unwrap(), clone);
        let reply = crate::Reply::Repo(Reply::Pulled {
            pulled: Pulled::default(),
        });
        let json = serde_json::to_string(&reply).unwrap();
        assert_eq!(serde_json::from_str::<crate::Reply>(&json).unwrap(), reply);
    }
}
