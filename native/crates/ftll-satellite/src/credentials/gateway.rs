//! The two loopback sockets around one verified CLIProxy process.

use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::io;
use std::num::NonZeroU16;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use ftll_backend::CredentialOp;
use ftll_link::pairing::{is_token, new_token};
use ftll_opencode::watchdog::Launch;
use ftll_protocol::composer::MAX_FRAME_BYTES;
use ftll_protocol::credential::{Endpoint, Secret, Value as Credential, Wanted};
use futures_util::stream;
use http_body_util::{BodyExt, Full, Limited, StreamBody, combinators::UnsyncBoxBody};
use hyper::body::{Frame, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode, header};
use hyper_util::rt::{TokioIo, TokioTimer};
use reqwest::{Client, Url};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::task::JoinSet;
use tokio::time::timeout;

use super::aliases::{Relay, Routes};
use super::proxy::{Running, Supervisor};

type Body = UnsyncBoxBody<Bytes, io::Error>;
const DEADLINE: Duration = Duration::from_secs(3600);

struct Target {
    url: Url,
    models: BTreeSet<String>,
    key: Secret,
    relay: Relay,
}

impl Target {
    fn new(account: &Wanted, endpoint: &Endpoint, port: NonZeroU16) -> io::Result<Self> {
        let invalid = || io::Error::other("invalid login endpoint or key");
        let base = endpoint.base_url.trim_end_matches('/');
        let url = Url::parse(&format!("{base}/chat/completions")).map_err(|_| invalid())?;
        if !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || base.contains('\\')
            || !(url.scheme() == "https"
                || (url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))))
        {
            return Err(invalid());
        }
        #[derive(serde::Deserialize)]
        struct Key {
            key: Secret,
        }
        let Key { key } = serde_json::from_str(account.value.expose()).map_err(|_| invalid())?;
        if !key.expose().bytes().all(|b| b.is_ascii_graphic()) {
            return Err(invalid());
        }
        Ok(Self {
            url,
            key,
            models: endpoint.models.iter().map(|m| m.id.clone()).collect(),
            relay: Relay {
                account: account.id.clone(),
                version: account.version,
                port,
                token: Secret::new(new_token()),
            },
        })
    }
}

struct State {
    running: Arc<Running>,
    targets: Vec<Target>,
    http: Client,
}

/// Owns both listeners and every connection for this launch.
pub struct Gateway {
    supervisor: Supervisor,
    running: Arc<Running>,
    ingress: NonZeroU16,
    servers: JoinSet<()>,
}

fn port(listener: &TcpListener) -> io::Result<NonZeroU16> {
    NonZeroU16::new(listener.local_addr()?.port()).ok_or_else(|| io::Error::other("no relay port"))
}

impl Gateway {
    pub async fn start(
        data: PathBuf,
        binary: PathBuf,
        watchdog: Launch,
        accounts: &[(&Wanted, &Endpoint)],
        existing: &BTreeSet<String>,
    ) -> io::Result<Self> {
        let input = TcpListener::bind("127.0.0.1:0").await?;
        let output = TcpListener::bind("127.0.0.1:0").await?;
        let ingress = port(&input)?;
        let egress = port(&output)?;
        let targets = accounts
            .iter()
            .map(|(a, e)| Target::new(a, e, egress))
            .collect::<io::Result<Vec<_>>>()?;
        let routes = Routes::compile(
            accounts
                .iter()
                .zip(&targets)
                .map(|(&(a, e), t)| (a, e, t.relay.clone())),
            existing,
        )
        .map_err(io::Error::other)?;
        let http = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(120))
            .timeout(DEADLINE)
            .build()
            .map_err(io::Error::other)?;
        let supervisor = Supervisor::new(data, binary, watchdog, routes);
        let running = supervisor.running().await?;
        let state = Arc::new(State {
            running: running.clone(),
            targets,
            http,
        });
        let mut servers = JoinSet::new();
        servers.spawn(serve(input, state.clone(), Side::Ingress));
        servers.spawn(serve(output, state, Side::Egress));
        Ok(Self {
            supervisor,
            running,
            ingress,
            servers,
        })
    }

    pub fn running(&self) -> &Running {
        &self.running
    }

    pub fn providers(&self) -> BTreeMap<String, Value> {
        self.running.routes().providers(self.ingress)
    }

    pub fn credential(&self, alias: &str) -> Option<CredentialOp> {
        let token = self.running.routes().credential(alias)?;
        Some(CredentialOp::Create {
            id: format!("{alias}-{}", uuid::Uuid::new_v4()),
            integration: alias.to_owned(),
            label: "Thread login".into(),
            value: Credential::key(token.expose()),
            activate: true,
        })
    }

    pub async fn stop(mut self) -> io::Result<()> {
        self.servers.shutdown().await;
        self.supervisor.stop().await
    }
}

#[derive(Clone, Copy)]
enum Side {
    Ingress,
    Egress,
}

