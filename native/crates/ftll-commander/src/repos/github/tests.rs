use std::convert::Infallible;
use std::time::UNIX_EPOCH;

use http_body_util::Full;
use hyper::body::Bytes;
use reqwest::header::HeaderMap;
use tokio::sync::mpsc;

use super::*;

pub(super) fn quota(remaining: u64, reset: u64) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("x-ratelimit-resource", "core".parse().unwrap());
    headers.insert("x-ratelimit-limit", "5000".parse().unwrap());
    headers.insert("x-ratelimit-remaining", remaining.into());
    headers.insert("x-ratelimit-reset", reset.into());
    headers
}

#[test]
fn out_of_order_responses_cannot_restore_quota_or_lift_a_newer_pause() {
    use Class::*;
    use Resource::*;

    let mut p = Policy::default();
    let now = 100_000;
    for (left, scale) in [(4999, 1), (2500, 2), (1200, 4)] {
        p.observe(Core, &quota(left, 400), 200, now);
        assert_eq!(p.scale(Core, now), scale);
    }
    assert!(p.admit(Core, Prefetch, now, 0).is_err());
    assert!(p.admit(Core, Sync, now, 0).is_ok());
    p.observe(Core, &quota(500, 400), 304, now);
    p.observe(Core, &quota(5000, 399), 200, now);
    p.observe(Core, &quota(4000, 400), 200, now);
    assert_eq!(p.budget(true, now).remaining, Some(500));
    assert_eq!(
        p.admit(Core, Watch, now, 0),
        Err(Error::Limited { until: 400_000 })
    );
    assert!(p.admit(Core, Interactive, now, 0).is_ok());
    let late = p.admit(Graphql, Action, now, 0).unwrap();
    let mut h = HeaderMap::new();
    let date = httpdate::fmt_http_date(UNIX_EPOCH + Duration::from_secs(160));
    h.insert("retry-after", date.parse().unwrap());
    p.settle(late, 403, &h, b"proxy", None, now).unwrap();
    let wait = Err(Error::Limited { until: 160_000 });
    assert_eq!(p.settle(late, 403, &h, b"Abuse detection", None, now), wait);
    p.settle(late, 200, &h, &[], None, now).unwrap();
    assert!(p.admit(Graphql, Interactive, now, 0).is_err());
    assert!(p.admit(Graphql, Watch, 160_000, 1000).is_err());
    let retry = p.admit(Graphql, Watch, 161_000, 1000).unwrap();
    let error = json!({"errors":[{"type":"RATE_LIMITED"}]});
    assert_eq!(
        p.settle(retry, 200, &HeaderMap::new(), &[], Some(&error), 161_000),
        Err(Error::Limited { until: 221_000 })
    );
    let open = p.admit(Graphql, Interactive, 162_000, 0).unwrap();
    p.settle(open, 200, &h, &[], None, 162_000).unwrap();
    assert_eq!(p.budget(true, 162_000).strikes, 0);
    for _ in 0..250 {
        p.admit(Core, Prefetch, 401_000, 0).unwrap();
    }
    assert!(p.admit(Core, Prefetch, 401_000, 0).is_err());
    p.admit(Core, Watch, 401_000, 0).unwrap();
    p.admit(Core, Prefetch, 401_000 + policy::HOUR, 0).unwrap();
}

#[tokio::test]
async fn disk_reads_expire_and_a_late_writer_cannot_undo_invalidation() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("cache.sqlite");
    let cache = Cache::new(path.clone());
    let entry = |at| Entry {
        at,
        verified: at,
        poll_after: 0,
        etag: None,
        modified: None,
        body: b"{}".to_vec(),
    };
    cache.put([1; 32], [2; 32], 0, entry(10)).await;
    drop(cache);
    let cache = Cache::new(path);
    let before = cache.get([1; 32], [2; 32], 11).await;
    assert!(before.entry.is_some());
    assert!(
        cache
            .get([1; 32], [2; 32], 10 + policy::HOUR)
            .await
            .entry
            .is_none()
    );
    cache.invalidate([1; 32]).await;
    cache.put([1; 32], [2; 32], before.revision, entry(12)).await;
    assert!(cache.get([1; 32], [2; 32], 13).await.entry.is_none());
}

