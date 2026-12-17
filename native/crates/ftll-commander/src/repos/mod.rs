//! Repositories, not folders (G1, docs/REPOS.md): the commander's mirrors, the only copies that
//! talk to the host, and its one GitHub API client.

pub mod carry;
pub(crate) mod create;
pub(crate) mod edits;
pub mod github;
pub(crate) mod issues;
pub mod mirror;
pub mod publish;
pub mod pulls;
pub(crate) mod review;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use crate::Commander;

/// The name of the FTLL secret holding a GitHub token, in Settings, Secrets.
pub const TOKEN_SECRET: &str = "github.token";
/// How long a token from `gh auth token` is reused before asking `gh` again.
const GH_TOKEN_FOR: Duration = Duration::from_secs(10 * 60);

/// The commander's repositories.
pub struct Repos {
    pub mirrors: mirror::Mirrors,
    pub github: github::GitHub,
    pub(crate) actions: publish::Actions,
    pub(crate) creates: create::Creates,
    edits: edits::Edits,
    /// A cancelled reservation must release placement even when the host hasn't replied.
    pending: Mutex<HashMap<(MachineId, String), tokio::sync::oneshot::Sender<()>>>,
}

impl Repos {
    pub(crate) fn cancel_clone(&self, machine: &MachineId, job: &str) {
        if let Some(stop) = self
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&(machine.clone(), job.to_owned()))
        {
            let _ = stop.send(());
        }
    }

    /// With no token until [`token`] gives the client its source.
    pub fn new(data: &Path) -> Repos {
        let mirrors = mirror::Mirrors::new(data);
        let mut github = github::GitHub::persistent(data);
        github.heads = mirrors.heads.clone();
        Repos {
            mirrors,
            actions: Default::default(),
            creates: Default::default(),
            edits: Default::default(),
            pending: Default::default(),
            github,
        }
    }
}

/// Where the commander's GitHub token comes from: FTLL's secret [`TOKEN_SECRET`] when set, else
/// `gh auth token` on this machine (kept for a while), else none. Blocking: the client calls it
/// off the async workers.
pub fn token(commander: Weak<Commander>) -> github::Token {
    let from_gh: Arc<Mutex<Option<Asked>>> = Arc::default();
    Arc::new(move || {
        let secret = commander
            .upgrade()
            .and_then(|c| c.secrets_state().value_of(TOKEN_SECRET));
        if let Some(token) = secret.filter(|t| !t.trim().is_empty()) {
            return Some(token.trim().to_owned());
        }
        let mut kept = from_gh.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, token)) = kept.as_ref()
            && at.elapsed() < GH_TOKEN_FOR
        {
            return token.clone();
        }
        let token = gh_token();
        *kept = Some((Instant::now(), token.clone()));
        token
    })
}

/// When `gh` was last asked for a token, and what it said.
type Asked = (Instant, Option<String>);

/// `gh auth token` on this machine, if `gh` is there and signed in. Blocking, briefly.
fn gh_token() -> Option<String> {
    let out = std::process::Command::new("gh")
        .args(["auth", "token"])
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let token = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (out.status.success() && !token.is_empty()).then_some(token)
}

// Projects are repositories (G1, docs/REPOS.md §2.6, §2.7)

use ftll_protocol::placement::{Delivery, Place};
use ftll_protocol::repos::RepoKey;
use ftll_protocol::{Command as MachineCommand, ErrorCode, MachineId, ProjectId, Reply, RequestId, RpcError};

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

fn request(what: &str) -> RequestId {
    RequestId(format!("repos-{what}-{}", crate::build::random_suffix()))
}

