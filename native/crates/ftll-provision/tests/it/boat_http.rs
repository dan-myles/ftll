//! `BoatProvider` against a fake Boat on loopback: the requests it sends match Boat's API reference
//! (paths, idempotency and confirm headers, `noEnv`, label filters), the key travels only in the
//! `Authorization` header, and Boat's errors map to what the driver acts on, with any key-shaped
//! text redacted.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};

use ftll_provision::boat::{BoatProvider, KeySource};
use ftll_provision::provider::{
    Exec, INTENT_LABEL, MachineProvider, OWNER_LABEL, ProviderError, Size, Spec, VmState,
};
use ftll_provision::secret::SecretValue;

use crate::{CANARY, COMMANDER};

#[derive(Debug, Clone)]
struct Seen {
    method: String,
    uri: String,
    headers: Vec<(String, String)>,
    body: String,
}

type Responder = Arc<dyn Fn(&Seen) -> (u16, Vec<(&'static str, String)>, Value) + Send + Sync>;

async fn fake_boat(respond: Responder) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let respond = respond.clone();
            let log = log.clone();
            tokio::spawn(async move {
                let service = hyper::service::service_fn(move |request: Request<Incoming>| {
                    let respond = respond.clone();
                    let log = log.clone();
                    async move {
                        let (parts, body) = request.into_parts();
                        let body = body.collect().await.map(|b| b.to_bytes()).unwrap_or_default();
                        let seen = Seen {
                            method: parts.method.to_string(),
                            uri: parts.uri.to_string(),
                            headers: parts
                                .headers
                                .iter()
                                .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_owned()))
                                .collect(),
                            body: String::from_utf8_lossy(&body).into_owned(),
                        };
                        let (status, headers, value) = respond(&seen);
                        log.lock().unwrap().push(seen);
                        let mut response = Response::builder().status(status);
                        for (k, v) in headers {
                            response = response.header(k, v);
                        }
                        Ok::<_, std::convert::Infallible>(
                            response.body(Full::new(Bytes::from(value.to_string()))).unwrap(),
                        )
                    }
                });
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    (format!("http://{addr}/api/v1"), seen)
}

fn sandbox(id: &str, state: &str, owner: &str) -> Value {
    json!({
        "id": id,
        "state": state,
        "type": "default",
        "labels": { OWNER_LABEL: owner, INTENT_LABEL: "i1" },
        "archiveAfter": "2026-12-15T01:00:00.000Z",
        "cost": { "since": "2026-12-15T00:00:00Z", "seconds": 60, "dollars": 0.0006 },
    })
}

fn header<'a>(seen: &'a Seen, name: &str) -> Option<&'a str> {
    seen.headers
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

