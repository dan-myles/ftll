//! Collapse compatible PR reads into one document. A caller can drop out at any
//! point. The remaining callers own the window and can still drive the request.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{OnceCell, watch};
use tokio::time::{Instant, timeout_at};

use super::{Answer, Class, Error, GitHub, Key, Request, lock};

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum Shape {
    Head,
    Pull,
    Inspect,
    Fingerprint,
    Autopilot,
}

impl Shape {
    fn limit(self, class: Class) -> (usize, Duration) {
        match (self, class) {
            (Self::Head, Class::Interactive) => (50, Duration::from_millis(50)),
            (Self::Head, _) => (25, Duration::from_millis(500)),
            _ => (25, Duration::from_millis(10)),
        }
    }

    fn selection(self) -> &'static str {
        match self {
            Self::Pull => "isPrivate pullRequest(number:$number) { ...ThreadFields ...WatchFields }",
            Self::Inspect => {
                "isPrivate pullRequest(number:$number) { ...ThreadFields ...WatchFields additions deletions changedFiles }"
            }
            Self::Head => {
                "pullRequests(states:OPEN,headRefName:$branch,first:5) { nodes { number headRefName isCrossRepository } }"
            }
            Self::Fingerprint => "pullRequest(number:$number) { ...WatchFields }",
            Self::Autopilot => {
                "isPrivate defaultBranchRef { name } pullRequest(number:$number) { ...AutopilotFields ...WatchFields }"
            }
        }
    }
}

const THREAD: &str = r#"
fragment ThreadFields on PullRequest {
  number url title state closedAt isDraft headRefName baseRefName headRefOid reviewDecision
  author { login } body isCrossRepository
  commits(last:1) { nodes { commit { statusCheckRollup { contexts(first:100) { nodes {
    ... on CheckRun { name status conclusion detailsUrl startedAt completedAt }
    ... on StatusContext { context state targetUrl }
  } } } } } }
  reviewRequests(first:8) { nodes { requestedReviewer {
    ... on User { login }
    ... on Team { slug }
  } } }
  reviews(last:50) { nodes { id author { login } body state submittedAt } }
  comments(last:50) { nodes { id author { login } body createdAt url } }
}"#;

const AUTOPILOT: &str = r#"fragment AutopilotFields on PullRequest {
      id number state isDraft isCrossRepository headRefName headRefOid baseRefName baseRefOid
      mergeable mergeStateStatus reviewDecision author { login } viewerCanMergeAsAdmin
      headRef { branchProtectionRule { id } }
      baseRef { branchProtectionRule { requiresApprovingReviews requiresStatusChecks requiredStatusChecks { context app { slug } } } }
      files(first:100) { pageInfo { hasNextPage } nodes { path deletions } }
      commits(last:1) { nodes { commit { oid statusCheckRollup {
        state contexts(first:100) { pageInfo { hasNextPage } nodes {
          ... on CheckRun { id name status conclusion summary checkSuite { app { slug } } }
          ... on StatusContext { context state }
        } }
      } } } }
      reviewThreads(first:50) { pageInfo { hasNextPage } nodes {
        id isResolved path comments(last:10) { pageInfo { hasPreviousPage } nodes {
          id body author { login } createdAt
        } }
      } }
      reviews(last:50) { pageInfo { hasPreviousPage } nodes { id state body author { login } } }
      comments(last:50) { pageInfo { hasPreviousPage } nodes { id body author { login } createdAt } }
}"#;

// These aliases are also present in a complete read. The first observation
// establishes its own baseline, without spending a second request.
const WATCH: &str = r#"
fragment WatchFields on PullRequest {
  state isDraft updatedAt headRefOid baseRefOid mergeable mergeStateStatus reviewDecision
  signalComments: comments(first:1, orderBy:{field:UPDATED_AT,direction:DESC}) {
    totalCount nodes { id updatedAt }
  }
  signalReviews: reviews(last:100) { totalCount nodes { id state lastEditedAt } }
  signalThreads: reviewThreads { totalCount }
  signalChecks: commits(last:1) { nodes { commit { statusCheckRollup {
    state contexts {
      checkRunCountsByState { state count }
      statusContextCountsByState { state count }
    }
  } } } }
}"#;

