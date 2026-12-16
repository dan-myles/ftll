//! Settings the commander keeps (`settings.*`, `ftll_protocol::settings`), and provider commands
//! (`provider.*`) forwarded to the machine they name.
//!
//! - A change runs under the core's lock: it answers a repeat of its request id from the
//!   receipt, checks `expect` against the revision there, and commits the value, the next
//!   revision and the receipt in one transaction. Only then are the pushes woken, so every
//!   machine whose settings changed gets a new bundle ([`for_machine`] is part of its plan).
//! - MCP servers are assigned through loadouts FTLL keeps for its settings, one per level
//!   ([`ftll_protocol::settings::loadout_for`]), changed through the loadout commands with
//!   request ids derived from the client's, one assignment at a time.
//! - New threads take their project's default model, and are refused a model whose provider is
//!   turned off for their project ([`thread_create`]).

pub mod store;
mod usage;

use std::sync::{Arc, LazyLock};

use ftll_protocol::config::{self, Assignment, Expect, Item, Loadout, Scope};
use ftll_protocol::placement::Delivery;
use ftll_protocol::settings::{self, Assignments, Command, Level, MachineSettings, Reply, Values};
use ftll_protocol::{ErrorCode, MachineId, ProjectId, RequestId, RpcError};

use crate::Commander;
use crate::core::Core;
pub use store::SETTINGS;

/// One MCP assignment at a time: each reads a loadout and writes it back.
static ASSIGNING: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(|| tokio::sync::Mutex::new(()));

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

fn bad(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, message)
}

fn wrap(reply: Reply) -> ftll_protocol::Reply {
    ftll_protocol::Reply::Settings(reply)
}

/// Answers one `settings.*` command from a client.
pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    command: Command,
) -> Result<ftll_protocol::Reply, RpcError> {
    match command {
        Command::Usage { days } => usage::report(commander, days).await.map(wrap),
        Command::SlackList { list, cursor } => {
            crate::slack::choices(commander, list, &cursor).await.map(wrap)
        }
        Command::Get => Ok(wrap(Reply::Values {
            values: commander
                .read(|core| store::load(core.conn()))
                .await
                .map_err(internal)?,
        })),
        Command::Set {
            key,
            level,
            value,
            expect,
        } => set(commander, id, key, level, value, expect).await,
        Command::McpAssignments => Ok(wrap(Reply::Assignments {
            assignments: commander.read(assignments).await?,
        })),
        Command::McpAssign { server, level, on } => assign(commander, id, server, level, on).await,
    }
}

async fn set(
    commander: &Arc<Commander>,
    id: RequestId,
    key: String,
    level: Level,
    value: Option<serde_json::Value>,
    expect: Option<u64>,
) -> Result<ftll_protocol::Reply, RpcError> {
    settings::check_set(&key, &level, value.as_ref()).map_err(bad)?;
    let (values, committed) = commander
        .with(move |inner| -> Result<(Values, bool), RpcError> {
            let core = &mut inner.core;
            if let Some(values) = store::receipt(core.conn(), &id).map_err(internal)? {
                return Ok((values, false));
            }
            let mut values = store::load(core.conn()).map_err(internal)?;
            if let Some(expect) = expect
                && expect != values.rev
            {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    format!(
                        "settings changed since you looked (revision {} now, not {expect}); read them again",
                        values.rev
                    ),
                ));
            }
            if value.is_some() && values.get(&key, &level).is_none() && values.len() >= settings::MAX_ENTRIES
            {
                return Err(bad(format!(
                    "a construct keeps at most {} values",
                    settings::MAX_ENTRIES
                )));
            }
            if key == settings::REPOSITORIES
                && let Some(value) = &value
            {
                let members = settings::repositories(value).map_err(bad)?;
                if !members.is_empty() && core.together(&members).map_err(internal)?.is_empty() {
                    return Err(bad("Register every repository on at least one common machine"));
                }
            }
            let next = values.rev + 1;
            values.put(&key, level.clone(), value.clone());
            values.rev = next;
            let update_export = key == OTLP;
            let (receipt, now) = (values.clone(), ftll_store::now());
            core.write(Vec::new(), move |tx| {
                store::put(tx, &key, &level, value.as_ref(), next)?;
                store::save_receipt(tx, &id, &receipt, now)
            })
            .map_err(internal)?;
            // Apply in commit order so a delayed save cannot turn export back on after a reset.
            if update_export {
                apply_otlp(&values, core.dir());
            }
            Ok((values, true))
        })
        .await?;
    if committed {
        // Every machine's plan includes its settings: a new hash wakes its push.
        commander.loadouts().changed();
        // Outbox and the decision queue: the attention policy may have changed.
        commander.queue_signal().bump();
        // Build hosts and device mirrors (F1): a machine's roles show on the Machines screen.
        commander.fleet().touch();
    }
    Ok(wrap(Reply::Values { values }))
}

