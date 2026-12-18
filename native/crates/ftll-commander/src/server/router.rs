//! The router: a client's command to the satellite that runs it.
//!
//! The commander answers what is about the fleet (machines, merged projects, search across every
//! mirror) and routes the rest by [`Command::target`]: a thread's commands to the machine whose
//! log holds it, a project's to a machine holding a checkout, new things to the home satellite.
//! A routed command goes under the client's own [`RequestId`] and its reply or error comes back
//! unchanged, so the satellite's receipts make every resend safe.
//!
//! When the machine is offline the request's [`Delivery`] decides: `now` fails with
//! [`ErrorCode::Unreachable`]; `when_online` queues it in the outbox ([`crate::outbox`]), which
//! [`deliver`] empties, in order, each time the machine links again.
//!
//! A reply that names a new thread or project waits (briefly) until the mirror has it, so a client
//! that follows the thread straight after its reply finds it.

use std::collections::BTreeMap;

use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_link::{Link, LinkError, Payload};
use ftll_protocol::placement::{self, Delivery, Place, Target};
use ftll_protocol::{
    ClientRequest, Command, ErrorCode, MachineId, ProjectId, Reply, Request, RequestId, RpcError, ThreadId,
    machine,
};

use super::Commander;
use crate::outbox;

/// How long a forwarded command waits for its reply before it is asked again under the same id,
/// which the satellite joins to the first attempt.
const FORWARD_WAIT: Duration = Duration::from_secs(60);
/// How long a command for the home satellite waits for it to start, after the commander starts.
pub const HOME_BOOT: Duration = Duration::from_secs(60);
/// How long a reply naming a new thread or project waits for the mirror to have it.
const MIRROR_WAIT: Duration = Duration::from_secs(5);

fn unreachable(machine: &MachineId) -> RpcError {
    RpcError::new(ErrorCode::Unreachable, format!("{machine} is offline."))
}

/// How sending one command on a link went.
enum Sent {
    /// Boxed: a reply is large.
    Answered(Box<Result<Reply, RpcError>>),
    /// The link went before the answer: the command may or may not have run.
    Lost,
}

