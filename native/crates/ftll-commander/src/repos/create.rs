//! The user chooses an account, repository and visibility in git.publish.
//! Only its owning link can ask for creation, then a pinned first push.
//! A retry may resume a repository we created, never adopt an existing one.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use ftll_protocol::repo::{self, MAX_OWNERS, MAX_PROJECT_NAME};
use ftll_protocol::repos::{CreateStep, RepoKey, branch_ok};
use ftll_protocol::{Command, ErrorCode, MachineId, ProjectId, Reply, RequestId, RpcError};
use ftll_store::Subject;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use super::{carry, github::Graph};
use crate::Commander;

pub(crate) const SUBJECT: Subject = Subject {
    name: "github_publications",
    steps: &["
        CREATE TABLE github_publications(
            machine TEXT NOT NULL, project TEXT NOT NULL, repo TEXT NOT NULL,
            github_id INTEGER NOT NULL, private INTEGER NOT NULL,
            PRIMARY KEY(machine,project)
        );
    "],
    legacy: &[],
};

type Key = (MachineId, RequestId, ProjectId);

/// A forwarding guard is the only long-lived owner of a request. An old
/// response cannot grant a push to another request after a link is replaced.
#[derive(Default)]
pub(crate) struct Creates(Mutex<HashMap<Key, Weak<Pending>>>);

pub(crate) struct Pending {
    name: Option<String>,
    private: bool,
    state: Mutex<State>,
}

enum State {
    Ready,
    Created(RepoKey),
    Taken,
}

fn refused() -> RpcError {
    RpcError::new(
        ErrorCode::Forbidden,
        "No matching publish request is waiting on this machine.",
    )
}

fn conflict() -> RpcError {
    RpcError::new(
        ErrorCode::Conflict,
        "The repository or its visibility changed. Review the origin before publishing.",
    )
}

impl Creates {
    pub(crate) fn forwarding(
        &self,
        machine: &MachineId,
        id: &RequestId,
        command: &Command,
    ) -> Option<Arc<Pending>> {
        let Command::Repo(repo::Command::GitPublish {
            project,
            name,
            private,
            ..
        }) = command
        else {
            return None;
        };
        let key = (machine.clone(), id.clone(), project.clone());
        let mut calls = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        calls.retain(|_, pending| pending.strong_count() != 0);
        if let Some(pending) = calls.get(&key).and_then(Weak::upgrade) {
            return Some(pending);
        }
        let pending = Arc::new(Pending {
            name: name.clone(),
            private: *private,
            state: Mutex::new(State::Ready),
        });
        calls.insert(key, Arc::downgrade(&pending));
        Some(pending)
    }

    fn take(&self, key: &Key, step: &CreateStep) -> Result<(Arc<Pending>, Option<RepoKey>), RpcError> {
        let pending = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(key)
            .and_then(Weak::upgrade)
            .ok_or_else(refused)?;
        let mut state = pending.state.lock().unwrap_or_else(PoisonError::into_inner);
        let repo = match (&*state, step) {
            (State::Ready, CreateStep::Create { .. }) => None,
            (State::Created(repo), CreateStep::Push { .. }) => Some(repo.clone()),
            _ => return Err(refused()),
        };
        *state = State::Taken;
        drop(state);
        Ok((pending, repo))
    }
}

const OWNER: &str = r#"query PublishOwners($limit:Int!) {
    viewer { login organizations(first:$limit) { nodes { login } } }
}"#;

async fn accounts(graph: &Graph<'_>) -> Result<(String, Vec<String>), RpcError> {
    let data = graph.ask(OWNER, json!({"limit":MAX_OWNERS})).await?;
    let viewer = &data["viewer"];
    let login = viewer["login"]
        .as_str()
        .filter(|v| !v.is_empty())
        .ok_or_else(conflict)?
        .to_owned();
    let orgs = viewer["organizations"]["nodes"]
        .as_array()
        .ok_or_else(conflict)?
        .iter()
        .take(MAX_OWNERS)
        .filter_map(|org| org["login"].as_str().map(str::to_owned))
        .collect();
    Ok((login, orgs))
}

pub(crate) async fn owners(c: &Commander, project: ProjectId) -> Result<Reply, RpcError> {
    if c.read(move |core| core.project(&project))
        .await
        .map_err(RpcError::internal)?
        .is_none_or(|p| p.sidebar.scratch)
    {
        return Err(refused());
    }
    let result = async {
        let graph = c.repos().github.graph().await?;
        accounts(&graph).await
    }
    .await;
    let (login, orgs, why) = match result {
        Ok((login, orgs)) => (Some(login), orgs, None),
        Err(e) => (None, vec![], Some(e.message)),
    };
    Ok(Reply::Repo(repo::Reply::PublishOwners { login, orgs, why }))
}