// Fleet roles (F1)
/// Gives `machine` the roles `duties` come to on it (labels say where devices can run), unless it
/// has roles of its own already: a satellite's first registration after its pairing. True when
/// it wrote anything. Runs in the same core turn as the registration, before the machine is
/// online, so placement never sees it with the wrong roles.
pub(crate) fn apply_duties(
    core: &mut crate::core::Core,
    machine: &MachineId,
    duties: &[ftll_protocol::fleet::Duty],
    labels: &[ftll_protocol::fleet::Label],
) -> crate::Result<bool> {
    use ftll_protocol::fleet;
    let mut values = store::load(core.conn())?;
    let level = Level::Machine {
        machine: machine.clone(),
    };
    let own = [fleet::THREADS, fleet::BUILD, fleet::DEVICES]
        .iter()
        .any(|key| values.get(key, &level).is_some());
    if own {
        return Ok(false);
    }
    let next = values.rev + 1;
    let changes = fleet::duty_settings(duties, labels);
    for (key, on) in &changes {
        values.put(key, level.clone(), Some(serde_json::Value::Bool(*on)));
    }
    core.write(Vec::new(), move |tx| {
        for (key, on) in &changes {
            store::put(tx, key, &level, Some(&serde_json::Value::Bool(*on)), next)?;
        }
        Ok(())
    })?;
    Ok(true)
}

// Diagnostics (N3/S5)
const OTLP: &str = "diagnostics.otlp_endpoint";

/// Sends this process's traces, warnings and resource metrics where `diagnostics.otlp_endpoint` says, or nowhere:
/// at start, and after each change.
pub async fn sync_otlp(commander: &Arc<Commander>) {
    commander
        .read(|core| {
            if let Ok(values) = store::load(core.conn()) {
                apply_otlp(&values, core.dir());
            }
        })
        .await;
}

fn apply_otlp(values: &Values, dir: &std::path::Path) {
    let text = values.resolve(OTLP, None, None).value;
    let endpoint = text
        .as_str()
        .and_then(|text| settings::otlp_endpoint(text).ok().flatten());
    ftll_otlp::set(endpoint, dir);
}

/// The settings `machine` runs with: its values, and overrides for the projects it holds.
pub fn for_machine(core: &Core, machine: &MachineId) -> Result<MachineSettings, RpcError> {
    let values = store::load(core.conn()).map_err(internal)?;
    if values.is_empty() {
        return Ok(MachineSettings::default());
    }
    let projects: Vec<ProjectId> = core
        .projects()
        .map_err(internal)?
        .into_iter()
        .filter(|project| {
            project
                .checkouts
                .iter()
                .any(|checkout| &checkout.machine == machine)
        })
        .map(|project| project.id)
        .collect();
    Ok(values.for_machine(machine, &projects))
}

/// A secret the settings name for `machine`: the external OpenCode server's password.
pub fn secrets(settings: &MachineSettings) -> Vec<String> {
    let server = settings.text("opencode.server", None);
    let password = settings.text("opencode.password", None);
    if server == "external" && !password.is_empty() {
        vec![password]
    } else {
        Vec::new()
    }
}