#[tokio::test]
async fn slots_and_conditional_reads_are_shared_but_accounts_and_mutations_are_independent() {
    let root = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (tx, mut arrivals) = mpsc::unbounded_channel();
    let gate = Arc::new(Semaphore::new(0));
    let held = gate.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let tx = tx.clone();
            let held = held.clone();
            tokio::spawn(async move {
                let service = hyper::service::service_fn(move |r: hyper::Request<hyper::body::Incoming>| {
                    let held = held.clone();
                    let tx = tx.clone();
                    async move {
                        let conditional = r.headers().contains_key("if-none-match");
                        tx.send(conditional).unwrap();
                        held.acquire().await.unwrap().forget();
                        let reply = hyper::Response::builder()
                            .header("etag", "\"v1\"")
                            .header("x-ratelimit-limit", "5000")
                            .header("x-ratelimit-remaining", "4999")
                            .header("x-ratelimit-reset", "4102444800")
                            .status(if conditional { 304 } else { 200 })
                            .body(Full::new(if conditional {
                                Bytes::new()
                            } else {
                                Bytes::from_static(br#"{"data":42}"#)
                            }))
                            .unwrap();
                        Ok::<_, Infallible>(reply)
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    let client = || {
        let github = GitHub::persistent(root.path());
        github.point_at(&base, Arc::new(|| Some("account-one".into())));
        github
    };
    let github = client();
    let answers = async {
        let calls = (0..18).map(|i| {
            let github = &github;
            async move { github.get(&format!("/{}", i % 9)).await.unwrap() }
        });
        futures_util::future::join_all(calls).await
    };
    let release = async {
        for _ in 0..8 {
            assert_eq!(arrivals.recv().await, Some(false));
        }
        // Wait for every caller, including those still resolving their token.
        while lock(&github.flights)
            .values()
            .map(Weak::strong_count)
            .sum::<usize>()
            != 18
        {
            tokio::task::yield_now().await;
        }
        assert_eq!(github.sent(), 8);
        gate.add_permits(32);
    };
    tokio::time::timeout(Duration::from_secs(60), async { tokio::join!(answers, release) })
        .await
        .unwrap();
    assert_eq!(github.sent(), 9);
    assert!(!arrivals.try_recv().unwrap());
    github
        .pull(
            Shape::Pull,
            json!({"owner":"org","repo":"app","number":42}),
            Class::Watch,
        )
        .await
        .unwrap();
    assert!(!arrivals.try_recv().unwrap());
    drop(github);

    let github = client();
    assert_eq!(github.get("/0").await.unwrap()["data"], 42);
    assert!(arrivals.try_recv().unwrap());
    let read = || {
        github.pull(
            Shape::Pull,
            json!({"owner":"org","repo":"app","number":42}),
            Class::Watch,
        )
    };
    assert_eq!(read().await.unwrap()["data"], 42);
    assert_eq!(github.sent(), 1);
    github.set_token(Arc::new(|| Some("account-two".into())));
    github.get("/0").await.unwrap();
    assert!(!arrivals.try_recv().unwrap());
    github.set_token(Arc::new(|| Some("account-one".into())));
    let write = || github.graphql("mutation { update }", Value::Null);
    let (a, b) = tokio::join!(write(), write());
    a.unwrap();
    b.unwrap();
    read().await.unwrap();
    assert_eq!(github.sent(), 5);
}

#[derive(Default)]
pub(super) struct Forge {
    pub(super) edit: AtomicU64,
    pub(super) documents: Mutex<Vec<String>>,
    pub(super) feed: Mutex<Option<Value>>,
    pub(super) denied: std::sync::atomic::AtomicBool,
    pub(super) pages: Mutex<Vec<(String, bool)>>,
}

impl Forge {
    pub(super) async fn start(self: &Arc<Self>) -> GitHub {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let fake = self.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let fake = fake.clone();
                tokio::spawn(async move {
                    let service = hyper::service::service_fn(move |r| {
                        let f = fake.clone();
                        async move { Ok::<_, Infallible>(f.reply(r).await) }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        let github = GitHub::new(Arc::new(|| None));
        github.point_at(&base, Arc::new(|| Some("fixture".into())));
        github
    }

    async fn reply(&self, r: hyper::Request<hyper::body::Incoming>) -> hyper::Response<Full<Bytes>> {
        use http_body_util::BodyExt;
        let mut response = hyper::Response::builder()
            .header("x-ratelimit-limit", "5000")
            .header("x-ratelimit-remaining", "4900")
            .header("x-ratelimit-reset", "4102444800");
        let edit = self.edit.load(Ordering::Relaxed);
        let sha = "a".repeat(40);
        let path = r.uri().path();
        let payload = if path.ends_with("/events") || path == "/notifications" {
            let personal = path == "/notifications";
            let conditional = if personal {
                "if-modified-since"
            } else {
                "if-none-match"
            };
            let hit = r.headers().contains_key(conditional);
            lock(&self.pages).push((path.into(), hit));
            response = response
                .header("x-poll-interval", "120")
                .header("etag", r#""feed""#)
                .header("last-modified", "Wed, 16 Dec 2026 01:02:03 GMT");
            if personal && self.denied.load(Ordering::Relaxed) {
                return response
                    .status(403)
                    .body(Full::new(Bytes::from_static(b"{}")))
                    .unwrap();
            }
            match lock(&self.feed).take() {
                Some(rows) => rows,
                None if hit => return response.status(304).body(Full::new(Bytes::new())).unwrap(),
                None => json!([]),
            }
        } else if path == "/graphql" {
            let input: Value =
                serde_json::from_slice(&r.into_body().collect().await.unwrap().to_bytes()).unwrap();
            let query = input["query"].as_str().unwrap();
            assert!(query.contains("rateLimit { cost }"));
            lock(&self.documents).push(query.into());
            let mut data = json!({"viewer":{"login":"sam"},"rateLimit":{"cost":1}});
            let mut errors = Vec::new();
            for (key, number) in input["variables"].as_object().unwrap() {
                if key == "branch" {
                    assert!(!query.contains("ThreadFields"));
                    data["repository"] = json!({"pullRequests":{"nodes":[
                        {"number":12,"headRefName":number,"isCrossRepository":true},
                        {"number":42,"headRefName":"fix","isCrossRepository":false}
                    ]}});
                }
                let Some(alias) = key.strip_prefix("number") else {
                    continue;
                };
                let name = if alias.is_empty() { "repository" } else { alias };
                if number == 13 {
                    errors.push(json!({"path":[name,"pullRequest"], "message":"not found"}));
                    continue;
                }
                let mut pr = json!({
                    "state":"OPEN","isDraft":false,"updatedAt":"2026-12-10","headRefOid":sha,"baseRefOid":"b",
                    "mergeable":"MERGEABLE","mergeStateStatus":"CLEAN","reviewDecision":null,
                    "signalComments":{"totalCount":1,"nodes":[{"updatedAt":edit}]},
                    "signalReviews":{},"signalThreads":{},"signalChecks":{}
                });
                if !query.starts_with("query Fingerprint") {
                    pr["number"] = number.clone();
                    pr["headRefName"] = json!("fix");
                    pr["isCrossRepository"] = json!(false);
                    pr["body"] = json!(format!("version {edit}"));
                }
                data[name] = json!({"pullRequest":pr});
            }
            let mut result = json!({"data":data});
            if !errors.is_empty() {
                result["errors"] = json!(errors);
            }
            result
        } else {
            let path = r.uri().to_string();
            let second = path.ends_with("page=2");
            let etag = if second {
                format!("\"v{edit}\"")
            } else {
                "\"stable\"".into()
            };
            let hit = r
                .headers()
                .get("if-none-match")
                .is_some_and(|v| v == etag.as_str());
            lock(&self.pages).push((path.clone(), hit));
            if hit {
                return response.status(304).body(Full::new(Bytes::new())).unwrap();
            }
            response = response.header("etag", etag);
            if path.contains("/pulls/") {
                json!({"head":{"sha":sha}})
            } else if path.contains("/check-runs") {
                let rows = if second { vec![edit] } else { vec![0; 100] };
                json!({"total_count":101,"check_runs":rows})
            } else {
                json!({"total_count":0,"statuses":[],"workflow_runs":[]})
            }
        };
        response
            .body(Full::new(Bytes::from(payload.to_string())))
            .unwrap()
    }
}
