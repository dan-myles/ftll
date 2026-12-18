//! Which [`Scope`] each request needs. Every request a client sends is checked against its
//! device's scopes before the commander does anything with it ([`super::Identity::allow`]).
//!
//! The matches are exhaustive on purpose: a new command doesn't compile until someone decides
//! what it needs.

use ftll_protocol::machine::{self, Scope};
use ftll_protocol::tool;
use ftll_protocol::{Command, Request};

/// What a client gets when its pairing names no scopes.
pub const DEFAULT: [Scope; 2] = [Scope::Read, Scope::Operate];

/// Sorted, without repeats, and always with `read`: every client may read.
pub fn normalize(mut scopes: Vec<Scope>) -> Vec<Scope> {
    scopes.push(Scope::Read);
    scopes.sort();
    scopes.dedup();
    scopes
}

/// The scope `request` needs.
pub fn required(request: &Request) -> Scope {
    match request {
        Request::SubscribeShell { .. }
        | Request::SubscribeThread { .. }
        | Request::Unsubscribe { .. }
        | Request::BlobGet { .. }
        // Commander
        | Request::SubscribeLive { .. }
        // Fleet UI: devices are left out for anyone but an admin.
        | Request::SubscribeFleet
        // Hub core
        | Request::SubscribeHub
        // Files panel: searching is reading.
        | Request::SubscribeGrep { .. }
        // Automations
        | Request::SubscribeAutomations
        // Outbox and the decision queue
        | Request::SubscribeQueue => Scope::Read,
        // Board
        | Request::SubscribeBoard { .. }
        // The fleet map (V2)
        | Request::SubscribeFlows => Scope::Read,
        Request::BlobPut { .. } => Scope::Operate,
        // Only a commander asks a satellite for its log; no client may ask the commander.
        Request::SubscribeLog { .. } => Scope::Admin,
        Request::BackupGet { .. } => Scope::Admin,
        Request::Command(command) => command_scope(command),
        // terminal: listing and watching a terminal are reading. Starting one, resizing or closing
        // it, and typing into it (which the relay drops without `operate`) are operating.
        Request::TerminalList { .. } | Request::TerminalAttach { open: None, .. } => Scope::Read,
        Request::TerminalAttach { open: Some(_), .. }
        | Request::TerminalResize { .. }
        | Request::TerminalClose { .. } => Scope::Operate,
        // Build hosts and device mirrors (F1): watching is reading; the relay drops input
        // without `operate`.
        Request::DeviceWatch { .. } => Scope::Read,
        // Baku (B1): watching and orbiting a scene is looking.
        Request::SceneWatch { .. } => Scope::Read,
    }
}

