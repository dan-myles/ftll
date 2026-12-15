//! A stand-in for a single-host Simlock 0.11.0 daemon on loopback (F1): the `/v1` routes FTLL
//! uses, with Simlock's own JSON shapes (`ftll-satellite/simlock/openapi-0.11.0.json`), its
//! bearer token, its `leaseId` rules (taken while held, refused for a day once ended) and a lease
//! request that is granted on the first poll after it is made, as a booting device is. `exec`
//! answers with Simlock's event stream: the command line it was given on stdout, then exit 0.
//!
//! Tests read what it holds ([`Simlock::held`]) and how often it was asked to lease
//! ([`Simlock::created`]), so a crash between FTLL's steps shows as a leak or a double lease.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::TcpListener;

pub const TOKEN: &str = "slk_test";

#[derive(Default)]
struct State {
    /// Lease requests by request id: the body asked, and whether it was polled yet.
    requests: HashMap<String, (Value, bool)>,
    leases: HashMap<String, Value>,
    ended: HashSet<String>,
    created: usize,
    next: u64,
    renewed: usize,
    /// Input messages its input socket took, each Simlock's tag byte and JSON.
    inputs: Vec<Vec<u8>>,
    /// Screen streams it served.
    streams: usize,
    /// Screen streams open now.
    open: usize,
}

/// A leased device's screen: the recorded fixture as Simlock frames it (3 s, 10 fps, 360 × 780),
/// then the ENDED frame a lease's end sends.
pub fn screen() -> Vec<u8> {
    let mut bytes = ftll_video::simlock_frames_from_annexb(
        include_bytes!("../../ftll-video/tests/fixtures/screen.h264"),
        360,
        780,
        10,
    );
    bytes.extend(ftll_video::encode_frame(
        ftll_video::Tag::ENDED,
        br#"{"reason":"explicit"}"#,
    ));
    bytes
}

pub struct Simlock {
    pub url: String,
    state: Arc<Mutex<State>>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for Simlock {
    fn drop(&mut self) {
        self.server.abort();
    }
}

fn iso(ms: u64) -> String {
    let secs = ms / 1000;
    // Days since the epoch to a civil date (Howard Hinnant's algorithm), enough for a stand-in.
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60,
        ms % 1000
    )
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn reply(status: StatusCode, body: Value) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(body.to_string())))
        .unwrap()
}

fn error(status: StatusCode, code: &str, message: &str) -> Response<Full<Bytes>> {
    reply(status, json!({ "error": { "code": code, "message": message } }))
}

fn grant(state: &mut State, body: &Value) -> Value {
    let id = body["leaseId"].as_str().unwrap().to_owned();
    let platform = body["platform"].as_str().unwrap_or("ios");
    let model = body["device"]
        .as_str()
        .unwrap_or(if platform == "ios" { "iPhone 16" } else { "Pixel 9" });
    let os = body["os"]
        .as_str()
        .unwrap_or(if platform == "ios" { "18.4" } else { "35" });
    let now = now_ms();
    let ttl = body["ttlMs"].as_u64().unwrap_or(900_000);
    let lease = json!({
        "id": id,
        "createdAt": iso(now),
        "expiresAt": iso(now + ttl),
        "dataPlane": null,
        "device": model,
        "deviceId": format!("dev-{id}"),
        "os": os,
        "platform": platform,
        "ttlMs": ttl,
        "udid": format!("UDID-{id}"),
        "label": body["label"],
    });
    state.leases.insert(id, lease.clone());
    lease
}

impl Simlock {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        let server = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                let state = shared.clone();
                tokio::spawn(async move {
                    // An input socket: Simlock's `/v1/leases/{id}/input` upgrade.
                    let mut head = [0u8; 2048];
                    let seen = stream.peek(&mut head).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&head[..seen]).to_ascii_lowercase();
                    // A screen stream: frames, then held open until the viewer goes, as a live
                    // device's is.
                    if head.starts_with("get /v1/leases/") && head.contains("/stream ") {
                        stream_screen(&state, stream, &head).await;
                        return;
                    }
                    if head.contains("/input") && head.contains("upgrade: websocket") {
                        use futures_util::StreamExt;
                        let Ok((_, mut socket)) = tokio_websockets::ServerBuilder::new().accept(stream).await
                        else {
                            return;
                        };
                        while let Some(Ok(message)) = socket.next().await {
                            if message.is_binary() {
                                let bytes: Vec<u8> = message.into_payload().to_vec();
                                state.lock().unwrap().inputs.push(bytes);
                            }
                        }
                        return;
                    }
                    let service = service_fn(move |r: hyper::Request<Incoming>| {
                        let state = state.clone();
                        async move { Ok::<_, std::convert::Infallible>(serve(&state, r).await) }
                    });
                    let _ = http1::Builder::new()
                        .keep_alive(false)
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        Self { url, state, server }
    }