/// Sends `command` under `id` on `link` and waits for its answer, asking again under the same id
/// while the satellite is still working on it.
async fn send(
    commander: &Commander,
    machine: &MachineId,
    link: &Link,
    id: &RequestId,
    command: &Command,
) -> Sent {
    let _action = commander.repos().actions.forwarding(machine, id, command);
    let _create = commander.repos().creates.forwarding(machine, id, command);
    let payload = match Payload::json(&ClientRequest::new(id.clone(), Request::Command(command.clone()))) {
        Ok(payload) => payload,
        Err(error) => return Sent::Answered(Box::new(Err(RpcError::internal(error)))),
    };
    loop {
        match link.request_raw(payload.clone(), FORWARD_WAIT).await {
            Ok(reply) => {
                return Sent::Answered(Box::new(reply.decode::<Reply>().map_err(RpcError::internal)));
            }
            Err(LinkError::Remote(error)) => return Sent::Answered(Box::new(Err(error))),
            Err(LinkError::Timeout(_)) if !link.is_closed() => continue,
            Err(LinkError::Overloaded(_)) if !link.is_closed() => {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(LinkError::TooLarge { size, limit }) => {
                return Sent::Answered(Box::new(Err(RpcError::new(
                    ErrorCode::BadRequest,
                    format!("the command is {size} bytes, over the machine's {limit}-byte limit"),
                ))));
            }
            Err(_) => return Sent::Lost,
        }
    }
}

/// Answers one command from a client. While OpenTelemetry export is on (N3/S5), as a span named
/// for the command (`thread.create`), marked failed when it fails.
pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    command: Command,
    delivery: Delivery,
) -> Result<Reply, RpcError> {
    if !ftll_otlp::enabled() {
        return answer(commander, id, command, delivery).await;
    }
    use tracing::Instrument;
    // The tagged enum writes the wire name first. Stop at the end of the prefix, even for a
    // multi-megabyte file write. Only the name goes into the span.
    let mut prefix = [0u8; 128];
    let _ = serde_json::to_writer(&mut prefix[..], &command);
    let name = prefix
        .strip_prefix(br#"{"command":""#)
        .and_then(|rest| rest.iter().position(|&byte| byte == b'"').map(|end| &rest[..end]))
        .and_then(|name| std::str::from_utf8(name).ok())
        .unwrap_or("command");
    let span = tracing::info_span!(
        "command",
        otel.name = name,
        otel.status_code = tracing::field::Empty,
        error = tracing::field::Empty,
    );
    let outcome = answer(commander, id, command, delivery)
        .instrument(span.clone())
        .await;
    if let Err(error) = &outcome {
        span.record("otel.status_code", "ERROR");
        span.record("error", tracing::field::debug(error.code));
    }
    outcome
}

async fn answer(
    commander: &Arc<Commander>,
    id: RequestId,
    command: Command,
    delivery: Delivery,
) -> Result<Reply, RpcError> {
    match command {
        Command::Machine(machine::Command::List) => {
            let mut machines = commander.read(|core| core.machines()).await;
            for machine in &mut machines {
                machine.route = commander.route_of(&machine.id);
            }
            Ok(Reply::Machines { machines })
        }
        Command::Machine(machine::Command::Network) => Ok(Reply::Network {
            network: crate::network::status(commander),
        }),
        // Dogfood follow-ups (F3)
        Command::Machine(machine::Command::Reach { reach }) => {
            let Some(listening) = commander.reach() else {
                return Err(RpcError::new(
                    ErrorCode::Unsupported,
                    "This construct isn't listening on a network port.",
                ));
            };
            listening.set(commander, reach).await?;
            Ok(Reply::Network {
                network: crate::network::status(commander),
            })
        }
        // Fleet UI
        Command::Machine(machine::Command::Rename { machine, name }) => {
            let label =
                machine::label_of(&name).map_err(|error| RpcError::new(ErrorCode::BadRequest, error))?;
            let renamed = commander
                .with(move |inner| inner.core.rename(&machine, label, ftll_store::now()))
                .await
                .map_err(|error| match error {
                    crate::Error::NoMachine(_) => RpcError::new(ErrorCode::NotFound, error.to_string()),
                    error => RpcError::internal(error),
                })?;
            if renamed {
                commander.fleet().touch();
            }
            Ok(Reply::Accepted)
        }
        // Recovery
        Command::Machine(machine::Command::Remirror { machine }) => remirror(commander, machine).await,
        // SSH bootstrap (P2)
        Command::Machine(machine::Command::SshAdd(add)) => {
            crate::ssh::add(commander, add).await.map(|()| Reply::Accepted)
        }
        Command::Machine(machine::Command::SshRemove { machine }) => crate::ssh::remove(commander, &machine)
            .await
            .map(|()| Reply::Accepted),
        // Diagnostics (N3/S5): `ftll doctor` runs on the machine, which must be there now.
        Command::Machine(machine::Command::Diagnose { machine }) => {
            let machine = match machine {
                Some(machine) => machine,
                None => commander.read(|core| core.home_machine()).await?,
            };
            let command = Command::Machine(machine::Command::Diagnose {
                machine: Some(machine.clone()),
            });
            forward(commander, &machine, id, command, Delivery::Now).await
        }
        Command::GitWorktrees {
            project,
            machine: Some(machine),
            thread: None,
        } => {
            let (id_project, host) = (project.clone(), machine.clone());
            let held = commander
                .read(move |core| {
                    core.checkouts(&id_project)
                        .map(|rows| rows.iter().any(|row| row.machine == host))
                })
                .await
                .map_err(RpcError::internal)?;
            if !held {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    "This machine has no checkout of the project.",
                ));
            }
            let command = Command::GitWorktrees {
                project,
                thread: None,
                machine: None,
            };
            forward(commander, &machine, id, command, delivery).await
        }
        Command::GitWorktrees {
            machine: Some(_),
            thread: Some(_),
            ..
        } => Err(RpcError::new(
            ErrorCode::BadRequest,
            "Choose a machine or a thread for worktrees.",
        )),
        Command::ProjectList => Ok(Reply::Projects {
            projects: commander
                .read(|core| core.projects())
                .await
                .map_err(RpcError::internal)?,
        }),
        Command::ThreadSearch {
            query,
            limit,
            channel,
        } => search(commander, query, limit, channel).await,
        Command::Placement(placement::Command::ProjectAdd {
            path,
            machine,
            project,
        }) => project_add(commander, id, path, machine, project, delivery).await,
        // Repos, not folders (G1)
        Command::Placement(placement::Command::RepoAdd {
            url,
            machine,
            destination,
        }) => crate::repos::add(commander, &url, machine, destination.map(|d| (id, d))).await,
        Command::Repo(ftll_protocol::repo::Command::GitPublishOwners { project }) => {
            crate::repos::create::owners(commander, project).await
        }
        Command::Repo(ftll_protocol::repo::Command::CloneStart { url, machine, parent }) => {
            let destination = placement::CloneDestination { parent, folder: None };
            crate::repos::add(commander, &url, machine, Some((id, destination))).await
        }
        Command::Repo(ftll_protocol::repo::Command::CloneRepos { query, .. }) => {
            let Reply::Repos(ftll_protocol::repos::Reply::GitHub { mut repos, why, .. }) =
                crate::repos::github_repos(commander).await
            else {
                unreachable!()
            };
            if let Some(query) = query {
                let needle = query.trim().to_lowercase();
                repos.retain(|r| r.name.to_lowercase().contains(&needle));
            }
            Ok(Reply::Repo(ftll_protocol::repo::Reply::HostRepos { repos, why }))
        }
        Command::Placement(placement::Command::GitHubBudget) => {
            Ok(Reply::Repos(ftll_protocol::repos::Reply::Budget {
                budget: crate::repos::budget(commander),
            }))
        }
        Command::Placement(placement::Command::GitHubRepos) => {
            Ok(crate::repos::github_repos(commander).await)
        }
        Command::Placement(placement::Command::ThreadCreate {
            project,
            title,
            model,
            workspace,
            on,
        }) => {
            let command = Command::ThreadCreate {
                project,
                title,
                model,
                workspace,
            };
            thread_create(commander, id, command, &on, delivery, false).await
        }
        // Agent tools
        Command::Tool(command) => crate::tools::ask::command(commander, id, command).await,
        // Hub core
        Command::Hub(command) => crate::hub::command(commander, id, command).await,
        // Named swarms (H7)
        Command::Captain(command) => crate::captain::command(commander, id, command).await,
        // Batches (H10)
        Command::Swarm(command) => crate::swarm::command(commander, id, command).await,
        // Automations
        Command::Automation(command) => crate::scheduler::command(commander, id, command).await,
        // Outbox and the decision queue
        Command::Queue(command) => crate::queue::command(commander, command).await,
        // Board
        Command::Board(command) => crate::hub::board::command(commander, id, command).await,
        // Loadouts
        Command::Config(command) => crate::loadout::command(commander, id, command).await,
        Command::Executor(command) => crate::executor::command(commander, id, command).await,
        Command::Catalog(command) => crate::catalog::command(commander, id, command).await,
        // Onboarding
        Command::Setup(command) => crate::setup::command(commander, id, command, delivery).await,
        // Projects and scripts: a clone on the machine it names; every machine's clones.
        Command::Repo(ftll_protocol::repo::Command::CloneList { machine: None }) => {
            clone_list(commander, id).await
        }
        Command::Repo(command @ ftll_protocol::repo::Command::CloneCancel { .. }) => {
            let machine = match command.machine() {
                Some(id) => id.clone(),
                None => home(commander).await?,
            };
            let reply = forward(commander, &machine, id, Command::Repo(command), delivery).await?;
            if let Reply::Repo(ftll_protocol::repo::Reply::Clone { job }) = &reply
                && job.state == ftll_protocol::repo::CloneState::Cancelled
            {
                commander.repos().cancel_clone(&machine, &job.id);
            }
            Ok(clones_on(reply, &machine))
        }
        Command::Repo(command) if command.machine().is_some() => {
            let machine = command.machine().cloned().expect("named");
            let reply = forward(commander, &machine, id, Command::Repo(command), delivery).await?;
            Ok(clones_on(reply, &machine))
        }
        // Named swarms (N3). Apply the user's limit after intersecting with the swarm.
        Command::Pulls(ftll_protocol::pulls::Command::List {
            project,
            filter,
            query,
            limit,
            captain: Some(captain),
        }) => {
            use ftll_protocol::pulls;
            let for_project = project.clone();
            let linked = commander
                .read(move |core| crate::captain::linked_pulls(core, &for_project, &captain))
                .await?;
            if linked.is_empty() {
                return Ok(Reply::Pulls(pulls::Reply::List {
                    rows: Vec::new(),
                    me: None,
                }));
            }
            let list = Command::Pulls(pulls::Command::List {
                project,
                filter,
                query,
                limit: pulls::MAX_LIST,
                captain: None,
            });
            let mut reply = routed(commander, id, list, delivery).await?;
            if let Reply::Pulls(pulls::Reply::List { rows, .. }) = &mut reply {
                rows.retain(|row| linked.contains(&row.number));
                rows.truncate(limit.clamp(1, pulls::MAX_LIST) as usize);
            }
            Ok(reply)
        }
        // Settings and providers
        Command::Settings(command) => crate::settings::command(commander, id, command).await,
        Command::Provider(command) => crate::settings::provider(commander, id, command).await,
        // Memory (H2)
        Command::Memory(command) => crate::hub::memory::tool::command(commander, id, command).await,
        // BYOK (K1)
        Command::Account(command) => crate::credentials::command(commander, id, command, delivery).await,
        // Portable secrets (K2)
        Command::Secret(command) => crate::secrets::command(commander, id, command, delivery).await,
        // Issues agents file (I1)
        Command::Feedback(command) => crate::feedback::command::command(commander, id, command).await,
        // Autopilot (AP1)
        Command::Autopilot(command) => crate::autopilot::command(commander, id, command).await,
        // The Chief of Staff (C1)
        Command::Chief(command) => crate::chief::command(commander, id, command).await,
        // The generative canvas (G1)
        Command::Canvas(_) => Err(RpcError::new(
            ErrorCode::Unsupported,
            "this Construct can't draw a canvas yet; update it",
        )),
        Command::Credentials(_) => Err(RpcError::new(
            ErrorCode::BadRequest,
            "only a construct sends credentials.*, to its own satellites",
        )),
        // Build hosts and device mirrors (F1)
        Command::Fleet(ftll_protocol::fleet::Command::Release { lease }) => {
            crate::devices::release(commander, &lease)
                .await
                .map(|()| Reply::Accepted)
        }
        Command::Fleet(ftll_protocol::fleet::Command::Setup { machine, tool }) => {
            crate::devices::setup(commander, &machine, tool).await
        }
        Command::Device(_) => Err(RpcError::new(
            ErrorCode::BadRequest,
            "only a construct sends device.*, to its own device hosts",
        )),
        // Agents' visuals (V1)
        Command::Visual(command) => crate::visual::command(commander, command).await,
        // Artifacts (H5)
        Command::Artifact(command) => crate::hub::artifact::tool::command(commander, id, command).await,
        // Dreaming (H8)
        Command::Dream(command) => crate::hub::dream::tool::command(commander, id, command).await,
        // Export, import, backup (P3)
        Command::Backup(command) => crate::backup::command(commander, id, command).await,
        // Thread transfer (H9)
        Command::Transfer(command) => crate::transfer::command(commander, id, command).await,
        // Self-update (U6)
        Command::Update(command) => crate::update::command(commander, id, command).await,
        // Builds (F2)
        Command::Build(command) => crate::build::command(commander, command).await,
        // Repos, not folders (G1): the commander's own steps to its machines, never a client's.
        Command::Repos(_) => Err(RpcError::new(
            ErrorCode::BadRequest,
            "the construct carries repositories to its machines itself",
        )),
        // Boat machines (V1)
        Command::Provision(command) => crate::provision::command(commander, id, command).await,
        command if !command.is_machine_command() => Err(RpcError::new(
            ErrorCode::Unsupported,
            "this construct does not do that yet",
        )),
        command => routed(commander, id, command, delivery).await,
    }
}