fn signal(value: &Value) -> Option<Value> {
    let pr = value.pointer("/data/repository/pullRequest")?;
    let mut fields = json!({});
    for key in [
        "state",
        "isDraft",
        "updatedAt",
        "headRefOid",
        "baseRefOid",
        "mergeable",
        "mergeStateStatus",
        "reviewDecision",
        "signalComments",
        "signalReviews",
        "signalThreads",
        "signalChecks",
    ] {
        fields[key] = pr.get(key)?.clone();
    }
    Some(fields)
}

type Group = (Key, u64, Class, Shape);

#[derive(Default)]
pub(super) struct Batches(Mutex<HashMap<Group, Weak<Window>>>);

struct Window {
    deadline: Instant,
    variables: Mutex<Vec<Value>>,
    full: watch::Sender<bool>,
    response: OnceCell<Answer>,
}

impl Batches {
    fn join(&self, group: Group, variables: Value) -> (Arc<Window>, usize) {
        let (_, _, class, shape) = group;
        let (limit, wait) = shape.limit(class);
        let mut open = lock(&self.0);
        open.retain(|_, w| w.strong_count() > 0);
        let now = Instant::now();
        let window = open
            .get(&group)
            .and_then(Weak::upgrade)
            .filter(|w| w.deadline > now)
            .unwrap_or_else(|| {
                let window = Arc::new(Window {
                    deadline: now + wait,
                    variables: Mutex::default(),
                    full: watch::channel(false).0,
                    response: OnceCell::new(),
                });
                open.insert(group, Arc::downgrade(&window));
                window
            });
        let index = {
            let mut items = lock(&window.variables);
            let index = items.iter().position(|v| *v == variables).unwrap_or_else(|| {
                items.push(variables);
                items.len() - 1
            });
            if items.len() == limit {
                open.remove(&group);
                window.full.send_replace(true);
            }
            index
        };
        (window, index)
    }
}

fn document(shape: Shape, items: &[Value]) -> Value {
    let (fields, signal) = match shape {
        Shape::Head => ("", ""),
        Shape::Inspect | Shape::Pull => (THREAD, WATCH),
        Shape::Fingerprint => ("", WATCH),
        Shape::Autopilot => (AUTOPILOT, WATCH),
    };
    let mut defs = vec![];
    let mut selections = String::new();
    let mut variables = json!({});
    let selector = if shape == Shape::Head {
        ("branch", "String")
    } else {
        ("number", "Int")
    };
    let viewer = if matches!(shape, Shape::Fingerprint | Shape::Head) {
        ""
    } else {
        "viewer { login }"
    };
    for (index, item) in items.iter().enumerate() {
        let suffix = if items.len() > 1 {
            format!("_{index}_")
        } else {
            String::new()
        };
        if !suffix.is_empty() {
            selections.push_str(&format!("{suffix}: "));
        }
        let mut field = format!(
            "repository(owner:$owner,name:$repo) {{ {} }}\n",
            shape.selection()
        );
        for (name, ty) in [("owner", "String"), ("repo", "String"), selector] {
            let alias = format!("{name}{suffix}");
            defs.push(format!("${alias}:{ty}!"));
            field = field.replace(&format!("${name}"), &format!("${alias}"));
            variables[alias] = item[name].clone();
        }
        selections.push_str(&field);
    }
    let cost = if cfg!(test) { "rateLimit { cost }" } else { "" };
    let query = format!(
        "query {shape:?}({}) {{ {viewer} {selections} {cost} }}\n{fields}{signal}",
        defs.join(",")
    );
    json!({"query":query,"variables":variables})
}

fn slice(response: &Value, index: usize, count: usize) -> Result<Value, Error> {
    if count == 1 {
        return Ok(response.clone());
    }
    let alias = format!("_{index}_");
    let mut out = json!({"data":{"viewer":response["data"]["viewer"]}});
    if let Some(errors) = response["errors"].as_array() {
        let relevant: Vec<_> = errors
            .iter()
            .filter(|e| {
                e.pointer("/path/0")
                    .and_then(Value::as_str)
                    .is_none_or(|key| key == alias || !(0..count).any(|n| key == format!("_{n}_")))
            })
            .collect();
        if !relevant.is_empty() {
            out["errors"] = json!(relevant);
            return Ok(out);
        }
    }
    out["data"]["repository"] = response["data"].get(&alias).cloned().ok_or_else(|| Error::Http {
        status: 200,
        message: "GitHub omitted a repository from a batched query".into(),
    })?;
    Ok(out)
}

