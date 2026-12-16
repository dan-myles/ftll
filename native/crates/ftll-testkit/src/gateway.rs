//! OpenCode saves each account in its database. Give a disposable fleet a local token
//! and keep the hosted model's credential in this test process alone.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use ftll_protocol::credential::Secret;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode, header};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;

const LIMIT: usize = 8 * 1024 * 1024;
const WAIT: Duration = Duration::from_secs(120);

struct Gateway<F> {
    client: reqwest::Client,
    base: String,
    key: Secret,
    authorization: String,
    check: F,
}

/// The base URL and disposable key of a loopback endpoint for one test runtime.
/// Check each model request before forwarding it to the configured gateway.
pub async fn start(
    base: String,
    key: Secret,
    check: impl Fn(&[u8]) + Send + Sync + 'static,
) -> (String, Secret) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let token = ftll_link::pairing::new_token();
    let gateway = Arc::new(Gateway {
        client: reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(WAIT)
            .build()
            .unwrap(),
        base,
        key,
        authorization: format!("Bearer {token}"),
        check,
    });
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let gateway = gateway.clone();
            tokio::spawn(async move {
                let service = service_fn(move |request| gateway.clone().forward(request));
                let conn = http1::Builder::new()
                    .keep_alive(false)
                    .serve_connection(TokioIo::new(socket), service);
                let _ = tokio::time::timeout(WAIT, conn).await;
            });
        }
    });
    (format!("http://{addr}/v1"), Secret::new(token))
}

impl<F: Fn(&[u8])> Gateway<F> {
    async fn forward(self: Arc<Self>, request: Request<Incoming>) -> io::Result<Response<Full<Bytes>>> {
        let denied = || {
            Response::builder()
                .status(StatusCode::FORBIDDEN)
                .body(Full::default())
                .unwrap()
        };
        let path = match (request.method(), request.uri().path()) {
            (&Method::POST, "/v1/chat/completions") => "/chat/completions",
            (&Method::GET, "/v1/models") => "/models",
            _ => return Ok(denied()),
        };
        if request
            .headers()
            .get(header::AUTHORIZATION)
            .is_none_or(|h| h != self.authorization.as_str())
        {
            return Ok(denied());
        }
        let (parts, body) = request.into_parts();
        let bytes = Limited::new(body, LIMIT)
            .collect()
            .await
            .map_err(io::Error::other)?
            .to_bytes();
        (self.check)(&bytes);
        let mut reply = self
            .client
            .request(parts.method, format!("{}{path}", self.base))
            .bearer_auth(self.key.expose())
            .header(header::CONTENT_TYPE, "application/json")
            .body(bytes)
            .send()
            .await
            .map_err(io::Error::other)?;
        let mut response = Response::builder().status(reply.status());
        if let Some(mime) = reply.headers().get(header::CONTENT_TYPE) {
            response = response.header(header::CONTENT_TYPE, mime);
        }
        let mut data = Vec::new();
        while let Some(chunk) = reply.chunk().await.map_err(io::Error::other)? {
            if data.len() + chunk.len() > LIMIT {
                return Err(io::Error::other("gateway reply too large"));
            }
            data.extend_from_slice(&chunk);
        }
        if String::from_utf8_lossy(&data).contains(self.key.expose()) {
            return Err(io::Error::other("gateway echoed its credential"));
        }
        Ok(response.body(Full::new(Bytes::from(data))).unwrap())
    }
}