/// A machine command, to the machine its target names.
async fn routed(
    commander: &Arc<Commander>,
    id: RequestId,
    command: Command,
    delivery: Delivery,
) -> Result<Reply, RpcError> {
    if let Command::Pulls(pulls) = &command
        && let Some(reply) = crate::repos::review::change(commander, &id, pulls).await?
    {
        return Ok(reply);
    }
    if let Command::Issues(issues) = &command
        && let Some(reply) = crate::repos::issues::route(commander, &id, issues).await?
    {
        return Ok(reply);
    }
    let machine = match command.target() {
        Target::Thread(thread) => {
            let thread = thread.clone();
            if let Command::ThreadMoveProject { machine, .. } = &command {
                let source = machine.clone();
                commander
                    .read(move |core| {
                        // A move retires the old id. The source still holds the receipt on a retry.
                        if core.thread_log(&thread).is_none()
                            && let Some(source) = source
                        {
                            return Ok(source);
                        }
                        let owner = core.thread_machine(&thread)?;
                        if crate::hub::pm_project(core.conn(), &thread)
                            .map_err(RpcError::internal)?
                            .is_some()
                            || crate::captain::captain_of(core.conn(), &thread)
                                .map_err(RpcError::internal)?
                                .is_some()
                            || crate::hub::worker_project(core.conn(), &thread)
                                .map_err(RpcError::internal)?
                                .is_some()
                        {
                            return Err(RpcError::new(
                                ErrorCode::Conflict,
                                "A swarm manages this thread. Move a standalone thread instead.",
                            ));
                        }
                        Ok(owner)
                    })
                    .await?
            } else {
                commander.read(move |core| core.thread_machine(&thread)).await?
            }
        }
        Target::Project(project) => {
            if matches!(
                command,
                Command::ThreadCreate { .. } | Command::ThreadImport { .. }
            ) {
                return thread_create(commander, id, command, &Place::Auto, delivery, false).await;
            }
            if matches!(command, Command::ProjectAttach { .. }) {
                return Err(RpcError::new(
                    ErrorCode::BadRequest,
                    "add a checkout with placement.project_add",
                ));
            }
            let project = project.clone();
            commander.read(move |core| core.project_machine(&project)).await?
        }
        Target::Threads(threads) => {
            let threads = threads.to_vec();
            return each_machine(commander, id, command, threads, delivery).await;
        }
        Target::Home => home(commander).await?,
        Target::Fleet | Target::Commander => {
            return Err(RpcError::new(
                ErrorCode::Unsupported,
                "this construct does not do that yet",
            ));
        }
    };
    let command = if matches!(command, Command::ThreadMoveProject { .. }) {
        crate::settings::thread_create(commander, command, &machine).await?
    } else {
        command
    };
    let reply = forward(commander, &machine, id, command, delivery).await?;
    settle(commander, &machine, reply).await
}

