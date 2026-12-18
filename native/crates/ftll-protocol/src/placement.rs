//! Placement: which machines hold a checkout of a project, where a thread runs, how a command
//! reaches a machine that may be offline, and (later) moving a thread.
//!
//! A client sends a commander the same commands it sends a satellite. The commander answers the
//! ones about the fleet itself and **routes** the rest ([`crate::Command::target`]) to the
//! satellite that owns the thread or checkout, under the client's own [`crate::RequestId`], so the
//! satellite's receipts make a resend safe. How a routed command treats an offline satellite is
//! its [`Delivery`]: fail at once with [`crate::ErrorCode::Unreachable`], or wait in the
//! commander's per-machine outbox until the satellite is back.
//!
//! **Logical projects.** A project is one id across the fleet. Its first folder makes it, on one
//! machine; [`Command::ProjectAdd`] with `project` set adds a folder on another machine as a
//! further checkout under the same id ([`crate::Command::ProjectAttach`] on that satellite). A
//! commander fills [`crate::Project::checkouts`] and [`crate::Thread::machine`] in everything it
//! serves; a satellite leaves them empty.
//!
//! Wire names are dotted under `placement.`.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::command::Command as MachineCommand;
use crate::git::WorkspaceChoice;
use crate::ids::{MachineId, ProjectId, RequestId, ThreadId};
use crate::rpc::RpcError;

/// The longest a command may wait in an outbox: a week.
pub const MAX_TTL: u64 = 7 * 24 * 60 * 60 * 1000;
/// The most commands one machine's outbox holds.
pub const MAX_QUEUED: usize = 1_000;

/// How a routed command treats a satellite that is offline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "delivery", rename_all = "snake_case")]
pub enum Delivery {
    /// Fail at once with [`crate::ErrorCode::Unreachable`]. What the app sends by default.
    #[default]
    Now,
    /// Wait in the commander's outbox for the machine and run once it is back, unless `ttl`
    /// milliseconds pass first. Answered [`crate::Reply::Queued`] when it waits.
    WhenOnline { ttl: u64 },
}

impl Delivery {
    pub fn is_now(&self) -> bool {
        matches!(self, Delivery::Now)
    }
}

/// One folder holding a project, on one machine.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Checkout {
    pub machine: MachineId,
    /// Absolute, on that machine.
    pub path: String,
}

/// Where a new thread runs.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Place {
    /// The commander picks: the home satellite when it holds a checkout of the project, else the
    /// online machine holding one with the fewest runs going.
    #[default]
    Auto,
    /// This machine, which must hold a checkout.
    Machine { machine: MachineId },
}

/// A background clone. A missing parent uses the selected machine's Developer folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloneDestination {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The new folder's name, if different from the repository's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// Placement commands a client sends its commander.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Add a folder on `machine` (the home satellite when `None`). With `project`, the folder is
    /// another checkout of that project; without, it is a new project, or the one already there.
    /// Replies [`crate::Reply::Project`] once the commander has registered it.
    #[serde(rename = "placement.project_add")]
    ProjectAdd {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<ProjectId>,
    },
    // Repos, not folders (G1)
    /// Adds the git repository at `url` as a project, the only way a person adds one: the
    /// commander fetches it into its mirror and clones it onto `machine` (the home satellite when
    /// `None`). A repository already added gets a copy on `machine` if it lacks one. Replies
    /// [`crate::Reply::Project`] or [`crate::repo::Reply::Clone`] for a background checkout.
    #[serde(rename = "placement.repo_add")]
    RepoAdd {
        url: String,
        /// Return a job for a new checkout. An existing checkout still answers with its project.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        destination: Option<CloneDestination>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
    },
    /// The most recently pushed repositories visible to the commander. The picker filters
    /// this list locally. Replies [`crate::repos::Reply::GitHub`].
    #[serde(rename = "placement.github_repos")]
    GitHubRepos,
    /// Last observed API limits, without contacting GitHub. Replies [`crate::repos::Reply::Budget`].
    #[serde(rename = "placement.github_budget")]
    GitHubBudget,
    /// `thread.create` on the machine `on` picks. Replies [`crate::Reply::Thread`].
    #[serde(rename = "placement.thread_create")]
    ThreadCreate {
        project: ProjectId,
        title: Option<String>,
        model: Option<String>,
        #[serde(default)]
        workspace: WorkspaceChoice,
        #[serde(default)]
        on: Place,
    },
}