impl Batches {
    // A deadline can pass while a joiner holds the map. Unlink under the same
    // lock before freezing the document, even if the first caller is cancelled.
    fn seal(&self, group: Group, window: &Arc<Window>) {
        let mut open = lock(&self.0);
        if open
            .get(&group)
            .is_some_and(|w| w.ptr_eq(&Arc::downgrade(window)))
        {
            open.remove(&group);
        }
    }
}

impl GitHub {
    async fn batch(&self, request: &Request, generation: u64, shape: Shape, variables: Value) -> Answer {
        let group = (request.scope, generation, request.class, shape);
        let (window, index) = self.batches.join(group, variables);
        let mut closed = window.full.subscribe();
        let _ = timeout_at(window.deadline, closed.wait_for(|ready| *ready)).await;
        let result = window
            .response
            .get_or_init(|| async {
                self.batches.seal(group, &window);
                let payload = document(shape, &lock(&window.variables));
                let batch = Request {
                    payload: Some(payload),
                    ..request.clone()
                };
                self.send(&batch, None).await
            })
            .await
            .clone()?;
        slice(&result, index, lock(&window.variables).len()).map(Arc::new)
    }

    pub(crate) async fn pull(&self, shape: Shape, variables: Value, class: Class) -> Answer {
        let request = self.request(class, "/graphql", Some(Value::Null)).await;
        if class == Class::Action {
            let payload = document(shape, &[variables]);
            return self
                .send(
                    &Request {
                        payload: Some(payload),
                        ..request
                    },
                    None,
                )
                .await;
        }
        let result = self
            .cached_pull(&request, shape, variables.clone(), ftll_store::now(), false)
            .await?;
        if shape != Shape::Head || result.get("errors").is_some() {
            return Ok(result);
        }
        // A branch search can match PRs from forks. Fetch details only for
        // the matching local branch and recheck its identity after that read.
        let Some(number) = result
            .pointer("/data/repository/pullRequests/nodes")
            .and_then(Value::as_array)
            .and_then(|rows| {
                rows.iter()
                    .find(|pr| pr["headRefName"] == variables["branch"] && pr["isCrossRepository"] == false)
            })
            .and_then(|pr| pr["number"].as_u64())
        else {
            return Ok(Arc::new(
                json!({"data":{"repository":{"pullRequests":{"nodes":[]}}}}),
            ));
        };
        let args = json!({"owner":variables["owner"],"repo":variables["repo"],"number":number});
        let detail = if class == Class::Interactive {
            Shape::Inspect
        } else {
            Shape::Pull
        };
        let item = self
            .cached_pull(&request, detail, args, ftll_store::now(), false)
            .await?;
        if item.get("errors").is_some() {
            return Ok(item);
        }
        let pr = &item["data"]["repository"]["pullRequest"];
        let nodes = if pr["state"] == "OPEN"
            && pr["number"] == number
            && pr["headRefName"] == variables["branch"]
            && pr["isCrossRepository"] == false
        {
            vec![pr]
        } else {
            vec![]
        };
        Ok(Arc::new(
            json!({"data":{"viewer":item["data"]["viewer"],"repository":{"pullRequests":{"nodes":nodes}}}}),
        ))
    }

    /// A branch event or a user's decision must bypass the timer, including a
    /// sweep running concurrently. Immutable compare results can still be reused.
    pub(crate) async fn wake_pull(&self, variables: Value) -> Answer {
        let request = self.request(Class::Watch, "/graphql", Some(Value::Null)).await;
        self.cached_pull(&request, Shape::Autopilot, variables, ftll_store::now(), true)
            .await
    }