/// The home satellite, or the only machine there is.
pub(crate) async fn home(commander: &Arc<Commander>) -> Result<MachineId, RpcError> {
    commander.read(|core| core.home_machine()).await
}

/// A batch task never pulls in another project through a saved workspace layout.
pub(crate) async fn batch_thread(
    commander: &Arc<Commander>,
    id: RequestId,
    command: Command,
    delivery: Delivery,
) -> Result<Reply, RpcError> {
    let Command::Placement(placement::Command::ThreadCreate {
        project,
        title,
        model,
        workspace,
        on,
    }) = command
    else {
        return Err(RpcError::internal("expected a batch thread"));
    };
    let command = Command::ThreadCreate {
        project,
        title,
        model,
        workspace,
    };
    thread_create(commander, id, command, &on, delivery, true).await
}

async fn thread_create(
    commander: &Arc<Commander>,
    id: RequestId,
    command: Command,
    on: &Place,
    delivery: Delivery,
    single_repository: bool,
) -> Result<Reply, RpcError> {
    let (Command::ThreadCreate { project, .. } | Command::ThreadImport { project, .. }) = &command else {
        return Err(RpcError::internal("not a thread.create"));
    };
    let (project, on) = (project.clone(), on.clone());
    // Repos, not folders (G1): a repository goes to the machine placement wants, cloned there
    // first when it has no copy.
    crate::repos::copy_for_thread(commander, &project, &on).await?;
    let machine = commander
        .read(move |core| core.place_with_layout(&project, &on, !single_repository))
        .await?;
    // Settings and providers: the project's default model, and its providers turned off.
    let mut command = crate::settings::thread_create(commander, command, &machine).await?;
    if single_repository
        && let Command::ThreadCreate { workspace, .. } = &mut command
        && matches!(workspace, ftll_protocol::WorkspaceChoice::Repositories { .. })
    {
        *workspace = ftll_protocol::WorkspaceChoice::NewWorktree { base: None };
    }
    let reply = forward(commander, &machine, id, command, delivery).await?;
    settle(commander, &machine, reply).await
}

