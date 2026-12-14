//! Webhooks: `POST /hooks/<automation>` on the commander's own port, beside the links.
//!
//! A link opens with `FTLL-LINK/1` and no HTTP method starts with an F, so a connection whose
//! first byte is any other ASCII capital is HTTP ([`sniff`]); over TLS too, once it is open. Only
//! this machine and nearby networks (private, shared and link-local addresses) may call (no hosted relay reaches it, and iroh links never
//! come here), and only with the automation's secret, as `Authorization: Bearer <secret>` or
//! `X-FTLL-Secret`. The secret is sealed like every commander secret, compared in constant time,
//! and never logged. An unknown automation and a wrong secret get the same answer.
//!
//! A delivery's `Idempotency-Key` (or `X-GitHub-Delivery`, or `X-Request-Id`) makes a resend
//! fire nothing more; the body, up to [`MAX_HOOK_BODY`], reaches the action as what fired it.

use std::convert::Infallible;
use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use ftll_link::Stream;
use ftll_link::transport::{BoxRead, BoxWrite};
use ftll_protocol::automation::{Action, AutomationId, HOOK_PREFIX, MAX_HOOK_BODY, Trigger};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode, header};
use hyper_util::rt::{TokioIo, TokioTimer};
use rusqlite::OptionalExtension;
use serde_json::json;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf};
use tokio::sync::Semaphore;

use super::{fire, load, sealed_name};
use crate::Commander;

/// How long the first byte, the headers and the body may take.
const OPENING: Duration = Duration::from_secs(10);
/// Webhook requests served at once; more are refused, busy.
static SERVING: Semaphore = Semaphore::const_new(16);

/// Whether `stream` carries an HTTP request rather than a link: its first byte, left in place.
pub async fn sniff(mut stream: Stream) -> io::Result<(bool, Stream)> {
    let mut first = [0u8; 1];
    let read = tokio::time::timeout(OPENING, stream.reader.read(&mut first))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "the dialer sent nothing"))??;
    if read == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let http = first[0].is_ascii_uppercase() && first[0] != ftll_protocol::link::PREAMBLE[0];
    let stream = stream.map(
        |reader| Box::new(io::Cursor::new(first.to_vec()).chain(reader)) as BoxRead,
        |writer| writer,
    );
    Ok((http, stream))
}

/// Whether `ip` is this machine or a nearby network: private, shared (RFC 6598) or link-local.
pub fn nearby(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                // Shared address space, 100.64.0.0/10 (carrier-grade NAT, overlay networks).
                || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return nearby(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback()
                // Unique local and link-local.
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
        }
    }
}

/// A stream's two halves as one, for hyper.
struct Joined {
    reader: BoxRead,
    writer: BoxWrite,
}

impl AsyncRead for Joined {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.reader).poll_read(cx, buf)
    }
}

impl AsyncWrite for Joined {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.writer).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.writer).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.writer).poll_shutdown(cx)
    }
}

/// Serves the one HTTP request on `stream`.
pub async fn serve(commander: Arc<Commander>, stream: Stream, secure: bool) -> io::Result<()> {
    let peer = stream.peer.clone();
    let io = TokioIo::new(Joined {
        reader: stream.reader,
        writer: stream.writer,
    });
    let service = service_fn(move |request| {
        let (commander, peer) = (commander.clone(), peer.clone());
        async move { Ok::<_, Infallible>(answer(&commander, &peer, secure, request).await) }
    });
    http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(OPENING)
        .keep_alive(false)
        .serve_connection(io, service)
        .await
        .map_err(io::Error::other)
}

fn reply(status: StatusCode, body: serde_json::Value) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(body.to_string())));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/json"),
    );
    response
}

fn refused(status: StatusCode, error: &str) -> Response<Full<Bytes>> {
    reply(status, json!({ "error": error }))
}

/// The secret a request carries.
fn secret_of(request: &Request<Incoming>) -> Option<String> {
    let headers = request.headers();
    if let Some(value) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok())
        && let Some(token) = value.strip_prefix("Bearer ")
    {
        return Some(token.trim().to_owned());
    }
    headers
        .get("x-ftll-secret")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().to_owned())
}