    /// The ids of the leases it holds now, sorted.
    pub fn held(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.state.lock().unwrap().leases.keys().cloned().collect();
        ids.sort();
        ids
    }

    /// How many lease requests it took.
    pub fn created(&self) -> usize {
        self.state.lock().unwrap().created
    }

    /// How many renewals it took.
    pub fn renewed(&self) -> usize {
        self.state.lock().unwrap().renewed
    }

    /// The input messages its input socket took.
    pub fn inputs(&self) -> Vec<Vec<u8>> {
        self.state.lock().unwrap().inputs.clone()
    }

    /// How many screen streams are open now.
    pub fn open_streams(&self) -> usize {
        self.state.lock().unwrap().open
    }

    /// How many screen streams it served.
    pub fn streams(&self) -> usize {
        self.state.lock().unwrap().streams
    }

    /// Ends `lease` on Simlock's side, as its TTL or a lost device would.
    pub fn expire(&self, lease: &str) {
        let mut state = self.state.lock().unwrap();
        if state.leases.remove(lease).is_some() {
            state.ended.insert(lease.to_owned());
        }
    }
}

async fn stream_screen(state: &Mutex<State>, mut stream: tokio::net::TcpStream, head: &str) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let id = head
        .trim_start_matches("get /v1/leases/")
        .split('/')
        .next()
        .unwrap_or_default()
        .to_owned();
    let mut request = [0u8; 4096];
    let _ = stream.read(&mut request).await;
    let known = {
        let mut state = state.lock().unwrap();
        // Lowercased: lease ids FTLL makes keep their case, so look each up the same way.
        let found = state.leases.keys().any(|l| l.to_ascii_lowercase() == id);
        if found {
            state.streams += 1;
            state.open += 1;
        }
        found
    };
    if !known || !head.contains(&format!("authorization: bearer {}", TOKEN.to_ascii_lowercase())) {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
            .await;
        return;
    }
    let head = "HTTP/1.1 200 OK\r\ncontent-type: application/vnd.simlock.stream+h264\r\nsimlock-stream-codec: h264\r\nsimlock-stream-width: 360\r\nsimlock-stream-height: 780\r\nsimlock-stream-fps: 10\r\nconnection: close\r\n\r\n";
    let screen = screen();
    let frames = &screen[..screen.len() - 5 - br#"{"reason":"explicit"}"#.len()];
    if stream.write_all(head.as_bytes()).await.is_ok() && stream.write_all(frames).await.is_ok() {
        // Held open until the viewer closes it.
        let mut rest = [0u8; 256];
        while matches!(stream.read(&mut rest).await, Ok(n) if n > 0) {}
    }
    state.lock().unwrap().open -= 1;
}