async fn project_add(
    commander: &Arc<Commander>,
    id: RequestId,
    path: String,
    machine: Option<MachineId>,
    project: Option<ProjectId>,
    delivery: Delivery,
) -> Result<Reply, RpcError> {
    let machine = match machine {
        Some(machine) => machine,
        None => home(commander).await?,
    };
    let command = match project {
        Some(project) => {
            // The project must exist somewhere already: a checkout of nothing is a new project.
            let known = project.clone();
            if commander
                .read(move |core| core.project(&known))
                .await
                .map_err(RpcError::internal)?
                .is_none()
            {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    format!("no such project {project}"),
                ));
            }
            Command::ProjectAttach { project, path }
        }
        None => Command::ProjectAdd { path },
    };
    let reply = forward(commander, &machine, id, command, delivery).await?;
    settle(commander, &machine, reply).await
}

// Projects and scripts
/// How long one machine has to list its clones.
const CLONE_LIST_WAIT: Duration = Duration::from_secs(5);

/// The clones in `reply` as running on `machine`.
fn clones_on(reply: Reply, machine: &MachineId) -> Reply {
    use ftll_protocol::repo::Reply as R;
    match reply {
        Reply::Repo(R::Clone { mut job }) => {
            job.machine = Some(machine.clone());
            Reply::Repo(R::Clone { job })
        }
        Reply::Repo(R::Clones { mut jobs }) => {
            for job in &mut jobs {
                job.machine = Some(machine.clone());
            }
            Reply::Repo(R::Clones { jobs })
        }
        other => other,
    }
}