pub(crate) fn layout(
    values: &Values,
    project: &ProjectId,
) -> Result<Vec<ftll_protocol::git::Repository>, RpcError> {
    let Some(value) = values.get(
        settings::REPOSITORIES,
        &Level::Project {
            project: project.clone(),
        },
    ) else {
        return Ok(Vec::new());
    };
    let layout = settings::repositories(value).map_err(bad)?;
    ftll_protocol::git::check_layout(project, &layout).map_err(bad)?;
    Ok(layout)
}

/// `thread.create` as the settings shape it: with no model named, the default in effect now
/// (the project's, else the machine's, else the global one); refused when its model's provider is
/// turned off for the project. The default is pinned here, at creation, because a machine applies
/// settings when its bundle arrives: a thread created just after the default changed would
/// otherwise start on the machine's old one. Moving a thread to another project takes only that
/// project's own default, so a move never quietly changes a thread's model.
pub async fn thread_create(
    commander: &Arc<Commander>,
    command: ftll_protocol::Command,
    machine: &MachineId,
) -> Result<ftll_protocol::Command, RpcError> {
    use ftll_protocol::Command;
    let mut command = command;
    let (project, model, moving) = match &mut command {
        Command::ThreadCreate { project, model, .. } | Command::ThreadImport { project, model, .. } => {
            (project, model, false)
        }
        Command::ThreadMoveProject { project, model, .. } => (project, model, true),
        _ => return Ok(command),
    };
    let values = commander
        .read(|core| store::load(core.conn()))
        .await
        .map_err(internal)?;
    *model = model.take().or_else(|| {
        let resolved = values.resolve("models.default", Some(machine), Some(project));
        let pinned = match resolved.from {
            Some(Level::Project { .. }) => true,
            Some(_) => !moving,
            None => false,
        };
        pinned
            .then(|| resolved.value.as_str().map(str::to_owned))
            .flatten()
    });
    if let Some(model) = model.as_ref()
        && let Some((provider, _)) = model.split_once('/')
    {
        let disabled = values.resolve("providers.disabled", Some(machine), Some(project));
        let off = disabled
            .value
            .as_array()
            .is_some_and(|list| list.iter().any(|p| p.as_str() == Some(provider)));
        if off {
            return Err(bad(format!(
                "the provider {provider} is turned off for this project in Settings; pick another model"
            )));
        }
    }
    // Pin the choice before outbox delivery. A machine may still be applying
    // a previous settings bundle, including after a layout was removed.
    let members = layout(&values, project)?;
    use ftll_protocol::WorkspaceChoice;
    match &mut command {
        Command::ThreadCreate {
            project, workspace, ..
        } => {
            if let WorkspaceChoice::ProjectDefault { worktree } = workspace {
                *workspace = if members.is_empty() {
                    values
                        .project_workspace(project)
                        .unwrap_or(settings::ProjectWorkspace {
                            worktree: *worktree,
                            base: None,
                        })
                        .choice()
                } else {
                    WorkspaceChoice::Local
                };
            }
            if matches!(workspace, WorkspaceChoice::Repositories { .. }) {
                return Err(bad("Choose repositories in project settings"));
            }
            if !members.is_empty() {
                if !matches!(
                    workspace,
                    WorkspaceChoice::Local | WorkspaceChoice::NewWorktree { base: None }
                ) {
                    return Err(bad(
                        "Open an individual repository to choose a branch, worktree or pull request",
                    ));
                }
                *workspace = WorkspaceChoice::Repositories { members };
            }
        }
        Command::ThreadImport { repositories, .. } => *repositories = Some(members),
        _ => {}
    }
    Ok(command)
}

// MCP assignments

fn scope_of(level: &Level) -> Scope {
    match level {
        Level::Global => Scope::Global,
        Level::Machine { machine } => Scope::Machine {
            machine: machine.clone(),
        },
        Level::Project { project } => Scope::Project {
            project: project.clone(),
        },
    }
}

