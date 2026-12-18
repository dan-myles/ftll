//! A satellite can ask for the upstream step only while its commander is forwarding that
//! thread's git action. The link names the machine, the mirrored project names the remote,
//! and the original command supplies the PR text. A satellite never supplies a destination URL.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use ftll_protocol::git::{GitActionDone, PrState, PrText, ThreadPr};
use ftll_protocol::repos::{Publish, RepoKey};
use ftll_protocol::{Command, ErrorCode, MachineId, Reply, RequestId, RpcError, ThreadId};
use serde_json::{Value, json};

use super::{carry, github::GitHub};
use crate::Commander;

type Key = (MachineId, RequestId, ThreadId);

#[derive(Default)]
pub(crate) struct Actions(Mutex<HashMap<Key, Pending>>);

struct Pending {
    forwards: usize,
    pr: Option<PrText>,
    pushed: bool,
}

pub(crate) struct Forwarding<'a>(&'a Actions, Key);

impl Drop for Forwarding<'_> {
    fn drop(&mut self) {
        let mut active = self.0.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(pending) = active.get_mut(&self.1) {
            pending.forwards -= 1;
            if pending.forwards == 0 {
                active.remove(&self.1);
            }
        }
    }
}

impl Actions {
    pub(crate) fn forwarding(
        &self,
        machine: &MachineId,
        id: &RequestId,
        command: &Command,
    ) -> Option<Forwarding<'_>> {
        let Command::GitAction {
            thread, action, pr, ..
        } = command
        else {
            return None;
        };
        if !action.pushes() {
            return None;
        }
        let key = (machine.clone(), id.clone(), thread.clone());
        let mut active = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let pending = active.entry(key.clone()).or_insert_with(|| Pending {
            forwards: 0,
            pr: pr.clone().filter(|_| action.opens_pr()),
            pushed: false,
        });
        pending.forwards += 1;
        Some(Forwarding(self, key))
    }

    fn take(&self, machine: &MachineId, step: &Publish) -> Result<Option<PrText>, RpcError> {
        let refused = || {
            RpcError::new(
                ErrorCode::Forbidden,
                "No matching git action is waiting on this machine",
            )
        };
        let key = (machine.clone(), step.request.clone(), step.thread.clone());
        let mut active = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let pending = active.get_mut(&key).ok_or_else(refused)?;
        if !pending.pushed && step.base.is_none() {
            pending.pushed = true;
            return Ok(None);
        }
        if step.base.is_some()
            && let Some(text) = pending.pr.take()
        {
            if text.base.is_some() && text.base != step.base {
                return Err(refused());
            }
            pending.pushed = true;
            return Ok(Some(text));
        }
        Err(refused())
    }
}

pub(crate) async fn run(
    commander: &Arc<Commander>,
    machine: &MachineId,
    step: Publish,
) -> Result<Reply, RpcError> {
    let pr = commander.repos().actions.take(machine, &step)?;
    let id = step.thread.clone();
    let owner = machine.clone();
    let project = commander
        .read(move |core| {
            crate::hub::mirrored(core, &id)
                .filter(|t| t.machine.as_ref() == Some(&owner))
                .map(|t| t.project)
        })
        .await
        .ok_or_else(|| RpcError::new(ErrorCode::Forbidden, "No such thread on this machine"))?;
    let (key, url) = super::checkout(commander, machine, project).await?;
    if !ftll_protocol::repos::branch_ok(&step.source)
        || !ftll_protocol::repos::branch_ok(&step.branch)
        || step
            .base
            .as_deref()
            .is_some_and(|b| !ftll_protocol::repos::branch_ok(b))
    {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            "Invalid repository or branch",
        ));
    }
    let mut done = GitActionDone::default();
    if let (Some(text), Some(base)) = (pr, step.base.as_deref()) {
        let mirrors = &commander.repos().mirrors;
        // A folder opened on an already-pushed branch may have no mirror yet.
        mirrors.fetch(&key, &url).await.map_err(RpcError::internal)?;
        let _held = mirrors.state(&key).lock_owned().await;
        let head = format!("refs/heads/{}", step.branch);
        let oid = super::mirror::git(&mirrors.path(&key), &["rev-parse", "--verify", &head])
            .await
            .map_err(RpcError::internal)?;
        if oid.trim() != step.commit {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                "Push the current branch before opening a pull request",
            ));
        }
        done.pr = Some(
            pull_request(
                &commander.repos().github,
                &key,
                &step.branch,
                base,
                &step.commit,
                &text,
            )
            .await?,
        );
    } else {
        carry::push_head(
            commander,
            machine,
            &key,
            &url,
            &step.branch,
            Some((&step.source, &step.commit)),
            std::future::ready(Ok(())),
        )
        .await?;
        let thread = step.thread.clone();
        commander
            .read(move |core| crate::autopilot::wake(core, &thread))
            .await;
        done.pushed = Some(format!("origin/{}", step.branch));
    }
    Ok(Reply::GitActionDone { done })
}