async fn serve(listener: TcpListener, state: Arc<State>, side: Side) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = state.running.stopped() => return,
            _ = connections.join_next(), if !connections.is_empty() => (),
            socket = listener.accept(), if connections.len() < 32 => {
                let Ok((socket,_)) = socket else { return };
                let state = state.clone();
                connections.spawn(async move {
                    let service = service_fn(move |request| {
                        let state = state.clone();
                        async move {
                            let response = state.forward(side,request).await.unwrap_or_else(rejected);
                            Ok::<_,Infallible>(response)
                        }
                    });
                    let connection = http1::Builder::new().timer(TokioTimer::new())
                        .header_read_timeout(Duration::from_secs(10)).keep_alive(false)
                        .serve_connection(TokioIo::new(socket),service);
                    let _ = timeout(DEADLINE,connection).await;
                });
            }
        }
    }
}

fn rejected(status: StatusCode) -> Response<Body> {
    let message = if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        "This thread's login is unavailable. Check Accounts and retry."
    } else {
        "The login proxy could not complete this request."
    };
    let body = json!({"error":{"message":message}}).to_string();
    let mut reply = Response::new(
        Full::new(Bytes::from(body))
            .map_err(|never| match never {})
            .boxed_unsync(),
    );
    *reply.status_mut() = status;
    reply.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/json"),
    );
    reply
}

impl State {
    async fn forward(&self, side: Side, request: Request<Incoming>) -> Result<Response<Body>, StatusCode> {
        let denied = StatusCode::UNAUTHORIZED;
        let failed = StatusCode::BAD_GATEWAY;
        let (parts, body) = request.into_parts();
        if parts.method != Method::POST || parts.uri != "/v1/chat/completions" {
            return Err(StatusCode::NOT_FOUND);
        }
        let mut headers = parts.headers.get_all(header::AUTHORIZATION).iter();
        let token = headers
            .next()
            .and_then(|h| h.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .filter(|t| is_token(t) && headers.next().is_none())
            .ok_or(denied)?;
        match side {
            Side::Ingress if !self.running.routes().accepts(token) => return Err(denied),
            Side::Egress if !self.targets.iter().any(|t| t.relay.token.expose() == token) => {
                return Err(denied);
            }
            _ => (),
        }
        let bytes = timeout(
            Duration::from_secs(30),
            Limited::new(body, MAX_FRAME_BYTES).collect(),
        )
        .await
        .map_err(|_| StatusCode::REQUEST_TIMEOUT)?
        .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?
        .to_bytes();
        let body: Value = serde_json::from_slice(&bytes).map_err(|_| StatusCode::BAD_REQUEST)?;
        let model = body["model"].as_str().ok_or(denied)?;
        let (reply, secret) = match side {
            Side::Ingress => {
                self.running.routes().authorize(model, token).ok_or(denied)?;
                (
                    self.running.complete(token, &body).await.map_err(|_| failed)?,
                    self.running.routes().proxy_key().clone(),
                )
            }
            Side::Egress => {
                let target = self
                    .targets
                    .iter()
                    .find(|t| t.relay.token.expose() == token && t.models.contains(model))
                    .ok_or(denied)?;
                let response = self
                    .http
                    .post(target.url.clone())
                    .bearer_auth(target.key.expose())
                    .json(&body)
                    .send()
                    .await
                    .map_err(|_| failed)?;
                (response, target.key.clone())
            }
        };
        let status = reply.status();
        if !status.is_success() {
            return Err(if status.is_client_error() { status } else { failed });
        }
        let mime = if body["stream"] == true {
            "text/event-stream"
        } else {
            "application/json"
        };
        // Never release a partial line. An endpoint can echo its Authorization
        // across two HTTP chunks, even in a successful SSE response.
        let chunks = stream::try_unfold(
            (reply, MAX_FRAME_BYTES, bytes::BytesMut::new(), secret),
            |(mut reply, mut left, mut pending, secret)| async move {
                let error = || io::Error::other("incomplete login response");
                loop {
                    let end = match reply.chunk().await.map_err(|_| error())? {
                        Some(bytes) => {
                            left = left.checked_sub(bytes.len()).ok_or_else(error)?;
                            let before = pending.len();
                            pending.extend_from_slice(&bytes);
                            let Some(end) = bytes.iter().rposition(|&b| b == b'\n') else {
                                continue;
                            };
                            before + end + 1
                        }
                        None if pending.is_empty() => return Ok::<_, io::Error>(None),
                        None => pending.len(),
                    };
                    let data = pending.split_to(end).freeze();
                    if std::str::from_utf8(&data)
                        .map_err(|_| error())?
                        .contains(secret.expose())
                    {
                        return Err(error());
                    }
                    return Ok(Some((Frame::data(data), (reply, left, pending, secret))));
                }
            },
        );
        let mut response = Response::new(StreamBody::new(chunks).boxed_unsync());
        response
            .headers_mut()
            .insert(header::CONTENT_TYPE, header::HeaderValue::from_static(mime));
        Ok(response)
    }
}
