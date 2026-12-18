//! A thread's PR, its latest checks and its reviews in one GitHub query. The commander
//! resolves the repository. A satellite can select a PR or a branch in that repository only.

use ftll_protocol::repos::{PullRead, PullSelector, RepoKey};
use ftll_protocol::{ErrorCode, RpcError};
use serde_json::{Value, json};

use super::github::{Class, Error, GitHub, Shape};

/// Flatten connection edges to the same records the satellite already reads from gh.
pub async fn read(
    github: &GitHub,
    key: &RepoKey,
    selector: &PullSelector,
    fresh: bool,
) -> Result<PullRead, RpcError> {
    let (host, owner, repo) = key.parts();
    if host != "github.com" {
        return Err(RpcError::new(
            ErrorCode::Unsupported,
            "This repository isn't on GitHub",
        ));
    }
    let number;
    let selector = if let PullSelector::Url(url) = selector {
        let (remote, suffix) = url
            .split_once("/pull/")
            .ok_or_else(|| RpcError::new(ErrorCode::BadRequest, "Invalid pull request URL"))?;
        if RepoKey::parse(remote).as_ref() != Some(key) {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                "The pull request belongs to another repository",
            ));
        }
        number = PullSelector::Number(
            suffix
                .split(['?', '#', '/'])
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or_default(),
        );
        &number
    } else {
        selector
    };
    let (shape, variables) = match selector {
        PullSelector::Number(number) if (1..=i32::MAX as u64).contains(number) => (
            if fresh { Shape::Inspect } else { Shape::Pull },
            json!({"owner":owner, "repo":repo, "number":number}),
        ),
        PullSelector::Branch(branch) if ftll_protocol::repos::branch_ok(branch) => {
            (Shape::Head, json!({"owner":owner, "repo":repo, "branch":branch}))
        }
        _ => return Err(RpcError::new(ErrorCode::BadRequest, "Invalid pull request")),
    };
    let response = match github
        .pull(
            shape,
            variables,
            if fresh { Class::Interactive } else { Class::Watch },
        )
        .await
    {
        Ok(value) => value,
        Err(Error::Limited { .. }) => return Ok(PullRead::Limited),
        Err(error) => return Err(RpcError::internal(error)),
    };
    if let Some(error) = response.pointer("/errors/0/message").and_then(Value::as_str) {
        return Err(RpcError::new(ErrorCode::Conflict, error));
    }
    let login = response
        .pointer("/data/viewer/login")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let repository = &response["data"]["repository"];
    let found = match selector {
        PullSelector::Number(_) | PullSelector::Url(_) => {
            repository.get("pullRequest").filter(|p| !p.is_null())
        }
        PullSelector::Branch(branch) => repository
            .pointer("/pullRequests/nodes")
            .and_then(Value::as_array)
            .and_then(|nodes| {
                nodes
                    .iter()
                    .find(|p| p["isCrossRepository"] == false && p["headRefName"].as_str() == Some(branch))
            }),
    };
    let Some(mut pr) = found.cloned() else {
        return Ok(PullRead::Missing);
    };
    flatten(&mut pr);
    let view = pr.to_string();
    if view.len() > 2 * 1024 * 1024 {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "The pull request is too large to sync",
        ));
    }
    Ok(PullRead::Found { login, view })
}

pub(super) fn flatten(pr: &mut Value) {
    let checks = pr
        .pointer("/commits/nodes/0/commit/statusCheckRollup/contexts/nodes")
        .cloned()
        .unwrap_or(Value::Null);
    pr["statusCheckRollup"] = checks;
    pr["commits"] = Value::Null;
    if let Some(nodes) = pr
        .pointer_mut("/reviewRequests/nodes")
        .and_then(Value::as_array_mut)
    {
        pr["reviewRequests"] = Value::Array(
            nodes
                .iter_mut()
                .filter_map(|node| node.get_mut("requestedReviewer").map(Value::take))
                .filter(|v| !v.is_null())
                .collect(),
        );
    }
    for field in ["reviews", "comments"] {
        let nodes = pr[field].get_mut("nodes").map(Value::take).unwrap_or(Value::Null);
        pr[field] = nodes;
    }
    if let Some(fields) = pr.as_object_mut() {
        fields.retain(|name, _| !name.starts_with("signal"));
    }
}