/// `clone.list` with no machine: every linked machine's clones, each asked at once with a
/// deadline, so one slow machine costs the list its own clones and nothing else.
async fn clone_list(commander: &Arc<Commander>, id: RequestId) -> Result<Reply, RpcError> {
    use ftll_protocol::repo::{Command as C, Reply as R};
    let machines: Vec<MachineId> = commander
        .read(|core| core.machines())
        .await
        .into_iter()
        .map(|m| m.id)
        .filter(|m| commander.linked(m).is_some())
        .collect();
    let asks = machines.into_iter().map(|machine| {
        let part = RequestId(format!("{id}~{machine}"));
        async move {
            let command = Command::Repo(C::CloneList {
                machine: Some(machine.clone()),
            });
            let reply = tokio::time::timeout(
                CLONE_LIST_WAIT,
                forward(commander, &machine, part, command, Delivery::Now),
            )
            .await;
            match reply {
                Ok(Ok(reply)) => match clones_on(reply, &machine) {
                    Reply::Repo(R::Clones { jobs }) => jobs,
                    _ => Vec::new(),
                },
                _ => Vec::new(),
            }
        }
    });
    let mut jobs: Vec<_> = futures_util::future::join_all(asks)
        .await
        .into_iter()
        .flatten()
        .collect();
    jobs.sort_by_key(|j| std::cmp::Reverse(j.started_at));
    Ok(Reply::Repo(R::Clones { jobs }))
}

/// `thread.reorder` across machines: each machine ranks its own threads, under an id of its own
/// when there are several.
async fn each_machine(
    commander: &Arc<Commander>,
    id: RequestId,
    command: Command,
    threads: Vec<ThreadId>,
    delivery: Delivery,
) -> Result<Reply, RpcError> {
    let Command::ThreadReorder { .. } = &command else {
        return Err(RpcError::internal("only thread.reorder names several threads"));
    };
    let wanted = threads.clone();
    let machines: Vec<Result<MachineId, RpcError>> = commander
        .read(move |core| wanted.iter().map(|t| core.thread_machine(t)).collect())
        .await;
    let mut parts: BTreeMap<MachineId, Vec<ThreadId>> = BTreeMap::new();
    for (thread, machine) in threads.into_iter().zip(machines) {
        if let Ok(machine) = machine {
            parts.entry(machine).or_default().push(thread);
        }
    }
    if parts.is_empty() {
        return Err(RpcError::new(ErrorCode::NotFound, "none of those threads exists"));
    }
    let single = parts.len() == 1;
    let mut first_error = None;
    for (machine, threads) in parts {
        let part = if single {
            id.clone()
        } else {
            RequestId(format!("{id}~{machine}"))
        };
        let command = Command::ThreadReorder { threads };
        if let Err(error) = forward(commander, &machine, part, command, delivery).await {
            first_error.get_or_insert(error);
        }
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(Reply::Accepted),
    }
}