async fn serve(state: &Mutex<State>, r: hyper::Request<Incoming>) -> Response<Full<Bytes>> {
    if r.headers().get("authorization").and_then(|v| v.to_str().ok()) != Some(&format!("Bearer {TOKEN}")) {
        return error(StatusCode::UNAUTHORIZED, "UNAUTHORIZED", "a token is required");
    }
    let method = r.method().clone();
    let path = r.uri().path().to_owned();
    let body = r
        .into_body()
        .collect()
        .await
        .map(|b| b.to_bytes())
        .unwrap_or_default();
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let mut state = state.lock().unwrap();
    match (method.as_str(), parts.as_slice()) {
        ("GET", ["v1", "healthz"]) => reply(StatusCode::OK, json!({ "ok": true })),
        ("GET", ["v1", "catalog"]) => reply(
            StatusCode::OK,
            json!({ "platforms": [
                { "platform": "ios", "models": ["iPhone 16", "iPhone 16 Pro"], "runtimes": ["18.4"], "defaultRuntime": "18.4" },
                { "platform": "android", "models": ["Pixel 9"], "runtimes": ["35"], "defaultRuntime": "35" },
            ]}),
        ),
        ("POST", ["v1", "lease-requests"]) => {
            let Some(id) = body["leaseId"].as_str().map(str::to_owned) else {
                return error(StatusCode::BAD_REQUEST, "BAD_REQUEST", "leaseId is required here");
            };
            if state.leases.contains_key(&id) {
                return error(
                    StatusCode::CONFLICT,
                    "LEASE_ID_TAKEN",
                    "an active lease holds that id",
                );
            }
            if state.ended.contains(&id) {
                return error(
                    StatusCode::CONFLICT,
                    "LEASE_ENDED",
                    "that lease ended in the last 24 hours",
                );
            }
            state.created += 1;
            state.next += 1;
            let request = format!("req-{}", state.next);
            state.requests.insert(request.clone(), (body, false));
            reply(
                StatusCode::CREATED,
                json!({ "request": { "id": request, "createdAt": iso(now_ms()), "state": "booting", "etaSeconds": 1 } }),
            )
        }
        ("GET", ["v1", "lease-requests", id]) => {
            let Some((asked, polled)) = state.requests.get(*id).cloned() else {
                return error(StatusCode::NOT_FOUND, "UNKNOWN_LEASE_REQUEST", "no such request");
            };
            if !polled {
                state.requests.insert((*id).to_owned(), (asked.clone(), true));
            }
            let lease_id = asked["leaseId"].as_str().unwrap().to_owned();
            let lease = match state.leases.get(&lease_id) {
                Some(lease) => lease.clone(),
                None => grant(&mut state, &asked),
            };
            reply(
                StatusCode::OK,
                json!({ "request": { "id": id, "createdAt": iso(now_ms()), "state": "granted", "lease": lease } }),
            )
        }
        ("DELETE", ["v1", "lease-requests", id]) => {
            state.requests.remove(*id);
            reply(StatusCode::OK, json!({ "cancelled": true }))
        }
        ("GET", ["v1", "leases"]) => reply(
            StatusCode::OK,
            json!({ "leases": state.leases.values().map(|l| json!({ "id": l["id"], "deviceId": l["deviceId"] })).collect::<Vec<_>>() }),
        ),
        ("GET", ["v1", "leases", id]) => match state.leases.get(*id) {
            Some(lease) => reply(StatusCode::OK, json!({ "lease": lease })),
            None => error(StatusCode::NOT_FOUND, "UNKNOWN_LEASE", "no such lease"),
        },
        ("DELETE", ["v1", "leases", id]) => match state.leases.remove(*id) {
            Some(lease) => {
                state.ended.insert((*id).to_owned());
                reply(
                    StatusCode::ACCEPTED,
                    json!({ "released": true, "device": { "id": lease["deviceId"], "state": "reclaiming" } }),
                )
            }
            None => error(StatusCode::NOT_FOUND, "UNKNOWN_LEASE", "no such lease"),
        },
        ("POST", ["v1", "leases", id, "renew"]) => {
            if !state.leases.contains_key(*id) {
                return error(StatusCode::NOT_FOUND, "UNKNOWN_LEASE", "no such lease");
            }
            state.renewed += 1;
            let expires = iso(now_ms() + body["ttlMs"].as_u64().unwrap_or(900_000));
            reply(
                StatusCode::OK,
                json!({ "leaseId": id, "expiresAt": expires, "notices": [] }),
            )
        }
        ("POST", ["v1", "leases", id, "exec"]) => {
            if !state.leases.contains_key(*id) {
                return error(StatusCode::NOT_FOUND, "UNKNOWN_LEASE", "no such lease");
            }
            let line = std::iter::once(body["tool"].as_str().unwrap_or_default().to_owned())
                .chain(
                    body["args"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|a| a.as_str().map(str::to_owned)),
                )
                .collect::<Vec<_>>()
                .join(" ");
            let events = format!(
                "event: output\ndata: {}\n\nevent: exit\ndata: {}\n\n",
                json!({ "chunk": format!("{line}\n"), "stream": "stdout" }),
                json!({ "exitCode": 0 })
            );
            Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "text/event-stream")
                .body(Full::new(Bytes::from(events)))
                .unwrap()
        }
        _ => error(StatusCode::NOT_FOUND, "NOT_FOUND", "no such route"),
    }
}
