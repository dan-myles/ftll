//! The two loopback sockets around one verified CLIProxy process.

use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::io;
use std::num::NonZeroU16;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use bytes::Bytes;
use ftll_backend::CredentialOp;
use ftll_link::pairing::{is_token, new_token};
use ftll_opencode::watchdog::Launch;
use ftll_protocol::composer::MAX_FRAME_BYTES;
use ftll_protocol::credential::{AccountId, Endpoint, Secret, Value as Credential, Wanted};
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
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::timeout;

use super::aliases::{Relay, Routes};
use super::proxy::{Binary, Running, Supervisor};

type Body = UnsyncBoxBody<Bytes, io::Error>;
const DEADLINE: Duration = Duration::from_secs(3600);

struct Target {
    url: Url,
    endpoint: Endpoint,
    key: Secret,
    relay: Relay,
    revoked: watch::Sender<bool>,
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
            endpoint: endpoint.clone(),
            revoked: watch::channel(false).0,
            relay: Relay {
                account: account.id.clone(),
                version: account.version,
                port,
                token: Secret::new(new_token()),
            },
        })
    }
}

#[derive(Clone)]
struct Live {
    routes: Arc<Routes>,
    targets: BTreeMap<AccountId, Arc<Target>>,
}

struct State {
    running: Arc<Running>,
    live: RwLock<Live>,
    http: Client,
}

/// Owns both listeners and every connection for this launch.
pub struct Gateway {
    supervisor: Supervisor,
    state: Arc<State>,
    published: BTreeSet<String>,
    egress: NonZeroU16,
    ingress: NonZeroU16,
    servers: JoinSet<()>,
}

fn port(listener: &TcpListener) -> io::Result<NonZeroU16> {
    NonZeroU16::new(listener.local_addr()?.port()).ok_or_else(|| io::Error::other("no relay port"))
}