/// Sends `command` to `machine` now, or queues it when the machine is offline and `delivery`
/// allows. The reply is the satellite's, unchanged.
pub async fn forward(
    commander: &Arc<Commander>,
    machine: &MachineId,
    id: RequestId,
    command: Command,
    delivery: Delivery,
) -> Result<Reply, RpcError> {
    // A request id the outbox knows: where it stands, whatever is asked now.
    let known = id.clone();
    if let Some(state) = commander
        .read(move |core| core.outbox_state(&known))
        .await
        .map_err(RpcError::internal)?
    {
        return state.answer();
    }
    let booting = Instant::now() + HOME_BOOT;
    let mut changes = commander.link_changes();
    loop {
        if let Some(linked) = commander.linked(machine) {
            return match send(commander, machine, &linked.link, &id, &command).await {
                Sent::Answered(outcome) => *outcome,
                Sent::Lost => Err(RpcError::new(
                    ErrorCode::Unreachable,
                    format!(
                        "the link to {machine} went while sending this, so it may have run. Send it again to find out."
                    ),
                )),
            };
        }
        match delivery {
            Delivery::Now => {
                // The home satellite starting with `ftll up` is not offline: wait for it.
                let starting = commander.home() == Some(machine) && !commander.home_seen();
                if !starting || Instant::now() >= booting {
                    return Err(unreachable(machine));
                }
                let _ = tokio::time::timeout_at(booting.into(), changes.changed()).await;
            }
            Delivery::WhenOnline { .. } => return queue(commander, machine, id, command, delivery).await,
        }
    }
}

async fn queue(
    commander: &Arc<Commander>,
    machine: &MachineId,
    id: RequestId,
    command: Command,
    delivery: Delivery,
) -> Result<Reply, RpcError> {
    let now = ftll_store::now();
    let expires_at = outbox::expiry(delivery, now)?;
    let target = machine.clone();
    let known = commander
        .read(move |core| core.registry.get(&target).is_some())
        .await;
    if !known && commander.home() != Some(machine) {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!("no machine {machine} has joined this construct"),
        ));
    }
    let target = machine.clone();
    let state = commander
        .with(move |inner| inner.core.outbox_queue(&id, &target, &command, expires_at, now))
        .await
        .map_err(RpcError::internal)??;
    tracing::info!(%machine, "queued a command until the machine is back");
    // It may have come back since it was found offline: deliver now if so.
    if commander.is_online(machine) {
        tokio::spawn(deliver(commander.clone(), machine.clone()));
    }
    state.answer()
}

/// Sends `machine` its queued commands, in order, one at a time, while it stays linked.
pub async fn deliver(commander: Arc<Commander>, machine: MachineId) {
    let turn = commander.delivery_lock(&machine);
    let _turn = turn.lock().await;
    loop {
        let Some(linked) = commander.linked(&machine) else {
            return;
        };
        let target = machine.clone();
        let next = commander
            .with(move |inner| inner.core.outbox_next(&target, ftll_store::now()))
            .await;
        let entry = match next {
            Ok(Some(entry)) => entry,
            Ok(None) => return,
            Err(error) => {
                tracing::error!(%machine, %error, "could not read the outbox");
                return;
            }
        };
        match send(&commander, &machine, &linked.link, &entry.request, &entry.command).await {
            Sent::Lost => return,
            Sent::Answered(outcome) => {
                let outcome = *outcome;
                tracing::info!(%machine, request = %entry.request, ok = outcome.is_ok(), "delivered a queued command");
                let request = entry.request.clone();
                let done = commander
                    .with(move |inner| {
                        inner
                            .core
                            .outbox_delivered(&request, &outcome, ftll_store::now())?;
                        crate::tools::thread::follow_up_delivered(&inner.core, &request, &outcome)
                    })
                    .await;
                if let Err(error) = done {
                    tracing::error!(%machine, %error, "could not record a delivery; it goes again");
                    return;
                }
                // What waits on this command (an agent's `wait` for its follow-up) reads the outbox
                // too: the run it started may have finished, and its last batch been mirrored,
                // before this was recorded, so nothing else would tell it.
                commander.mirrored();
            }
        }
    }
}

/// Expires queued commands whose time ran out, every `every`, and delivers to any machine that
/// is online with commands waiting (a queue that raced its machine's return). Ends with the
/// commander.
pub async fn sweep(commander: std::sync::Weak<Commander>, every: Duration) {
    let mut tick = tokio::time::interval(every);
    loop {
        tick.tick().await;
        let Some(commander) = commander.upgrade() else {
            return;
        };
        let swept = commander
            .with(|inner| {
                let expired = inner.core.outbox_expire(ftll_store::now())?;
                Ok::<_, crate::Error>((expired, inner.core.outbox_machines()?))
            })
            .await;
        match swept {
            Ok((expired, waiting)) => {
                if !expired.is_empty() {
                    tracing::info!(count = expired.len(), "queued commands expired");
                    // A `wait` on an expired follow-up says it never started: tell it.
                    commander.mirrored();
                }
                for machine in waiting {
                    if commander.is_online(&machine) {
                        tokio::spawn(deliver(commander.clone(), machine));
                    }
                }
            }
            Err(error) => tracing::error!(%error, "could not sweep the outbox"),
        }
    }
}