fn command_scope(command: &Command) -> Scope {
    match command {
        Command::ProjectList
        | Command::ThreadSearch { .. }
        | Command::GitRefresh { .. }
        | Command::GitRefs { .. }
        | Command::GitWorktrees { .. }
        | Command::GitDiff { .. }
        | Command::GitCommits { .. }
        | Command::GitPushPreview { .. }
        // Git actions
        | Command::GitForge { .. }
        | Command::GitPrResolve { .. }
        // Composer
        | Command::ThreadLogins { .. }
        | Command::ModelList { .. }
        | Command::SlashCommandList { .. }
        // Usage limits (U6)
        | Command::UsageLimits { .. }
        | Command::FileSearch { .. }
        | Command::AttachmentRead { .. } => Scope::Read,
        Command::ProjectAdd { .. }
        | Command::ThreadCreate { .. }
        | Command::ThreadImport { .. }
        | Command::MessageSend { .. }
        | Command::RunInterrupt { .. }
        | Command::ApprovalRespond { .. }
        | Command::ThreadRename { .. }
        | Command::ThreadRegenerateTitle { .. }
        | Command::ThreadSuggest { .. }
        | Command::ThreadShelve { .. }
        | Command::ThreadRestore { .. }
        | Command::ThreadReorder { .. }
        | Command::ThreadMarkRead { .. }
        | Command::ThreadMarkUnread { .. }
        // Thread groups (N1)
        | Command::ThreadGroupSet { .. }
        | Command::ThreadResume { .. }
        // Resume at reset (U6)
        | Command::ThreadResumeAt { .. }
        | Command::ThreadDelete { .. }
        | Command::ThreadSideChat { .. }
        | Command::ThreadMoveProject { .. }
        | Command::ThreadFork { .. }
        | Command::ScratchCreate { .. }
        | Command::ProjectPromote { .. }
        // Project identity (N1)
        | Command::ProjectIdentity { .. }
        | Command::ProjectPin { .. }
        | Command::ProjectArchive { .. }
        | Command::GitBranchCreate { .. }
        | Command::GitSwitch { .. }
        | Command::GitWorktreeRemove { .. }
        // Git actions: drafting a message runs the thread's model, which costs.
        | Command::GitMessage { .. }
        | Command::GitAction { .. }
        | Command::GitPrLink { .. }
        | Command::GitPrUnlink { .. }
        | Command::GitPrWatch { .. }
        | Command::GitPrRefresh { .. }
        // Commander
        | Command::ProjectAttach { .. }
        // Approvals: answering requests and questions, a thread's mode and grants, the mode new
        // threads start in, and the user's choice about a project's own config (the trust card's
        // answer) are operating, as answering an approval is.
        | Command::QuestionRespond { .. }
        | Command::ThreadRuntimeModeSet { .. }
        | Command::ThreadGrantRevoke { .. }
        | Command::DefaultRuntimeModeSet { .. }
        | Command::ProjectTrustSet { .. }
        // Composer
        | Command::ThreadLoginSet { .. }
        | Command::ThreadConfigure { .. }
        | Command::ThreadCompact { .. }
        | Command::ThreadClear { .. }
        | Command::ThreadRewind { .. }
        | Command::SlashCommandRun { .. }
        | Command::QueueSendNow { .. }
        | Command::QueueUpdate { .. }
        | Command::QueueRemove { .. }
        | Command::QueueMove { .. }
        | Command::DeliveryRetry { .. }
        | Command::DeliveryDiscard { .. } => Scope::Operate,
        Command::Machine(command) => match command {
            machine::Command::List | machine::Command::Network => Scope::Read,
            machine::Command::DeviceList
            | machine::Command::DevicePair { .. }
            | machine::Command::DeviceApprove { .. }
            | machine::Command::DeviceRevoke { .. }
            // Fleet UI
            | machine::Command::Rename { .. }
            // Recovery
            | machine::Command::Remirror { .. }
            // Dogfood follow-ups (F3)
            | machine::Command::Reach { .. }
            // SSH bootstrap (P2)
            | machine::Command::SshAdd(_)
            | machine::Command::SshRemove { .. }
            // Diagnostics (N3/S5): the findings name folders, keys and accounts.
            | machine::Command::Diagnose { .. } => Scope::Admin,
        },
        // Loadouts: reading needs `read`; changing loadouts, assignments or secrets needs `admin`.
        Command::Config(command) if command.changes() => Scope::Admin,
        Command::Config(_) => Scope::Read,
        // Named swarms (H7): reading a Drive needs `read`.
        Command::Captain(command) if command.changes_repositories() => Scope::Admin,
        Command::Captain(command) if !command.changes() => Scope::Read,
        // Batches (H10): reading a report needs `read`.
        Command::Swarm(command) if !command.changes() => Scope::Read,
        Command::Placement(ftll_protocol::placement::Command::GitHubBudget) => Scope::Read,
        Command::Placement(_)
        | Command::Hub(_)
        | Command::Automation(_)
        // Board
        | Command::Board(_)
        | Command::Captain(_)
        // Batches (H10)
        | Command::Swarm(_) => {
            Scope::Operate
        }
        // Agent tools: reading the questions agents asked, and answering them.
        Command::Tool(command) => match command {
            tool::Command::Questions => Scope::Read,
            tool::Command::Answer { .. } => Scope::Operate,
            tool::Command::SecretAnswer { .. } => Scope::Admin,
            // MCP for everything: any device may call a tool; each action then needs the scope
            // the command it runs needs (`tools::agent`).
            tool::Command::Call { .. } => Scope::Read,
        },
        // Executor and the catalog: reading needs `read`; the rest starts servers on the
        // commander or changes what every machine's agents reach, so it needs `admin`.
        Command::Executor(command) if command.changes() => Scope::Admin,
        Command::Catalog(command) if command.changes() => Scope::Admin,
        Command::Executor(_) | Command::Catalog(_) => Scope::Read,
        // Onboarding: reading where it is needs `read`; the rest reads the commander machine's
        // agent setups, runs fixes or changes loadouts, so it needs `admin`.
        Command::Setup(ftll_protocol::setup::Command::State) => Scope::Read,
        Command::Setup(_) => Scope::Admin,
        // Settings and providers
        Command::Settings(ftll_protocol::settings::Command::SlackList { .. }) => Scope::Admin,
        Command::Settings(command) if command.changes() => Scope::Admin,
        Command::Provider(command) if command.changes() => Scope::Admin,
        Command::Settings(_) | Command::Provider(_) => Scope::Read,
        // Files panel: reading and searching need `read`; saving a file and opening an editor on
        // its machine need `operate`.
        Command::Files(command) if command.changes() => Scope::Operate,
        Command::Files(_) => Scope::Read,
        // Pull requests (N3)
        Command::Pulls(command) if command.changes() => Scope::Operate,
        Command::Pulls(_) => Scope::Read,
        // Issues (N3)
        Command::Issues(command) if command.changes() => Scope::Operate,
        Command::Issues(_) => Scope::Read,
        // Memory (H2): reading is reading; every change is signed by the user who operates.
        Command::Memory(command) if command.changes() => Scope::Operate,
        Command::Memory(_) => Scope::Read,
        // Outbox and the decision queue: answering, pausing and dismissing act for the user.
        Command::Queue(command) if command.changes() => Scope::Operate,
        Command::Queue(_) => Scope::Read,
        // BYOK (K1): listing account names needs `read`; every change needs `admin`. Only a
        // commander sends `credentials.*`, so a client asking it needs the most.
        Command::Account(command) if command.changes() => Scope::Admin,
        Command::Account(_) => Scope::Read,
        Command::Credentials(_) => Scope::Admin,
        // Portable secrets (K2): listing references needs `read`; every change needs `admin`.
        Command::Secret(command) if command.changes() => Scope::Admin,
        Command::Secret(_) => Scope::Read,
        // Issues agents file (I1): reading is reading; triage and comments act for the user.
        Command::Feedback(command) if command.changes() => Scope::Operate,
        Command::Feedback(_) => Scope::Read,
        // Autopilot (AP1)
        Command::Autopilot(ftll_protocol::autopilot::Command::Status { .. }) => Scope::Read,
        Command::Autopilot(ftll_protocol::autopilot::Command::Configure { .. }) => Scope::Admin,
        Command::Autopilot(_) => Scope::Operate,
        // The Chief of Staff (C1): reading is reading; turning it on acts for the user.
        Command::Chief(command) if command.changes() => Scope::Operate,
        Command::Chief(_) => Scope::Read,
        // Build hosts and device mirrors (F1): releasing a device acts for the user; only a
        // commander sends `device.*`.
        // Setting Simlock up installs software on a machine: the admin's.
        Command::Fleet(ftll_protocol::fleet::Command::Setup { .. }) => Scope::Admin,
        Command::Fleet(_) => Scope::Operate,
        Command::Device(_) => Scope::Admin,
        // Agents' visuals (V1): rendering and a page link read what is already in a thread.
        Command::Visual(_) => Scope::Read,
        // Artifacts (H5): reading, previews and links are reading; every change is the user's.
        Command::Artifact(ftll_protocol::hub::artifact::Command::Share { .. }) => Scope::Admin,
        Command::Artifact(command) if command.changes() => Scope::Operate,
        Command::Artifact(_) => Scope::Read,
        // Projects and scripts: reading scripts, clones, repositories and a restore's plan needs
        // `read`; running scripts, cloning, pulling and restoring files is operating.
        Command::Repo(ftll_protocol::repo::Command::GitHookPreview { .. }) => Scope::Operate,
        Command::Repo(command) if command.is_read() => Scope::Read,
        Command::Repo(_) => Scope::Operate,
        // Dreaming (H8): the list is reading; starting, configuring and reverting are the user's.
        Command::Dream(command) if command.changes() => Scope::Operate,
        Command::Dream(_) => Scope::Read,
        // Export, import, backup (P3): the list is reading; a backup writes only into the
        // commander's own backup folder, so operating is enough.
        Command::Backup(ftll_protocol::backup::Command::Export { .. }) => Scope::Admin,
        Command::Backup(command) if command.changes() => Scope::Operate,
        Command::Backup(_) => Scope::Read,
        // Thread transfer (H9): moving a thread is operating; the steps are the commander's own
        // to its satellites, so a client asking one needs the most.
        Command::Transfer(command) if command.from_clients() => Scope::Operate,
        Command::Transfer(_) => Scope::Admin,
        // Builds (F2): the host and checkout steps are the commander's own.
        Command::Build(command) if command.from_clients() && command.changes() => Scope::Operate,
        Command::Build(command) if command.from_clients() => Scope::Read,
        Command::Build(_) => Scope::Admin,
        // Repos, not folders (G1): the commander's own steps.
        Command::Repos(_) => Scope::Admin,
        // Self-update (U6): replacing a machine's binary is the fleet's admin's; the apply is the
        // commander's own to its satellites.
        Command::Update(_) => Scope::Admin,
        // Boat machines (V1): they spend the person's money and hold their key.
        Command::Provision(_) => Scope::Admin,
    }
}