#[tokio::test]
async fn speaks_boats_api() {
    let respond: Responder = Arc::new(|seen: &Seen| {
        let path = seen.uri.split('?').next().unwrap_or("");
        match (seen.method.as_str(), path) {
            ("GET", "/api/v1/me") => (
                403,
                vec![],
                json!({"ok": false, "code": "api_key_action_forbidden"}),
            ),
            ("GET", "/api/v1/sandboxes")
                if seen.uri.contains("limit=1&") || seen.uri.ends_with("limit=1") =>
            {
                (200, vec![], json!({"ok": true, "sandboxes": []}))
            }
            ("GET", "/api/v1/sandboxes") => (
                200,
                vec![],
                json!({"ok": true, "sandboxes": [
                    sandbox("bx_23456789", "archived", COMMANDER),
                    sandbox("bx_33456789", "ready", "cmdr-other"),
                ], "pageInfo": {"hasMore": false, "nextCursor": null}}),
            ),
            ("POST", "/api/v1/sandboxes") => (
                202,
                vec![],
                json!({"ok": true, "type": "sandbox.created", "sandbox": sandbox("bx_23456789", "provisioning", COMMANDER)}),
            ),
            ("GET", "/api/v1/sandboxes/bx_23456789") => (
                409,
                vec![],
                json!({"ok": false, "code": "sandbox_resuming", "message": format!("your key {CANARY} is busy")}),
            ),
            ("POST", "/api/v1/sandboxes/bx_23456789/stop") => (
                429,
                vec![("retry-after", "7".into())],
                json!({"ok": false, "code": "rate_limited"}),
            ),
            ("POST", "/api/v1/sandboxes/bx_23456789/commands") => (
                200,
                vec![],
                json!({"ok": true, "exitCode": 0, "stdout": "ftll: done\n", "stderr": "", "timedOut": false}),
            ),
            ("DELETE", "/api/v1/sandboxes/bx_23456789") => (202, vec![], json!({"ok": true})),
            ("PATCH", "/api/v1/sandboxes/bx_23456789") => (200, vec![], json!({"ok": true})),
            _ => (404, vec![], json!({"ok": false, "code": "not_found"})),
        }
    });
    let (api, seen) = fake_boat(respond).await;
    let boat = BoatProvider::with_api(&api, KeySource::Candidate(Arc::new(SecretValue::new(CANARY))));

    let info = boat.validate().await.unwrap();
    assert_eq!(info.account, None, "no account.read: the account isn't reported");

    let mut labels = BTreeMap::new();
    labels.insert(OWNER_LABEL.to_owned(), COMMANDER.to_owned());
    labels.insert(INTENT_LABEL.to_owned(), "i1".to_owned());
    let spec = Spec {
        satellite: None,
        size: Size::Default,
        ttl_secs: 3600,
        name: "boat-test".into(),
        labels,
    };
    let vm = boat.create(&spec, "ftll-i1").await.unwrap();
    assert_eq!((vm.id.as_str(), vm.state), ("bx_23456789", VmState::Starting));
    assert_eq!(vm.cost_micro_dollars, Some(600));

    let owned = boat.list_owned(COMMANDER).await.unwrap();
    assert_eq!(
        owned.len(),
        1,
        "another commander's VM is dropped even if Boat lists it"
    );
    assert_eq!(owned[0].state, VmState::Stopped);

    let error = boat.get("bx_23456789").await.unwrap_err();
    assert!(matches!(&error, ProviderError::Conflict { code, .. } if code == "sandbox_resuming"));
    assert!(error.retryable());
    assert!(!error.to_string().contains(CANARY), "{error}");

    let error = boat.stop("bx_23456789").await.unwrap_err();
    assert_eq!(error.retry_after(), Some(Duration::from_secs(7)));

    let outcome = boat
        .exec(
            "bx_23456789",
            Exec {
                command: "bash -s".into(),
                stdin: zeroize::Zeroizing::new("echo hi\n".into()),
                timeout: Duration::from_secs(60),
            },
        )
        .await
        .unwrap();
    assert_eq!((outcome.exit_code, outcome.output.as_str()), (0, "ftll: done\n"));
    boat.extend("bx_23456789", 7200).await.unwrap();
    boat.delete("bx_23456789").await.unwrap();
    assert!(matches!(
        boat.delete("bx_../../me").await,
        Err(ProviderError::NotFound)
    ));

    let seen = seen.lock().unwrap().clone();
    for request in &seen {
        assert_eq!(
            header(request, "authorization"),
            Some(format!("Bearer {CANARY}").as_str())
        );
        assert!(!request.uri.contains(CANARY) && !request.body.contains(CANARY));
        for (name, value) in &request.headers {
            assert!(
                name == "authorization" || !value.contains(CANARY),
                "{name} carries the key"
            );
        }
    }
    let create = seen
        .iter()
        .find(|r| r.method == "POST" && r.uri == "/api/v1/sandboxes")
        .unwrap();
    assert_eq!(header(create, "idempotency-key"), Some("ftll-i1"));
    let body: Value = serde_json::from_str(&create.body).unwrap();
    assert_eq!(body["noEnv"], json!(true));
    assert_eq!(body["type"], json!("default"));
    assert_eq!(body["ttlSeconds"], json!(3600));
    assert_eq!(body["labels"][OWNER_LABEL], json!(COMMANDER));
    let list = seen
        .iter()
        .find(|r| r.method == "GET" && r.uri.contains("label="))
        .unwrap();
    assert!(
        list.uri.contains("label=ftll.commander%3Dcmdr-test"),
        "{}",
        list.uri
    );
    assert!(
        list.uri.contains("archived"),
        "stopped VMs are listed too: {}",
        list.uri
    );
    let exec = seen.iter().find(|r| r.uri.ends_with("/commands")).unwrap();
    let body: Value = serde_json::from_str(&exec.body).unwrap();
    assert_eq!(
        (body["command"].as_str(), body["stdin"].as_str()),
        (Some("bash -s"), Some("echo hi\n"))
    );
    let patch = seen.iter().find(|r| r.method == "PATCH").unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&patch.body).unwrap()["extendOnly"],
        json!(true)
    );
    let delete = seen.iter().find(|r| r.method == "DELETE").unwrap();
    assert_eq!(header(delete, "x-ascii-confirm-delete"), Some("bx_23456789"));
}