    async fn cached_pull(
        &self,
        request: &Request,
        shape: Shape,
        variables: Value,
        now: i64,
        wake: bool,
    ) -> Answer {
        use sha2::{Digest, Sha256};
        use std::sync::atomic::Ordering;
        let scope = request.scope;
        let interactive = request.class == Class::Interactive;
        let slot = if shape == Shape::Inspect {
            Shape::Pull
        } else {
            shape
        };
        let key: Key = Sha256::new()
            .chain_update(scope)
            .chain_update(format!("pull-v1/{slot:?}/{variables}"))
            .finalize()
            .into();
        let generation = request.account.revision.load(Ordering::Acquire);
        let flight = if wake {
            Arc::new(OnceCell::new())
        } else {
            self.flight(key, generation, request.class)
        };
        flight
            .get_or_init(|| async {
                let cached = self.cache.get(scope, key, now).await;
                let mut validators = None;
                if !interactive
                    && !wake
                    && let Some(entry) = &cached.entry
                    && let Ok(last) = serde_json::from_slice::<Value>(&entry.body)
                {
                    let age = now - entry.at;
                    let checked = entry.at.max(entry.verified.min(now));
                    let missing = (shape == Shape::Pull
                        && last
                            .pointer("/data/repository/pullRequest")
                            .is_some_and(Value::is_null))
                        || (shape == Shape::Head
                            && last
                                .pointer("/data/repository/pullRequests/nodes")
                                .and_then(Value::as_array)
                                .is_some_and(Vec::is_empty));
                    let ttl = if missing { 900_000 } else { 60_000 };
                    if age < 30 * 60_000 && now - checked < ttl * self.interval_scale() {
                        return Ok(Arc::new(last));
                    }
                    if matches!(shape, Shape::Pull | Shape::Autopilot)
                        && age < 30 * 60_000
                        && let Some(previous) = signal(&last)
                    {
                        if !self.needs_read(request, &variables, &last, checked, now).await? {
                            return Ok(Arc::new(last));
                        }
                        if shape == Shape::Pull && self.prefer_rest(request, now) {
                            let check = self.revalidate(request, &variables, &previous).await?;
                            if age < 5 * 60_000
                                && check.unchanged
                                && check.digest.is_some()
                                && entry.etag == check.digest
                            {
                                return Ok(Arc::new(last));
                            }
                            validators = check.digest;
                        }
                        if validators.is_none() {
                            let fingerprint = self
                                .batch(request, generation, Shape::Fingerprint, variables.clone())
                                .await?;
                            if fingerprint.get("errors").is_none()
                                && signal(&fingerprint).as_ref() == Some(&previous)
                            {
                                self.cache.verified(scope, key, entry.at, now).await;
                                return Ok(Arc::new(last));
                            }
                        }
                    }
                }
                let value = self.batch(request, generation, shape, variables).await?;
                if value.get("errors").is_none()
                    && let Ok(body) = serde_json::to_vec(value.as_ref())
                {
                    let entry = super::Entry {
                        at: now,
                        verified: now,
                        poll_after: 0,
                        etag: validators,
                        modified: None,
                        body,
                    };
                    self.cache.put(scope, key, cached.revision, entry).await;
                }
                Ok(value)
            })
            .await
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repos::github::tests::{Forge, quota};
    use std::sync::atomic::Ordering;

    fn variables(number: u64) -> Value {
        json!({"owner":"org","repo":"app","number":number})
    }

    #[tokio::test]
    async fn one_alias_error_leaves_the_rest_intact_and_an_action_never_joins() {
        let fake = Arc::new(Forge::default());
        let github = fake.start().await;
        let request = github.request(Class::Watch, "/graphql", Some(Value::Null)).await;

        tokio::time::pause();
        let reads = (1..=25).map(|i| github.batch(&request, 0, Shape::Pull, variables(i)));
        let mut full = Box::pin(futures_util::future::join_all(reads));
        assert!(futures_util::poll!(&mut full).is_pending());
        tokio::time::resume();
        let (results, fresh) = tokio::join!(full, github.pull(Shape::Autopilot, variables(1), Class::Action));
        assert_eq!(fresh.unwrap()["data"]["repository"]["pullRequest"]["number"], 1);
        for (i, result) in results.into_iter().enumerate() {
            let result = result.unwrap();
            if i == 12 {
                assert_eq!(result["errors"][0]["message"], "not found");
            } else {
                assert!(result.get("errors").is_none());
                assert_eq!(result["data"]["repository"]["pullRequest"]["number"], i + 1);
            }
        }
        assert_eq!(github.sent(), 2);
        assert_eq!(github.cost.load(Ordering::Relaxed), 2);
        {
            let docs = lock(&fake.documents);
            let batch = docs.iter().find(|q| q.starts_with("query Pull")).unwrap();
            assert!(batch.contains("_24_: repository(owner:$owner_24_,name:$repo_24_)"));
            assert!(!batch.contains("changedFiles"));
        }
        let head = |branch: &str| {
            github.pull(
                Shape::Head,
                json!({"owner":"org", "repo":"app", "branch":branch}),
                Class::Interactive,
            )
        };
        let found = head("fix").await.unwrap();
        assert_eq!(
            found["data"]["repository"]["pullRequests"]["nodes"][0]["number"],
            42
        );
        assert!(
            head("missing").await.unwrap()["data"]["repository"]["pullRequests"]["nodes"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(github.sent(), 5, "no full read for an unmatched branch");
        assert!(lock(&fake.documents)[3].contains("changedFiles"));
        let global = json!({"errors":[{"message":"query failed"}]});
        assert_eq!(slice(&global, 2, 3).unwrap()["errors"], global["errors"]);

        let groups = Batches::default();
        let group = (request.scope, 1, Class::Watch, Shape::Pull);
        let (a, _) = groups.join(group, variables(1));
        for g in [
            ([0; 32], 1, Class::Watch, Shape::Pull),
            (request.scope, 2, Class::Watch, Shape::Pull),
            (request.scope, 1, Class::Interactive, Shape::Pull),
        ] {
            let (b, _) = groups.join(g, variables(1));
            assert!(!Arc::ptr_eq(&a, &b));
        }
        groups.seal(group, &a);
        assert!(!Arc::ptr_eq(&a, &groups.join(group, variables(2)).0));
    }

    #[tokio::test]
    async fn an_edit_refreshes_detail_and_every_etag_page_must_agree() {
        let fake = Arc::new(Forge::default());
        let github = fake.start().await;
        let request = github.request(Class::Watch, "/graphql", Some(Value::Null)).await;
        let now = ftll_store::now();
        let read = |minute: i64| {
            github.cached_pull(
                &request,
                Shape::Pull,
                variables(42),
                now + minute * 60_000i64,
                false,
            )
        };
        let first = read(0).await.unwrap();
        assert_eq!(read(1).await.unwrap(), first);
        assert_eq!(github.sent(), 2);
        assert!(lock(&fake.documents)[1].starts_with("query Fingerprint"));
        assert!(!lock(&fake.documents)[1].contains(" body"));
        fake.edit.store(1, Ordering::Relaxed);
        let edited = read(2).await.unwrap();
        assert_eq!(edited["data"]["repository"]["pullRequest"]["body"], "version 1");
        assert_eq!(github.sent(), 4);
        assert_eq!(read(32).await.unwrap(), edited);
        assert_eq!(github.sent(), 5, "forced detail at 30 minutes");
        let mut headers = quota(2000, 4102444800);
        headers.insert("x-ratelimit-resource", "graphql".parse().unwrap());
        lock(&request.account.policy).observe(super::super::Resource::Graphql, &headers, 200, now);
        read(34).await.unwrap();
        assert_eq!(lock(&fake.pages).len(), 5);
        assert_eq!(read(36).await.unwrap(), edited);
        assert!(lock(&fake.pages)[5..].iter().all(|(_, hit)| *hit));
        assert_eq!(lock(&fake.documents).len(), 6, "all 304s skipped GraphQL");
        fake.edit.store(2, Ordering::Relaxed);
        let newer = read(37).await.unwrap();
        assert_eq!(newer["data"]["repository"]["pullRequest"]["body"], "version 2");
        assert_eq!(lock(&fake.documents).len(), 7, "page two changed");
        assert_eq!(read(42).await.unwrap(), newer);
        assert_eq!(
            lock(&fake.documents).len(),
            8,
            "conditional reuse expires in five minutes"
        );
    }
}