/// A delivery's own id, when its sender gives one: a resend under it fires nothing more.
fn delivery_of(request: &Request<Incoming>) -> Option<String> {
    ["idempotency-key", "x-github-delivery", "x-request-id"]
        .iter()
        .find_map(|name| request.headers().get(*name)?.to_str().ok())
        .map(str::trim)
        .filter(|id| !id.is_empty() && id.len() <= 128)
        .map(|id| {
            id.chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || "-_.:".contains(c) {
                        c
                    } else {
                        '_'
                    }
                })
                .collect()
        })
}

fn random_key() -> String {
    let mut bytes = [0u8; 12];
    let _ = getrandom::fill(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn answer(
    commander: &Arc<Commander>,
    peer: &str,
    secure: bool,
    request: Request<Incoming>,
) -> Response<Full<Bytes>> {
    let Ok(_serving) = SERVING.try_acquire() else {
        return refused(StatusCode::SERVICE_UNAVAILABLE, "busy; try again");
    };
    // In process (no address) is this machine.
    let near = peer
        .parse::<std::net::SocketAddr>()
        .map(|addr| nearby(addr.ip()))
        .unwrap_or(peer == "memory");
    if !near {
        return refused(
            StatusCode::FORBIDDEN,
            "webhooks are taken from this machine and nearby networks only",
        );
    }
    // MCP for everything: outside agents' MCP over HTTP shares this port and these rules.
    if request.uri().path() == crate::tools::outside::PATH {
        return crate::tools::outside::http(commander, peer, secure, request).await;
    }
    // Agents' visuals (V1): a page a browser opens, by its link's token.
    if request.uri().path().starts_with(crate::visual::PAGE_PREFIX) {
        return visual_page(commander, &request);
    }
    if let Some(token) = request
        .uri()
        .path()
        .strip_prefix(crate::hub::artifact::share::PREFIX)
    {
        return commander.shares.serve(request.method(), token);
    }
    // Artifacts (H5): an HTML artifact a browser opens, by its signed link.
    if request
        .uri()
        .path()
        .starts_with(crate::hub::artifact::page::PREFIX)
    {
        return crate::hub::artifact::page::serve(commander, request.method(), request.uri().path()).await;
    }
    let Some(id) = request
        .uri()
        .path()
        .strip_prefix(HOOK_PREFIX)
        .filter(|id| {
            !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        .map(|id| AutomationId(id.to_owned()))
    else {
        return refused(StatusCode::NOT_FOUND, "not a webhook");
    };
    if request.method() != Method::POST {
        return refused(StatusCode::METHOD_NOT_ALLOWED, "POST to call a webhook");
    }
    let given = secret_of(&request);
    let delivery = delivery_of(&request);
    let body = match tokio::time::timeout(
        OPENING,
        Limited::new(request.into_body(), MAX_HOOK_BODY).collect(),
    )
    .await
    {
        Ok(Ok(body)) => body.to_bytes(),
        Ok(Err(_)) => return refused(StatusCode::PAYLOAD_TOO_LARGE, "the body is larger than 64 KB"),
        Err(_) => return refused(StatusCode::REQUEST_TIMEOUT, "the body took too long"),
    };
    let unauthorized = || refused(StatusCode::UNAUTHORIZED, "no webhook takes that secret");
    let Some(given) = given.filter(|g| !g.is_empty()) else {
        return unauthorized();
    };
    let wanted = id.clone();
    let held = commander
        .read(move |core| {
            let row = load(core.conn(), &wanted)?;
            let sealed: Option<Vec<u8>> = core
                .conn()
                .query_row(
                    "SELECT secret FROM automations WHERE id = ?1",
                    [wanted.as_str()],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();
            Ok::<_, crate::Error>(row.zip(sealed))
        })
        .await;
    let (row, sealed) = match held {
        Ok(Some((row, sealed))) if row.trigger == Trigger::Webhook => (row, sealed),
        Ok(_) => return unauthorized(),
        Err(error) => {
            tracing::error!(%error, "could not read an automation for its webhook");
            return refused(StatusCode::INTERNAL_SERVER_ERROR, "the commander failed");
        }
    };
    let sealer = match commander.loadouts().sealer().await {
        Ok(sealer) => sealer,
        Err(error) => {
            tracing::error!(%error, "the secrets key, for a webhook");
            return refused(StatusCode::INTERNAL_SERVER_ERROR, "the commander failed");
        }
    };
    let Ok(secret) = sealer.open(&sealed_name(&id), &sealed) else {
        tracing::error!(automation = %id, "a webhook's secret could not be opened");
        return refused(StatusCode::INTERNAL_SERVER_ERROR, "the commander failed");
    };
    if aws_lc_rs::constant_time::verify_slices_are_equal(secret.as_bytes(), given.as_bytes()).is_err() {
        tracing::info!(automation = %id, "a webhook call with the wrong secret was refused");
        return unauthorized();
    }
    if row.paused {
        return refused(StatusCode::CONFLICT, "this automation is paused");
    }
    let text = String::from_utf8_lossy(&body);
    let context = if text.trim().is_empty() {
        "Its webhook was called.".to_owned()
    } else {
        format!("Its webhook was called with: {}", fire::quote(&text))
    };
    // Batches (H10): a batch whose items come with the call reads them now, so a body without
    // them is refused to its caller and the fire carries the items it launches.
    let action = match &row.action {
        Action::LaunchSwarm(batch) if batch.items_from.is_some() => {
            let resolved = batch.with_payload(&text).and_then(|resolved| {
                resolved
                    .launch("check".into(), row.project.clone(), &row.name)
                    .planned()
                    .map(|_| resolved)
            });
            match resolved {
                Ok(resolved) => Action::LaunchSwarm(Box::new(resolved)),
                Err(error) => return refused(StatusCode::UNPROCESSABLE_ENTITY, &error),
            }
        }
        action => action.clone(),
    };
    let key = format!("{id}/hook/{}", delivery.unwrap_or_else(random_key));
    let claimed = key.clone();
    let made = commander
        .with(move |inner| {
            let now = inner.core.now();
            fire::claim_with(
                &mut inner.core,
                &row,
                &claimed,
                "its webhook was called",
                &context,
                &action,
                now,
            )
        })
        .await;
    match made {
        Ok(new) => {
            tracing::info!(automation = %id, new, "a webhook fired");
            let status = if new { StatusCode::ACCEPTED } else { StatusCode::OK };
            reply(status, json!({ "fire": key, "new": new }))
        }
        Err(error) => {
            tracing::error!(%error, "could not claim a webhook's fire");
            refused(StatusCode::INTERNAL_SERVER_ERROR, "the commander failed")
        }
    }
}

// Agents' visuals (V1)
/// `GET /visual/<token>`: the page, read-only, under a policy that runs and loads nothing. An
/// unknown or expired token is a plain 404.
fn visual_page(commander: &Commander, request: &Request<Incoming>) -> Response<Full<Bytes>> {
    if request.method() != Method::GET {
        return refused(StatusCode::METHOD_NOT_ALLOWED, "GET a visual");
    }
    // The page's two faces.
    if let Some(font) = ftll_visual::page::font(request.uri().path()) {
        let mut response = Response::new(Full::new(Bytes::from_static(font)));
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, header::HeaderValue::from_static("font/ttf"));
        headers.insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("max-age=86400"),
        );
        headers.insert(
            header::X_CONTENT_TYPE_OPTIONS,
            header::HeaderValue::from_static("nosniff"),
        );
        return response;
    }
    let Some(page) = crate::visual::serve_page(commander, request.uri().path()) else {
        return refused(StatusCode::NOT_FOUND, "no such visual, or its link expired");
    };
    let mut response = Response::new(Full::new(Bytes::from(page)));
    let headers = response.headers_mut();
    let fixed = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        (header::CONTENT_SECURITY_POLICY, ftll_visual::page::CSP),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-store"),
    ];
    for (name, value) in fixed {
        headers.insert(name, header::HeaderValue::from_static(value));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_machine_and_nearby_networks_are_nearby() {
        for near in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.4",
            "172.20.0.9",
            "100.101.2.3",
            "::1",
            "fd7a:115c:a1e0::1",
            "fe80::1",
        ] {
            assert!(nearby(near.parse().unwrap()), "{near}");
        }
        for far in ["8.8.8.8", "100.128.0.1", "2001:4860::8888"] {
            assert!(!nearby(far.parse().unwrap()), "{far}");
        }
    }
}