/// What happened to the outbox, in the commander's log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {
    /// A command for an offline machine waits until it is back or `expires_at` passes.
    #[serde(rename = "placement.queued")]
    Queued {
        request: RequestId,
        machine: MachineId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<ThreadId>,
        expires_at: Millis,
    },
    /// The machine answered a queued command: `error` is `None` when it succeeded.
    #[serde(rename = "placement.delivered")]
    Delivered {
        request: RequestId,
        machine: MachineId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<RpcError>,
    },
    /// A queued command's time ran out before the machine came back. It never ran.
    #[serde(rename = "placement.expired")]
    Expired { request: RequestId, machine: MachineId },
}

/// What a machine command acts on, which says where a commander routes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target<'a> {
    /// The machine whose log holds this thread.
    Thread(&'a ThreadId),
    /// A machine holding a checkout of this project.
    Project(&'a ProjectId),
    /// Each machine holding some of these threads, its own part.
    Threads(&'a [ThreadId]),
    /// Every machine's threads: answered by the commander from its mirrors.
    Fleet,
    /// The home satellite: commands that make something new with no thread or project to go by.
    Home,
    /// The commander itself.
    Commander,
}

impl MachineCommand {
    /// Where a commander sends this command. Every machine command names one, so a new command
    /// is routed (or deliberately answered by the commander) from the day it lands.
    pub fn target(&self) -> Target<'_> {
        use MachineCommand as C;
        match self {
            C::ProjectAdd { .. } | C::ScratchCreate { .. } => Target::Home,
            // Approvals: the mode new threads start in is each satellite's; this sets the home
            // satellite's.
            C::DefaultRuntimeModeSet { .. } => Target::Home,
            C::ProjectList => Target::Commander,
            C::ThreadCreate { project, .. }
            | C::ThreadImport { project, .. }
            | C::ProjectPromote { project }
            // Project identity (N1)
            | C::ProjectIdentity { project, .. }
            | C::ProjectPin { project, .. }
            | C::ProjectArchive { project, .. }
            | C::GitWorktrees { project, thread: None, .. }
            // Approvals
            | C::ProjectTrustSet { project, .. }
            // Composer
            | C::ModelList { project }
            | C::SlashCommandList { project }
            // Usage limits (U6)
            | C::UsageLimits { project }
            | C::FileSearch { project, .. } => Target::Project(project),
            C::MessageSend { thread, .. }
            | C::RunInterrupt { thread, .. }
            | C::ApprovalRespond { thread, .. }
            | C::ThreadRename { thread, .. }
            | C::ThreadRegenerateTitle { thread }
            | C::ThreadSuggest { thread, .. }
            | C::ThreadShelve { thread, .. }
            | C::ThreadRestore { thread, .. }
            | C::ThreadMarkRead { thread, .. }
            | C::ThreadMarkUnread { thread }
            // Thread groups (N1)
            | C::ThreadGroupSet { thread, .. }
            | C::ThreadResume { thread, .. }
            // Resume at reset (U6)
            | C::ThreadResumeAt { thread, .. }
            | C::ThreadDelete { thread }
            | C::ThreadSideChat { thread, .. }
            | C::ThreadMoveProject { thread, .. }
            | C::ThreadFork { thread, .. }
            | C::GitRefresh { thread }
            | C::GitRefs { thread, .. }
            | C::GitBranchCreate { thread, .. }
            | C::GitSwitch { thread, .. }
            | C::GitWorktrees { thread: Some(thread), .. }
            | C::GitWorktreeRemove { thread, .. }
            | C::GitDiff { thread, .. }
            | C::GitCommits { thread, .. }
            | C::GitPushPreview { thread }
            // Approvals
            | C::QuestionRespond { thread, .. }
            | C::ThreadRuntimeModeSet { thread, .. }
            | C::ThreadGrantRevoke { thread, .. }
            // Git actions
            | C::GitMessage { thread, .. }
            | C::GitAction { thread, .. }
            | C::GitForge { thread }
            | C::GitPrLink { thread, .. }
            | C::GitPrUnlink { thread }
            | C::GitPrWatch { thread, .. }
            | C::GitPrRefresh { thread }
            // Composer
            | C::ThreadLogins { thread }
            | C::ThreadLoginSet { thread, .. }
            | C::ThreadConfigure { thread, .. }
            | C::ThreadCompact { thread }
            | C::ThreadClear { thread }
            | C::ThreadRewind { thread, .. }
            | C::SlashCommandRun { thread, .. }
            | C::QueueSendNow { thread, .. }
            | C::QueueUpdate { thread, .. }
            | C::QueueRemove { thread, .. }
            | C::QueueMove { thread, .. }
            | C::DeliveryRetry { thread, .. }
            | C::DeliveryDiscard { thread, .. }
            | C::AttachmentRead { thread, .. } => Target::Thread(thread),
            C::GitPrResolve { project, .. } => Target::Project(project),
            // Pull requests (N3)
            C::Pulls(crate::pulls::Command::Guide { thread, .. }) => Target::Thread(thread),
            C::Pulls(command) => Target::Project(command.project()),
            // Issues (N3): a link acts on its thread, the rest on the project.
            C::Issues(crate::issues::Command::Link { thread, .. }) => Target::Thread(thread),
            C::Issues(
                crate::issues::Command::List { project, .. }
                | crate::issues::Command::View { project, .. }
                | crate::issues::Command::Act { project, .. },
            ) => Target::Project(project),
            // Files panel
            C::Files(command) => match command.scope() {
                crate::files::Scope::Thread(thread) => Target::Thread(thread),
                crate::files::Scope::Project(project) => Target::Project(project),
            },
            C::ThreadReorder { threads } => Target::Threads(threads),
            C::ThreadSearch { .. } => Target::Fleet,
            // Commander
            C::ProjectAttach { project, .. } => Target::Project(project),
            // Named swarms (H7): making one acts on its project, so a swarm's agent may ask for
            // another in its own project.
            C::Captain(crate::captain::Command::Create { project, .. }) => Target::Project(project),
            // Batches (H10): launching one acts on its project.
            C::Swarm(crate::swarm::Command::Launch(launch)) => Target::Project(&launch.project),
            C::Swarm(_) => Target::Commander,
            C::Machine(_)
            | C::Placement(_)
            | C::Config(_)
            | C::Hub(_)
            | C::Automation(_)
            // Board
            | C::Board(_)
            | C::Captain(_)
            | C::Tool(_)
            | C::Executor(_)
            | C::Catalog(_) => Target::Commander,
            // Onboarding
            C::Setup(command) => match command.on_machine() {
                Some(_) => Target::Home,
                None => Target::Commander,
            },
            // Settings and providers: the commander forwards `provider.*` itself.
            C::Settings(_) | C::Provider(_) => Target::Commander,
            // Memory (H2)
            C::Memory(_) => Target::Commander,
            // Outbox and the decision queue
            C::Queue(_) => Target::Commander,
            // BYOK (K1)
            C::Account(_) | C::Credentials(_) => Target::Commander,
            // Portable secrets (K2)
            C::Secret(_) => Target::Commander,
            // Issues agents file (I1)
            C::Feedback(_) => Target::Commander,
            // The Chief of Staff (C1)
            C::Chief(_) => Target::Commander,
            C::Autopilot(command) => command.thread().map_or(Target::Commander, Target::Thread),
            // Build hosts and device mirrors (F1)
            C::Fleet(_) | C::Device(_) => Target::Commander,
            // Agents' visuals (V1)
            C::Visual(_) => Target::Commander,
            // Artifacts (H5)
            C::Artifact(_) => Target::Commander,
            // Projects and scripts: a thread's or project's, or a clone's machine.
            C::Repo(command) => command.target(),
            // Dreaming (H8)
            C::Dream(_) => Target::Commander,
            // Export, import, backup (P3)
            C::Backup(_) => Target::Commander,
            // Thread transfer (H9)
            C::Transfer(_) => Target::Commander,
            // Builds (F2)
            C::Build(_) => Target::Commander,
            // Repos, not folders (G1): the commander sends these to its machines itself.
            C::Repos(_) => Target::Commander,
            // Self-update (U6): the commander runs it, and hands a machine its binary itself.
            C::Update(_) => Target::Commander,
            // Boat machines (V1): the commander rents them.
            C::Provision(_) => Target::Commander,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClientRequest, Request};

    #[test]
    fn delivery_is_now_unless_a_request_says_otherwise() {
        let plain = r#"{"id":"r1","request":{"kind":"command","command":"project.list"}}"#;
        let request: ClientRequest = serde_json::from_str(plain).unwrap();
        assert_eq!(request.delivery, Delivery::Now);
        assert_eq!(serde_json::to_string(&request).unwrap(), plain, "now is left out");

        let queued = ClientRequest {
            id: "r2".into(),
            request: Request::Command(MachineCommand::ThreadMarkUnread { thread: "t1".into() }),
            delivery: Delivery::WhenOnline { ttl: 60_000 },
        };
        let json = serde_json::to_string(&queued).unwrap();
        assert_eq!(
            json,
            r#"{"id":"r2","request":{"kind":"command","command":"thread.mark_unread","thread":"t1"},"delivery":{"delivery":"when_online","ttl":60000}}"#
        );
        assert_eq!(serde_json::from_str::<ClientRequest>(&json).unwrap(), queued);
    }

    #[test]
    fn placement_commands_and_events_sit_flat_under_their_names() {
        let create = crate::Command::Placement(Command::ThreadCreate {
            project: "p1".into(),
            title: None,
            model: None,
            workspace: WorkspaceChoice::default(),
            on: Place::Machine {
                machine: "studio".into(),
            },
        });
        let json = serde_json::to_string(&create).unwrap();
        assert!(
            json.starts_with(r#"{"command":"placement.thread_create","project":"p1""#),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<crate::Command>(&json).unwrap(), create);
        assert_eq!(create.target(), Target::Commander);

        let add: crate::Command =
            serde_json::from_str(r#"{"command":"placement.project_add","path":"/a"}"#).unwrap();
        assert_eq!(
            add,
            crate::Command::Placement(Command::ProjectAdd {
                path: "/a".into(),
                machine: None,
                project: None
            })
        );

        let expired = crate::Event::Placement(Event::Expired {
            request: "r1".into(),
            machine: "studio".into(),
        });
        let json = serde_json::to_string(&expired).unwrap();
        assert_eq!(
            json,
            r#"{"event":"placement.expired","request":"r1","machine":"studio"}"#
        );
        assert_eq!(serde_json::from_str::<crate::Event>(&json).unwrap(), expired);
        assert!(expired.is_commander_event() && !expired.in_shell());
    }

    #[test]
    fn machine_commands_name_their_target() {
        let thread: ThreadId = "t1".into();
        let send = MachineCommand::MessageSend {
            thread: thread.clone(),
            text: "hi".into(),
            attachments: Vec::new(),
            delivery: crate::composer::Delivery::Queue,
        };
        assert_eq!(send.target(), Target::Thread(&thread));
        assert_eq!(
            MachineCommand::ProjectAdd { path: "/a".into() }.target(),
            Target::Home
        );
        assert_eq!(MachineCommand::ProjectList.target(), Target::Commander);
        let search = MachineCommand::ThreadSearch {
            query: "x".into(),
            limit: 5,
            channel: None,
        };
        assert_eq!(search.target(), Target::Fleet);
    }
}