fn confirmed(data: &Value, key: &RepoKey, private: bool) -> Result<i64, RpcError> {
    if !data["full_name"]
        .as_str()
        .is_some_and(|name| name.eq_ignore_ascii_case(key.short()))
        || data["private"] != private
        || data
            .get("visibility")
            .is_some_and(|v| v != if private { "private" } else { "public" })
    {
        return Err(conflict());
    }
    data["id"].as_i64().filter(|&id| id > 0).ok_or_else(conflict)
}

async fn receipt(c: &Commander, key: &Key, repo: &RepoKey, private: bool) -> Result<Option<i64>, RpcError> {
    let (machine, _, project) = key.clone();
    let wanted = repo.as_str().to_owned();
    c.with(move |inner| {
        let stored: Option<(String, bool, i64)> = inner
            .core
            .conn()
            .query_row(
                "SELECT repo,private,github_id FROM github_publications WHERE machine=?1 AND project=?2",
                params![machine.as_str(), project.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(RpcError::internal)?;
        match stored {
            None => Ok(None),
            Some((name, visibility, id)) if name == wanted && visibility == private => Ok(Some(id)),
            Some(_) => Err(conflict()),
        }
    })
    .await
}

async fn verify(graph: &Graph<'_>, repo: &RepoKey, private: bool, id: i64) -> Result<(), RpcError> {
    let data = graph.fresh(&format!("/repos/{}", repo.short())).await?;
    if confirmed(&data, repo, private)? != id {
        return Err(conflict());
    }
    Ok(())
}

pub(crate) async fn run(
    c: &Arc<Commander>,
    machine: &MachineId,
    request: RequestId,
    project: ProjectId,
    step: CreateStep,
) -> Result<RepoKey, RpcError> {
    let key = (machine.clone(), request, project.clone());
    let creates = &c.repos().creates;
    let (pending, created) = creates.take(&key, &step)?;
    let private = pending.private;
    let found = c
        .read(move |core| core.project(&project))
        .await
        .map_err(RpcError::internal)?
        .filter(|p| !p.sidebar.scratch)
        .ok_or_else(refused)?;
    let checkout = found
        .checkouts
        .iter()
        .find(|item| &item.machine == machine)
        .ok_or_else(refused)?;
    let graph = c.repos().github.graph().await?;
    if let (CreateStep::Push { branch, commit }, Some(repo)) = (&step, created) {
        if !branch_ok(branch) || found.repo.as_ref().is_some_and(|other| other != &repo) {
            return Err(conflict());
        }
        let id = receipt(c, &key, &repo, private).await?.ok_or_else(refused)?;
        let url = format!("https://{repo}.git");
        carry::push_head(
            c,
            machine,
            &repo,
            &url,
            branch,
            Some((branch, commit)),
            verify(&graph, &repo, private, id),
        )
        .await?;
        return Ok(repo);
    }
    let CreateStep::Create { origin } = step else {
        return Err(refused());
    };
    let name = pending
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| checkout.path.rsplit(['/', '\\']).next().unwrap_or_default());
    let (login, _) = accounts(&graph).await?;
    let (owner, name) = name.split_once('/').unwrap_or((&login, name));
    if name.is_empty() || name.len() > MAX_PROJECT_NAME || name.starts_with('-') || name.ends_with(".git") {
        return Err(RpcError::bad_request("Choose a valid repository name."));
    }
    let repo = RepoKey::parse(&format!("github.com/{owner}/{name}")).ok_or_else(conflict)?;
    if !format!("{owner}/{name}").eq_ignore_ascii_case(repo.short())
        || origin.as_ref().is_some_and(|r| r != &repo)
        || found.repo.as_ref().is_some_and(|r| r != &repo)
    {
        return Err(conflict());
    }
    let _held = c.repos().mirrors.placement(&repo).lock_owned().await;
    if let Some(id) = receipt(c, &key, &repo, private).await? {
        verify(&graph, &repo, private, id).await?;
    } else {
        if origin.is_some() || found.repo.is_some() {
            return Err(conflict());
        }
        let path = if owner.eq_ignore_ascii_case(&login) {
            "/user/repos".to_owned()
        } else {
            format!("/orgs/{owner}/repos")
        };
        let data = graph
            .create(&path, json!({"name":name,"private":private}))
            .await?;
        let id = confirmed(&data, &repo, private)?;
        let (machine, _, project) = key.clone();
        let stored = repo.as_str().to_owned();
        c.with(move |inner| {
            inner.core.conn().execute(
                "INSERT INTO github_publications(machine,project,repo,github_id,private)
                 VALUES(?1,?2,?3,?4,?5)",
                params![machine.as_str(), project.as_str(), stored, id, private],
            )
        })
        .await
        .map_err(RpcError::internal)?;
    }
    *pending.state.lock().unwrap_or_else(PoisonError::into_inner) = State::Created(repo.clone());
    Ok(repo)
}
