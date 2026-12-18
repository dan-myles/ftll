//! A conditional request belongs to the feed, not to the first PR that needed it.
//! Keep the changed numbers until every snapshot they could invalidate has expired.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use ftll_protocol::repos::RepoKey;
use serde_json::Value;
use tokio::sync::Mutex as AsyncMutex;

use super::{Error, GitHub, Key, Millis, Receipt, Request, Resource, lock};

const MINUTE: Millis = 60_000;

#[derive(Default)]
pub(super) struct Feeds(Mutex<HashMap<Key, Arc<AsyncMutex<Feed>>>>);

#[derive(Default)]
struct Feed {
    last: Millis,
    earliest: Millis,
    failed: Option<Error>,
    changed: HashMap<(String, u64), Millis>,
    overflow: Millis,
}

impl Feeds {
    fn get(&self, key: Key, now: Millis) -> Arc<AsyncMutex<Feed>> {
        let mut feeds = lock(&self.0);
        if feeds.len() >= 512 {
            feeds.retain(|_, f| {
                Arc::strong_count(f) > 1
                    || f.try_lock()
                        .is_ok_and(|s| s.earliest > now || s.last > now - 30 * MINUTE)
            });
        }
        feeds.entry(key).or_default().clone()
    }
}

fn timestamp(value: &Value) -> Option<Millis> {
    Some(value.as_str()?.parse::<jiff::Timestamp>().ok()?.as_millisecond())
}

fn notification(row: &Value) -> Option<(String, u64)> {
    if row["subject"]["type"] != "PullRequest" {
        return None;
    }
    let repo = row["repository"]["full_name"].as_str()?.to_ascii_lowercase();
    let (_, number) = row["subject"]["url"].as_str()?.rsplit_once("/pulls/")?;
    Some((repo, number.parse().ok()?))
}

fn event(row: &Value) -> Option<u64> {
    let payload = &row["payload"];
    payload["pull_request"]["number"]
        .as_u64()
        .or_else(|| payload["number"].as_u64())
        .or_else(|| payload["issue"]["number"].as_u64())
        .or_else(|| {
            payload["comment"]["pull_request_url"]
                .as_str()?
                .rsplit_once('/')?
                .1
                .parse()
                .ok()
        })
}

impl Feed {
    fn record(&mut self, rows: &[Value], repo: Option<&str>, now: Millis) {
        self.changed.retain(|_, time| *time >= now - 30 * MINUTE);
        // A full page can hide events. Check all due fingerprints once in that case.
        if rows.len() >= 100 {
            self.overflow = now;
        }
        for row in rows {
            let (key, at) = match repo {
                Some(repo) => (event(row).map(|n| (repo.to_owned(), n)), &row["created_at"]),
                None => (notification(row), &row["updated_at"]),
            };
            let Some(key) = key else { continue };
            // GitHub timestamps have second resolution.
            let at = timestamp(at).map_or(now, |t| t + 999).min(now);
            if self.changed.len() >= 4096 {
                self.changed.clear();
                self.overflow = now;
            }
            let seen = self.changed.entry(key).or_default();
            *seen = (*seen).max(at);
        }
    }
}

impl GitHub {
    /// Pending checks are absent from the events feed. Never suppress their reads,
    /// or a change already seen by git. Unknown hosts fall back to a fingerprint.
    pub(super) async fn needs_read(
        &self,
        request: &Request,
        args: &Value,
        last: &Value,
        since: Millis,
        now: Millis,
    ) -> Result<bool, Error> {
        let repository = &last["data"]["repository"];
        let pr = &repository["pullRequest"];
        let (Some(owner), Some(name), Some(number), Some(head), Some(private)) = (
            args["owner"].as_str(),
            args["repo"].as_str(),
            args["number"].as_u64(),
            pr["headRefOid"].as_str(),
            repository["isPrivate"].as_bool(),
        ) else {
            return Ok(true);
        };
        let Some(key) = RepoKey::parse(&format!("github.com/{owner}/{name}")) else {
            return Ok(true);
        };
        let rollup = &pr["signalChecks"]["nodes"][0]["commit"]["statusCheckRollup"];
        if self.heads.moved(&key, number, head, since)
            || matches!(rollup["state"].as_str(), Some("PENDING" | "EXPECTED"))
            || pr["mergeable"] == "UNKNOWN"
            || pr["commits"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"]
                .as_array()
                .is_some_and(|rows| {
                    rows.iter().any(|row| {
                        row["status"].as_str().is_some_and(|s| s != "COMPLETED") || row["state"] == "PENDING"
                    })
                })
        {
            return Ok(true);
        }
        let recent = timestamp(&pr["updatedAt"]).is_none_or(|t| t > now - 30 * MINUTE);
        let interval = if recent { MINUTE } else { 5 * MINUTE } * self.interval_scale();
        // Notifications span private repositories in one authenticated request.
        // A token without notifications permission falls back to repository events.
        let personal = private && request.token.is_some();
        for notifications in [personal, false] {
            let repo = (!notifications).then_some(key.short());
            let path = repo.map_or_else(
                || "/notifications?all=true&per_page=100".to_owned(),
                |r| format!("/repos/{r}/events?per_page=100"),
            );
            let get = Request {
                url: format!("{}{path}", request.url.trim_end_matches("/graphql")),
                resource: Resource::Core,
                payload: None,
                ..request.clone()
            };
            let id = get.cache_key();
            let shared = self.feeds.get(id, now);
            let mut feed = shared.lock().await;
            if feed.last == 0 || (now >= feed.earliest && now >= feed.last.saturating_add(interval)) {
                let mut cached = self.cache.get(get.scope, id, now).await;
                if notifications
                    && let Some(entry) = &mut cached.entry
                    && entry.modified.is_some()
                {
                    entry.etag = None;
                }
                let cold = feed.last == 0;
                let mut receipt = Receipt::default();
                let answer = if let Some(entry) = &cached.entry
                    && entry.at.saturating_add(entry.poll_after) > now
                {
                    feed.last = entry.at;
                    feed.earliest = entry.at.saturating_add(entry.poll_after);
                    super::parse(200, serde_json::from_slice(&entry.body))
                } else {
                    let reply = self.send_record(&get, Some((id, cached)), &mut receipt).await;
                    feed.last = now;
                    feed.earliest = now.saturating_add(receipt.poll_after);
                    reply
                };
                feed.failed = match answer {
                    Ok(rows) if rows.is_array() => {
                        if receipt.status != 304 || cold {
                            feed.record(rows.as_array().unwrap(), repo, now);
                        }
                        None
                    }
                    Ok(_) => Some(Error::Http {
                        status: receipt.status,
                        message: "Invalid GitHub feed".into(),
                    }),
                    Err(error) => Some(error),
                };
            }
            match &feed.failed {
                Some(error @ Error::Limited { .. }) => return Err(error.clone()),
                Some(_) if notifications => continue,
                Some(_) => return Ok(true),
                None => {
                    return Ok(feed.overflow > since
                        || feed
                            .changed
                            .get(&(key.short().to_owned(), number))
                            .is_some_and(|at| *at > since));
                }
            }
        }
        Ok(true)
    }
}