/// The authenticated machine must already hold the project. The commander chooses its remote.
pub(super) async fn checkout(
    commander: &Commander,
    machine: &MachineId,
    id: ProjectId,
) -> Result<(RepoKey, String), RpcError> {
    let project = commander
        .read(move |core| core.project(&id))
        .await
        .map_err(internal)?
        .filter(|p| !p.sidebar.scratch && p.checkouts.iter().any(|c| &c.machine == machine))
        .ok_or_else(|| RpcError::new(ErrorCode::Forbidden, "No checkout of this project here"))?;
    match (project.repo, project.remote) {
        (Some(key), Some(url)) if RepoKey::remote(&url).as_ref() == Some(&key) => Ok((key, url)),
        _ => Err(RpcError::new(ErrorCode::Conflict, "The project has no origin")),
    }
}

/// `placement.repo_add`: the repository at `url` as a project, with a copy on `machine` (the
/// home satellite when `None`), cloned there from the commander's mirror.
pub async fn add(
    commander: &Arc<Commander>,
    url: &str,
    machine: Option<MachineId>,
    background: Option<(RequestId, ftll_protocol::placement::CloneDestination)>,
) -> Result<Reply, RpcError> {
    let url = url.trim();
    let key = RepoKey::remote(url).ok_or_else(|| {
        RpcError::new(
            ErrorCode::BadRequest,
            "Use an address without credentials, such as https://host/owner/repo or git@host:owner/repo",
        )
    })?;
    let machine = match machine {
        Some(machine) => machine,
        None => crate::server::router::home(commander).await?,
    };
    // Two clients can add the same repository on different machines before either has a
    // project id. Serialize the lookup and attachment independently of the mirror transfer.
    let _placing = commander.repos().mirrors.placement(&key).lock_owned().await;
    let wanted = key.clone();
    let existing = commander
        .read(move |core| core.projects())
        .await
        .map_err(internal)?
        .into_iter()
        .find(|p| p.repo.as_ref() == Some(&wanted) && !p.sidebar.scratch);
    if let Some(project) = &existing
        && project.checkouts.iter().any(|c| c.machine == machine)
    {
        return Ok(Reply::Project {
            project: project.clone(),
        });
    }
    if let Some((request, destination)) = background {
        use ftll_protocol::repos::{Command, Reply as Step};
        let prepare = Command::PrepareClone {
            request,
            url: url.to_owned(),
            destination,
            project: existing.map(|project| project.id),
        };
        let Step::Clone { mut job } = carry::ask(commander, &machine, prepare).await? else {
            return Err(internal("Expected a reserved checkout"));
        };
        job.machine = Some(machine.clone());
        if !job.state.ended() {
            let commander = commander.clone();
            let url = url.to_owned();
            let id = job.id.clone();
            let (stop, cancelled) = tokio::sync::oneshot::channel();
            commander
                .repos()
                .pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert((machine.clone(), id.clone()), stop);
            tokio::spawn(async move {
                // Another machine adding this repo must see the project id assigned here.
                let _placing = _placing;
                let source = tokio::select! {
                    _ = cancelled => return,
                    source = carry::initial(&commander, &machine, &key, &url) => source.map_err(|e| e.message),
                };
                commander
                    .repos()
                    .pending
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&(machine.clone(), id.clone()));
                let finish = Command::FinishClone { job: id, source };
                match carry::ask(&commander, &machine, finish).await {
                    Ok(Step::Clone { job }) => {
                        if let Some(id) = job.project {
                            crate::server::router::wait_mirror(&commander, move |core| {
                                core.project(&id)
                                    .ok()
                                    .flatten()
                                    .is_some_and(|p| p.checkouts.iter().any(|c| c.machine == machine))
                            })
                            .await;
                        }
                    }
                    Err(error) => tracing::warn!(%error, %key, "couldn't finish a mirror checkout"),
                    _ => tracing::warn!(%key, "expected a clone reply"),
                }
            });
        }
        return Ok(Reply::Repo(ftll_protocol::repo::Reply::Clone { job }));
    }
    let path = carry::ensure(commander, &machine, &key, url).await?;
    let command = match existing {
        Some(project) => MachineCommand::ProjectAttach {
            project: project.id,
            path,
        },
        None => MachineCommand::ProjectAdd { path },
    };
    let reply =
        crate::server::router::forward(commander, &machine, request("add"), command, Delivery::Now).await?;
    crate::server::router::settle(commander, &machine, reply).await
}

