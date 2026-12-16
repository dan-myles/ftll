//! When GraphQL is short on points and REST has room, use conditional REST
//! reads. Under normal load a single batched fingerprint is cheaper than four
//! round trips per PR. Autopilot and manual refresh always bypass this shortcut.

use super::{Error, GitHub, Request, Resource, lock};
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Default)]
pub(super) struct Check {
    pub unchanged: bool,
    pub digest: Option<String>,
}

impl GitHub {
    pub(super) fn prefer_rest(&self, request: &Request, now: i64) -> bool {
        let policy = lock(&request.account.policy);
        policy.scale(Resource::Graphql, now) > policy.scale(Resource::Core, now)
    }

    pub(super) async fn revalidate(
        &self,
        request: &Request,
        vars: &Value,
        signal: &Value,
    ) -> Result<Check, Error> {
        match self.check_pages(request, vars, signal).await {
            Err(e @ Error::Limited { .. }) => Err(e),
            // Missing permissions, unsupported endpoints and incomplete pages
            // must never count as a confirmation. Fall back to GraphQL.
            result => Ok(result.unwrap_or_default()),
        }
    }

    async fn check_pages(&self, request: &Request, vars: &Value, signal: &Value) -> Result<Check, Error> {
        let (Some(owner), Some(repo), Some(number), Some(sha)) = (
            vars["owner"].as_str(),
            vars["repo"].as_str(),
            vars["number"].as_u64(),
            signal["headRefOid"].as_str(),
        ) else {
            return Ok(Check::default());
        };
        if sha.len() != 40 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(Check::default());
        }
        let root = format!(
            "{}/repos/{owner}/{repo}",
            request.url.trim_end_matches("/graphql")
        );
        let mut digest = Sha256::new();
        let mut unchanged = true;
        for (i, endpoint) in [
            format!("pulls/{number}"),
            format!("commits/{sha}/check-runs?filter=all"),
            format!("commits/{sha}/status"),
            format!("actions/runs?head_sha={sha}&event=pull_request"),
        ]
        .iter()
        .enumerate()
        {
            for page in 1..=10 {
                let sep = if endpoint.contains('?') { '&' } else { '?' };
                let url = if i == 0 {
                    format!("{root}/{endpoint}")
                } else {
                    format!("{root}/{endpoint}{sep}per_page=100&page={page}")
                };
                let get = Request {
                    url,
                    resource: Resource::Core,
                    payload: None,
                    ..request.clone()
                };
                let key = get.cache_key();
                let cached = self.cache.get(request.scope, key, ftll_store::now()).await;
                let mut receipt = super::Receipt::default();
                let response = self.send_record(&get, Some((key, cached)), &mut receipt).await?;
                unchanged &= receipt.status == 304;
                digest.update(key);
                digest.update(Sha256::digest(response.to_string().as_bytes()));
                if i == 0 {
                    if response.pointer("/head/sha").and_then(Value::as_str) != Some(sha) {
                        return Ok(Check::default());
                    }
                    break;
                }
                let Some(total) = response["total_count"].as_u64().filter(|n| *n <= 1000) else {
                    return Ok(Check::default());
                };
                let field = ["", "check_runs", "statuses", "workflow_runs"][i];
                let expected = total.saturating_sub((page - 1) * 100).min(100);
                if response[field]
                    .as_array()
                    .is_none_or(|rows| rows.len() as u64 != expected)
                {
                    return Ok(Check::default());
                }
                if page * 100 >= total {
                    break;
                }
            }
        }
        Ok(Check {
            unchanged,
            digest: Some(format!("{:x}", digest.finalize())),
        })
    }
}