const FIND: &str = r#"query($owner:String!, $repo:String!, $branch:String!, $ref:String!) {
  repository(owner:$owner,name:$repo) { id ref(qualifiedName:$ref) { target { oid } }
    pullRequests(states:OPEN, headRefName:$branch, first:20) {
      nodes { number url title isDraft headRefName baseRefName isCrossRepository }
    }
  }
}"#;
const CREATE: &str = r#"mutation($input:CreatePullRequestInput!) {
  createPullRequest(input:$input) { pullRequest { number url title isDraft headRefName baseRefName } }
}"#;

fn github_error(value: &Value) -> RpcError {
    let message = value
        .pointer("/errors/0/message")
        .and_then(Value::as_str)
        .unwrap_or("GitHub didn't return a pull request");
    RpcError::new(ErrorCode::Conflict, message)
}

/// A retry looks for the PR first, including after losing the reply to a successful mutation.
pub async fn pull_request(
    github: &GitHub,
    key: &RepoKey,
    branch: &str,
    base: &str,
    commit: &str,
    text: &PrText,
) -> Result<ThreadPr, RpcError> {
    let (host, owner, name) = key.parts();
    if host != "github.com" {
        return Err(RpcError::new(
            ErrorCode::Unsupported,
            "The construct opens pull requests on GitHub",
        ));
    }
    let found = github
        .graphql(
            FIND,
            json!({"owner": owner, "repo": name, "branch": branch, "ref": format!("refs/heads/{branch}")}),
        )
        .await
        .map_err(RpcError::internal)?;
    let repo = &found["data"]["repository"];
    let id = repo["id"].as_str().ok_or_else(|| github_error(&found))?;
    if repo["ref"]["target"]["oid"].as_str() != Some(commit) {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "The branch changed on GitHub. Review it again.",
        ));
    }
    let open = repo["pullRequests"]["nodes"]
        .as_array()
        .ok_or_else(|| github_error(&found))?;
    let created;
    let pr = if let Some(pr) = open
        .iter()
        .find(|p| p["isCrossRepository"] == false && p["headRefName"] == branch)
    {
        pr
    } else {
        created = github.graphql(CREATE, json!({"input": {
            "repositoryId": id, "headRefName": branch, "baseRefName": base, "title": text.title.trim(),
            "body": text.body.trim(), "draft": text.draft,
        }})).await.map_err(RpcError::internal)?;
        created
            .pointer("/data/createPullRequest/pullRequest")
            .filter(|pr| pr.is_object())
            .ok_or_else(|| github_error(&created))?
    };
    if pr["headRefName"] != branch
        || text
            .base
            .as_deref()
            .is_some_and(|expected| pr["baseRefName"] != expected)
    {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "The pull request uses different branches. Check the head and base on GitHub.",
        ));
    }
    let field = |name: &str| {
        pr[name]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| github_error(pr))
    };
    Ok(ThreadPr {
        number: pr["number"].as_u64().ok_or_else(|| github_error(pr))?,
        url: field("url")?,
        title: field("title")?,
        head: field("headRefName")?,
        base: field("baseRefName")?,
        state: if pr["isDraft"] == true {
            PrState::Draft
        } else {
            PrState::Open
        },
        ..Default::default()
    })
}