/// Before a thread of `project` is placed by `on`: a repository whose chosen machine has no copy
/// gets one there from the commander's mirror. Named machine: if it lacks a copy. Placement's own
/// pick: only when no machine with a copy is online and runs threads; then the least busy one
/// that does gets the copy. A folder project, or a scratch one, is left as it is.
pub async fn copy_for_thread(
    commander: &Arc<Commander>,
    project: &ProjectId,
    on: &Place,
) -> Result<(), RpcError> {
    let id = project.clone();
    let Some(project) = commander
        .read(move |core| core.project(&id))
        .await
        .map_err(internal)?
    else {
        return Ok(());
    };
    let (Some(key), Some(url)) = (project.repo.clone(), project.remote.clone()) else {
        return Ok(());
    };
    if project.sidebar.scratch || RepoKey::remote(&url).as_ref() != Some(&key) {
        return Ok(());
    }
    let mirrors = &commander.repos().mirrors;
    let _placing = mirrors.placement(&key).lock_owned().await;
    let id = project.id;
    let Some(project) = commander
        .read(move |core| core.project(&id))
        .await
        .map_err(internal)?
    else {
        return Ok(());
    };
    if project.repo.as_ref() != Some(&key) || project.remote.as_ref() != Some(&url) || project.sidebar.scratch
    {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "The project changed. Choose it again.",
        ));
    }
    let (machines, values) = commander
        .read(|core| (core.machines(), crate::settings::store::load(core.conn())))
        .await;
    let values = values.unwrap_or_default();
    let takes_threads = |machine: &MachineId| {
        let roles = ftll_protocol::fleet::roles(&values, machine);
        roles.threads
            && !roles.cordon
            && commander.is_online(machine)
            && !machines
                .iter()
                .find(|m| &m.id == machine)
                .and_then(|m| m.load)
                .is_some_and(|load| roles.full(load.running_threads))
    };
    let holds = |machine: &MachineId| project.checkouts.iter().any(|c| &c.machine == machine);
    let target = match on {
        Place::Machine { machine } => (!holds(machine)).then(|| machine.clone()),
        Place::Auto => {
            if project.checkouts.iter().any(|c| takes_threads(&c.machine)) {
                None
            } else {
                machines
                    .iter()
                    .filter(|m| takes_threads(&m.id))
                    .min_by_key(|m| (m.load.map(|l| l.running_runs).unwrap_or_default(), m.id.clone()))
                    .map(|m| m.id.clone())
            }
        }
    };
    let Some(target) = target else {
        // An existing checkout remains usable offline. Refresh its mirror off the thread's
        // launch path, without starting a mirror for a migrated, machine-local checkout.
        let owner = Arc::downgrade(commander);
        tokio::spawn(async move {
            if let Some(commander) = owner.upgrade() {
                commander.repos().mirrors.refresh_existing(&key, &url).await;
            }
        });
        return Ok(());
    };
    let path = carry::ensure(commander, &target, &key, &url).await?;
    let attach = MachineCommand::ProjectAttach {
        project: project.id.clone(),
        path,
    };
    let reply =
        crate::server::router::forward(commander, &target, request("attach"), attach, Delivery::Now).await?;
    crate::server::router::settle(commander, &target, reply).await?;
    Ok(())
}