impl Gateway {
    pub async fn start(
        data: PathBuf,
        binary: Binary,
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
            live: RwLock::new(Live {
                routes: Arc::new(running.routes().clone()),
                targets: targets
                    .into_iter()
                    .map(|t| (t.relay.account.clone(), Arc::new(t)))
                    .collect(),
            }),
            running,
            http,
        });
        let mut servers = JoinSet::new();
        servers.spawn(serve(input, state.clone(), Side::Ingress));
        servers.spawn(serve(output, state.clone(), Side::Egress));
        Ok(Self {
            supervisor,
            published: state.running.routes().private().catalog(),
            state,
            egress,
            ingress,
            servers,
        })
    }

    pub(super) fn alive(&mut self) -> bool {
        self.state.running.alive() && self.servers.try_join_next().is_none() && self.servers.len() == 2
    }

    pub fn pid(&self) -> u32 {
        self.state.running.pid()
    }

    pub fn routes(&self) -> Arc<Routes> {
        self.state
            .live
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .routes
            .clone()
    }

    pub(super) fn restrict(
        &mut self,
        accounts: &[Wanted],
        endpoints: &BTreeMap<String, Endpoint>,
    ) -> BTreeSet<String> {
        let mut removed = BTreeSet::new();
        let mut live = self.state.live.write().unwrap_or_else(PoisonError::into_inner);
        live.targets.retain(|id, t| {
            let keep = accounts.iter().any(|a| {
                a.id == *id
                    && a.version == t.relay.version
                    && matches!(a.kind, ftll_protocol::credential::Kind::Endpoint)
                    && endpoints.get(&a.integration) == Some(&t.endpoint)
                    && a.value == Credential::key(t.key.expose())
            });
            if !keep {
                t.revoked.send_replace(true);
                removed.insert(super::aliases::alias(id));
            }
            keep
        });
        let Live { targets, routes } = &mut *live;
        Arc::make_mut(routes).retain(|id| targets.contains_key(id));
        removed
    }

    pub(super) async fn reconcile(
        &mut self,
        accounts: &[(&Wanted, &Endpoint)],
        existing: &BTreeSet<String>,
    ) -> io::Result<()> {
        let mut next = self
            .state
            .live
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if accounts.len() > ftll_protocol::credential::MAX_ACCOUNTS {
            return Err(io::Error::other("too many logins"));
        }
        next.targets
            .retain(|id, _| accounts.iter().any(|(a, _)| a.id == *id));
        Arc::make_mut(&mut next.routes).retain(|id| next.targets.contains_key(id));
        for &(account, endpoint) in accounts {
            if next.targets.contains_key(&account.id) {
                continue;
            }
            let target = Target::new(account, endpoint, self.egress)?;
            let route = Routes::compile([(account, endpoint, target.relay.clone())], existing)
                .map_err(io::Error::other)?;
            Arc::make_mut(&mut next.routes).extend(route);
            next.targets.insert(account.id.clone(), Arc::new(target));
        }
        self.published = self.state.running.reload(&next.routes, &self.published).await?;
        *self.state.live.write().unwrap_or_else(PoisonError::into_inner) = next;
        Ok(())
    }

    pub fn providers(&self) -> BTreeMap<String, Value> {
        self.routes().providers(self.ingress)
    }

    pub fn credential(&self, alias: &str) -> Option<CredentialOp> {
        let routes = self.routes();
        let token = routes.credential(alias)?;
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
        super::LOGIN_GONE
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
        {
            let live = self.live.read().unwrap_or_else(PoisonError::into_inner);
            let valid = match side {
                Side::Ingress => live.routes.accepts(token),
                Side::Egress => live.targets.values().any(|t| t.relay.token.expose() == token),
            };
            if !valid {
                return Err(denied);
            }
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
        let streaming = body["stream"] == true;
        // Subscribe under the same lock that authorizes the body. A rotation
        // between the headers and body must invalidate this request too.
        let (routes, target, mut revoked) = {
            let live = self.live.read().unwrap_or_else(PoisonError::into_inner);
            let target = match side {
                Side::Ingress => {
                    let (id, _) = live.routes.authorize(model, token).ok_or(denied)?;
                    live.targets.get(id)
                }
                Side::Egress => live.targets.values().find(|t| {
                    t.relay.token.expose() == token && t.endpoint.models.iter().any(|m| m.id == model)
                }),
            }
            .ok_or(denied)?;
            (live.routes.clone(), target.clone(), target.revoked.subscribe())
        };
        let send = async {
            match side {
                Side::Ingress => self
                    .running
                    .forward(&routes, token, body)
                    .await
                    .map(|r| (r, routes.proxy_key().clone()))
                    .map_err(|_| failed),
                Side::Egress => self
                    .http
                    .post(target.url.clone())
                    .bearer_auth(target.key.expose())
                    .json(&body)
                    .send()
                    .await
                    .map(|r| (r, target.key.clone()))
                    .map_err(|_| failed),
            }
        };
        let (reply, secret) = tokio::select! {
            biased;
            _ = revoked.wait_for(|v| *v) => return Err(denied),
            result = send => result?,
        };
        let status = reply.status();
        if matches!(side, Side::Egress) && matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
        {
            // Never retry this credential, even on another open connection.
            target.revoked.send_replace(true);
        }
        if !status.is_success() {
            return Err(if status.is_client_error() { status } else { failed });
        }
        let mime = if streaming {
            "text/event-stream"
        } else {
            "application/json"
        };
        // Never release a partial line. An endpoint can echo its Authorization
        // across two HTTP chunks, even in a successful SSE response.
        let chunks = stream::try_unfold(
            (reply, MAX_FRAME_BYTES, bytes::BytesMut::new(), secret, revoked),
            |(mut reply, mut left, mut pending, secret, mut revoked)| async move {
                let error = || io::Error::other("incomplete login response");
                loop {
                    let chunk = tokio::select! {
                        biased;
                        _ = revoked.wait_for(|v| *v) => return Err(error()),
                        chunk = reply.chunk() => chunk.map_err(|_| error())?,
                    };
                    let end = match chunk {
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
                    return Ok(Some((Frame::data(data), (reply, left, pending, secret, revoked))));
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