/// A reply naming a new thread or project, once the mirror has it, as a client sees it.
pub(crate) async fn settle(
    commander: &Arc<Commander>,
    machine: &MachineId,
    reply: Reply,
) -> Result<Reply, RpcError> {
    match reply {
        Reply::Thread { mut thread } => {
            let id = thread.id.clone();
            wait_mirror(commander, move |core| core.thread_log(&id).is_some()).await;
            thread.machine = Some(machine.clone());
            Ok(Reply::Thread { thread })
        }
        Reply::Project { project } => {
            let (id, on) = (project.id.clone(), machine.clone());
            wait_mirror(commander, move |core| {
                core.project(&id)
                    .ok()
                    .flatten()
                    .is_some_and(|p| p.checkouts.iter().any(|c| c.machine == on))
            })
            .await;
            let id = project.id.clone();
            let merged = commander
                .read(move |core| core.project(&id))
                .await
                .map_err(RpcError::internal)?;
            Ok(Reply::Project {
                project: merged.unwrap_or(project),
            })
        }
        other => Ok(other),
    }
}

/// Waits until `ready` holds of the core, re-checking after each mirrored batch, for at most
/// [`MIRROR_WAIT`].
pub(crate) async fn wait_mirror(
    commander: &Arc<Commander>,
    ready: impl Fn(&crate::Core) -> bool + Clone + Send + 'static,
) {
    let deadline = Instant::now() + MIRROR_WAIT;
    let mut ingests = commander.ingests();
    loop {
        let check = ready.clone();
        if commander.read(move |core| check(core)).await {
            return;
        }
        if tokio::time::timeout_at(deadline.into(), ingests.changed())
            .await
            .is_err()
        {
            tracing::warn!("a reply went before the mirror had what it names");
            return;
        }
    }
}

/// Threads matching `query` on every mirror, offline machines' included ([`crate::search`]). A
/// search a newer one on its channel stopped answers with no hits; the client has moved on.
async fn search(
    commander: &Arc<Commander>,
    query: String,
    limit: u32,
    channel: Option<String>,
) -> Result<Reply, RpcError> {
    let ticket = channel.map(|channel| commander.searches().take(&channel));
    let sources = commander.read(|core| core.search_sources()).await;
    let searched = query.clone();
    let found = tokio::task::spawn_blocking(move || {
        crate::search::search(&sources, &searched, limit, ticket.as_ref())
    })
    .await
    .map_err(RpcError::internal)?;
    Ok(Reply::SearchResults {
        query,
        hits: found.hits,
    })
}

/// Recovery: starts the mirror of `machine`, whose history went backwards, over from its log's
/// start. Its link ends, so it registers again and the new feed begins.
async fn remirror(commander: &Arc<Commander>, machine: MachineId) -> Result<Reply, RpcError> {
    let known = commander
        .read({
            let machine = machine.clone();
            move |core| core.machines().into_iter().any(|known| known.id == machine)
        })
        .await;
    if !known {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!("no machine {machine}"),
        ));
    }
    let (target, closing) = (machine.clone(), commander.clone());
    let started = commander
        .with(move |inner| {
            let now = ftll_store::now();
            if !inner.core.remirror(&target, now)? {
                return Ok(false);
            }
            // Its link ends in this turn, with the machine recorded offline, so nothing sees it
            // online with a closed link. It links again, and the new feed starts from the log's
            // start; the old link's own end then finds a newer generation and changes nothing.
            if let Some(linked) = closing.linked(&target) {
                let log = inner.core.registry.get(&target).map(|known| known.log.clone());
                if let Some(log) = log {
                    inner.core.disconnect(&target, &log, linked.generation, now)?;
                }
                closing.remove_link(&target, linked.generation);
                linked.link.close("the construct is mirroring this machine again");
            }
            Ok::<_, crate::Error>(true)
        })
        .await
        .map_err(RpcError::internal)?;
    if !started {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            format!("{machine}'s history is in step with its mirror; there is nothing to re-mirror"),
        ));
    }
    tracing::info!(%machine, "mirroring the machine again from its log's start");
    commander.fleet().touch();
    Ok(Reply::Accepted)
}