/// Open pull requests share a fetch per repository each minute. Every half hour,
/// also revisit other mirrors active in the last day. Never catch up missed passes.
pub(crate) async fn refresh_recent(owner: Weak<Commander>) {
    use futures_util::{StreamExt, stream};
    let mut last = Instant::now();
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        let Some(commander) = owner.upgrade() else { return };
        let Ok(shell) = commander.read(|core| core.shell_snapshot()).await else {
            continue;
        };
        let general = last.elapsed() >= Duration::from_secs(30 * 60);
        if general {
            last = Instant::now();
        }
        let now = ftll_store::now();
        let mut recent = std::collections::HashSet::new();
        for thread in shell.threads {
            if (general && thread.updated_at >= now - 24 * 60 * 60 * 1000)
                || thread.pr.is_some_and(|pr| pr.state.is_open())
            {
                recent.insert(thread.project);
            }
        }
        let mirrors = &commander.repos().mirrors;
        let projects = shell.projects.into_iter().filter_map(|p| {
            if p.sidebar.scratch || !recent.contains(&p.id) {
                return None;
            }
            let (key, url) = (p.repo?, p.remote?);
            (RepoKey::remote(&url).as_ref() == Some(&key) && (general || key.parts().0 == "github.com"))
                .then_some((key, url))
        });
        stream::iter(projects)
            .for_each_concurrent(mirror::MAX_FETCHES, |(key, url)| async move {
                mirrors.refresh_existing(&key, &url).await;
            })
            .await;
    }
}

/// Expired waits no longer block requests, even if the client has made no calls since.
pub(crate) fn budget(commander: &Commander) -> ftll_protocol::repos::GitHubBudget {
    let budget = commander.repos().github.budget();
    ftll_protocol::repos::GitHubBudget {
        remaining: budget.remaining,
        limit: budget.limit,
        reset: budget.reset,
        waiting_until: budget.waiting_until.filter(|until| *until > ftll_store::now()),
        authenticated: budget.authenticated,
    }
}

/// `placement.github_repos`: the repositories the commander's token can see, most recently
/// pushed first. Filtering in the app keeps typing off the network.
pub(crate) async fn github_repos(commander: &Commander) -> Reply {
    use ftll_protocol::repo::HostRepo;
    use ftll_protocol::repos::{MAX_GITHUB_REPOS, Reply as R};
    let path = format!("/user/repos?per_page={MAX_GITHUB_REPOS}&sort=pushed");
    let found = commander.repos().github.get(&path).await;
    let (repos, why) = match found {
        Ok(listed) => {
            let repos = listed
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .filter_map(|repo| {
                    let url = repo.get("clone_url")?.as_str()?;
                    let name = repo.get("full_name")?.as_str()?;
                    if name.len() > 256 || url.len() > 512 {
                        return None;
                    }
                    let description = repo.get("description").and_then(|d| d.as_str()).unwrap_or_default();
                    Some(HostRepo {
                        name: name.to_owned(),
                        description: description.chars().take(256).collect(),
                        url: url.to_owned(),
                        private: repo.get("private").and_then(|p| p.as_bool()).unwrap_or(false),
                        default_branch: repo.get("default_branch").and_then(|b| b.as_str())
                            .filter(|b| !b.is_empty() && b.len() <= 256).map(str::to_owned),
                        updated_at: repo.get("updated_at").and_then(|d| d.as_str())
                            .and_then(|d| d.parse::<jiff::Timestamp>().ok()).map(|t| t.as_millisecond()),
                    })
                })
                .take(MAX_GITHUB_REPOS)
                .collect();
            (repos, None)
        }
        Err(github::Error::Limited { until }) => (
            Vec::new(),
            Some(format!(
                "GitHub asked FTLL to wait until {}. Paste the address meanwhile.",
                clock(until)
            )),
        ),
        Err(github::Error::Http { status: 401, .. }) => (
            Vec::new(),
            Some(
                "The construct isn't signed in to GitHub. Run gh auth login there, or add a github.token secret."
                    .to_owned(),
            ),
        ),
        Err(error) => (Vec::new(), Some(error.to_string())),
    };
    Reply::Repos(R::GitHub {
        repos,
        budget: budget(commander),
        why,
    })
}

/// `HH:MM` UTC for a Unix-ms time, for a sentence.
fn clock(at: ftll_protocol::Millis) -> String {
    let secs = at.div_euclid(1000).rem_euclid(86_400);
    format!("{:02}:{:02} UTC", secs / 3600, secs % 3600 / 60)
}