fn level_of(scope: &Scope) -> Level {
    match scope {
        Scope::Global => Level::Global,
        Scope::Machine { machine } => Level::Machine {
            machine: machine.clone(),
        },
        Scope::Project { project } => Level::Project {
            project: project.clone(),
        },
    }
}

/// Where the settings' own loadouts assign each catalog entry.
fn assignments(core: &Core) -> Result<Assignments, RpcError> {
    let rows = crate::loadout::store::loadouts(core.conn()).map_err(internal)?;
    let assigned = crate::loadout::store::assignments(core.conn()).map_err(internal)?;
    let mut out = Assignments::new();
    for assignment in assigned {
        let level = level_of(&assignment.scope);
        if settings::loadout_for(&level) != assignment.loadout {
            continue;
        }
        let Some(row) = rows.get(&assignment.loadout) else {
            continue;
        };
        for item in &row.loadout.items {
            if let Item::McpRef(reference) = item {
                out.entry(reference.name.clone()).or_default().push(level.clone());
            }
        }
    }
    for levels in out.values_mut() {
        levels.sort();
        levels.dedup();
    }
    Ok(out)
}

async fn assign(
    commander: &Arc<Commander>,
    id: RequestId,
    server: String,
    level: Level,
    on: bool,
) -> Result<ftll_protocol::Reply, RpcError> {
    let _one = ASSIGNING.lock().await;
    let name = settings::loadout_for(&level);
    let (current, entry) = {
        let (name, server) = (name.clone(), server.clone());
        commander
            .read(move |core| -> Result<_, RpcError> {
                let rows = crate::loadout::store::loadouts(core.conn()).map_err(internal)?;
                let entry = crate::loadout::mcp::entry_named(core, &server).map_err(internal)?;
                Ok((
                    rows.get(&name).map(|row| (row.loadout.clone(), row.revision)),
                    entry,
                ))
            })
            .await?
    };
    if on && entry.is_none() {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!("the catalog has no MCP server {server}"),
        ));
    }
    let (mut loadout, expect) = match current {
        Some((loadout, revision)) => (loadout, Expect::At { revision }),
        None => {
            let mut loadout = Loadout::new(name.clone());
            loadout.description = "MCP servers assigned in FTLL's Settings".into();
            (loadout, Expect::New)
        }
    };
    let reference = crate::loadout::mcp::reference(server.clone());
    let had = loadout.items.contains(&reference);
    let step = |n: u32| RequestId::from(format!("{id}/{n}").as_str());
    if on && !had {
        loadout.items.push(reference);
    } else if !on && had {
        loadout.items.retain(|item| item != &reference);
    }
    if on != had {
        let put = config::Command::LoadoutPut { loadout, expect };
        crate::loadout::command(commander, step(1), put).await?;
    }
    if on {
        let assignment = Assignment {
            loadout: name,
            scope: scope_of(&level),
        };
        crate::loadout::command(commander, step(2), config::Command::Assign { assignment }).await?;
    }
    Ok(wrap(Reply::Assignments {
        assignments: commander.read(assignments).await?,
    }))
}

// Providers

/// Answers one `provider.*` command: forwards it to the machine it names, or the home machine,
/// with that machine filled in, so the reply and any retry name the same machine.
pub async fn provider(
    commander: &Arc<Commander>,
    id: RequestId,
    command: ftll_protocol::provider::Command,
) -> Result<ftll_protocol::Reply, RpcError> {
    command.validate().map_err(bad)?;
    let machine = match command.machine().cloned() {
        Some(machine) => machine,
        None => commander.read(|core| core.home_machine()).await?,
    };
    // Logins change only on a machine that is there: never queued for later.
    let command = ftll_protocol::Command::Provider(command.on(machine.clone()));
    crate::server::router::forward(commander, &machine, id, command, Delivery::Now).await
}