/// What `request` is, for a refusal: "send `message.send`".
pub fn describe(request: &Request) -> String {
    match request {
        Request::Command(command) => {
            let name = serde_json::to_value(command)
                .ok()
                .and_then(|value| {
                    value
                        .get("command")
                        .and_then(|name| name.as_str())
                        .map(str::to_owned)
                })
                .unwrap_or_else(|| "that command".into());
            format!("send `{name}`")
        }
        Request::SubscribeShell { .. } => "follow the shell".into(),
        Request::SubscribeThread { .. } => "follow a thread".into(),
        Request::Unsubscribe { .. } => "unsubscribe".into(),
        Request::BlobGet { .. } => "read blobs".into(),
        Request::BackupGet { .. } => "download a backup".into(),
        Request::BlobPut { .. } => "store blobs".into(),
        Request::SubscribeLog { .. } => "follow a machine's log".into(),
        Request::SubscribeLive { .. } => "follow a thread's live status".into(),
        Request::SubscribeFleet => "follow the fleet".into(),
        // Hub core
        Request::SubscribeHub => "follow the swarms".into(),
        // Files panel
        Request::SubscribeGrep { .. } => "search files".into(),
        // Automations
        Request::SubscribeAutomations => "follow the automations".into(),
        // Outbox and the decision queue
        Request::SubscribeQueue => "follow the Inbox".into(),
        // Board
        Request::SubscribeBoard { .. } => "follow a Board".into(),
        // The fleet map (V2)
        Request::SubscribeFlows => "watch the fleet map".into(),
        // terminal
        Request::TerminalList { .. } => "list terminals".into(),
        Request::TerminalAttach { .. } | Request::TerminalResize { .. } | Request::TerminalClose { .. } => {
            "use terminals".into()
        }
        // Build hosts and device mirrors (F1)
        Request::DeviceWatch { .. } => "watch a device".into(),
        // Baku (B1)
        Request::SceneWatch { .. } => "watch a 3D scene".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(json: &str) -> Request {
        Request::Command(serde_json::from_str(json).unwrap())
    }

    #[test]
    fn reading_operating_and_administering_need_their_scopes() {
        assert_eq!(required(&Request::SubscribeShell { after: None }), Scope::Read);
        // terminal: watching is reading; starting one, resizing and closing are operating.
        let attach = |open: Option<ftll_protocol::terminal::Open>| Request::TerminalAttach {
            thread: "t1".into(),
            terminal: ftll_protocol::terminal::TerminalId::parse("term-1").unwrap(),
            size: ftll_protocol::terminal::Size::new(80, 24),
            open,
            after: None,
        };
        assert_eq!(required(&attach(None)), Scope::Read);
        assert_eq!(required(&attach(Some(Default::default()))), Scope::Operate);
        assert_eq!(
            required(&Request::TerminalList { thread: "t1".into() }),
            Scope::Read
        );
        assert_eq!(
            required(&command(r#"{"command":"settings.slack_list","list":"members"}"#)),
            Scope::Admin
        );
        assert_eq!(required(&command(r#"{"command":"project.list"}"#)), Scope::Read);
        assert_eq!(required(&command(r#"{"command":"machine.list"}"#)), Scope::Read);
        // Fleet UI: anyone follows the fleet; only an admin renames a machine.
        assert_eq!(required(&Request::SubscribeFleet), Scope::Read);
        assert_eq!(
            required(&command(
                r#"{"command":"captain.create","captain":"release","project":"app","name":"Release"}"#
            )),
            Scope::Operate
        );
        for request in [
            r#"{"command":"captain.create","captain":"release","project":"app","name":"Release","repositories":["docs"]}"#,
            r#"{"command":"captain.repositories","captain":"release","projects":["docs"],"expected_revision":0}"#,
        ] {
            assert_eq!(required(&command(request)), Scope::Admin, "{request}");
        }
        assert_eq!(
            required(&command(
                r#"{"command":"machine.rename","machine":"m","name":"n"}"#
            )),
            Scope::Admin
        );
        assert_eq!(
            required(&command(r#"{"command":"message.send","thread":"t","text":"hi"}"#)),
            Scope::Operate
        );
        assert_eq!(
            required(&command(
                r#"{"command":"approval.respond","thread":"t","approval":"a","decision":"once"}"#
            )),
            Scope::Operate
        );
        assert_eq!(
            required(&command(r#"{"command":"device.revoke","device":"dev_a"}"#)),
            Scope::Admin
        );
        assert_eq!(
            required(&command(r#"{"command":"device.pair","role":"client"}"#)),
            Scope::Admin
        );
        assert_eq!(
            required(&Request::SubscribeLog {
                after: None,
                at: None
            }),
            Scope::Admin
        );
    }

    #[test]
    fn answering_modes_grants_and_project_trust_are_operating() {
        for json in [
            r#"{"command":"thread.runtime_mode.set","thread":"t","mode":"full_access"}"#,
            r#"{"command":"question.respond","thread":"t","request":"q","answers":null}"#,
            r#"{"command":"runtime_mode.default.set","mode":"full_access"}"#,
            r#"{"command":"thread.grant.revoke","thread":"t","grant":{"action":"shell","pattern":"git *"}}"#,
            r#"{"command":"project.trust.set","project":"p","trust":"trusted"}"#,
        ] {
            assert_eq!(required(&command(json)), Scope::Operate, "{json}");
        }
    }

    #[test]
    fn scopes_always_include_read() {
        assert_eq!(normalize(vec![]), vec![Scope::Read]);
        assert_eq!(
            normalize(vec![Scope::Admin, Scope::Operate, Scope::Admin]),
            vec![Scope::Read, Scope::Operate, Scope::Admin]
        );
        assert_eq!(
            describe(&command(r#"{"command":"message.send","thread":"t","text":"hi"}"#)),
            "send `message.send`"
        );
    }
}
