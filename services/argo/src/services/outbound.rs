//! The HTTP client every integration calls out through.
//!
//! A sandbox builds one client and shares it, so TLS is set up once rather
//! than once per integration: loading root certificates and initializing
//! the crypto provider is most of a cold start's work. Each integration takes
//! a traced view of it with its own timeout, and Sentry's transport uses it
//! untraced. The telemetry exporters run on their own thread and need a
//! blocking client, built once here too.
//!
//! Each traced request gets a client span named after its method, carrying
//! the host, port, and response status, and failing on a transport error or
//! any 4xx or 5xx, as OpenTelemetry's client conventions ask. Spans record no
//! path or query string, which can carry identifiers and codes, and Argo
//! never sends its `traceparent` to the third parties it calls. Every traced
//! call also counts toward its request's tally.

use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use futures::future::BoxFuture;
use http::Extensions;
use reqwest_middleware::{ClientBuilder, ClientWithMiddleware, Next};
use reqwest_tracing::TracingMiddleware;

use crate::services::telemetry::tally;

/// A traced outbound HTTP client.
pub type Client = ClientWithMiddleware;

/// The sandbox's one HTTP client, shared by every integration and by Sentry.
#[derive(Clone)]
pub struct Http(reqwest::Client);

impl Http {
    pub fn new() -> Result<Self> {
        #[expect(
            clippy::disallowed_methods,
            reason = "the one place that builds a reqwest client"
        )]
        let http = reqwest::Client::builder().user_agent("ftll-argo").build()?;
        Ok(Self(http))
    }

    /// A traced client that gives up on a request after `limit`.
    pub fn client(&self, limit: Duration) -> Client {
        ClientBuilder::new(self.0.clone())
            .with(timeout(limit))
            .with(TracingMiddleware::default())
            .with(count)
            .build()
    }

    /// The client without tracing, for an SDK that sends its own traffic.
    pub fn untraced(&self) -> reqwest::Client {
        self.0.clone()
    }
}

/// A blocking client for the telemetry exporters, which export from their own
/// thread. It is built on a scoped thread, joined before returning, because
/// building one inside the async runtime panics.
pub fn exporter(limit: Duration) -> Result<reqwest::blocking::Client> {
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                reqwest::blocking::Client::builder()
                    .user_agent("ftll-argo")
                    .timeout(limit)
                    .build()
            })
            .join()
            .map_err(|_| anyhow!("building the exporters' HTTP client panicked"))?
            .map_err(Into::into)
    })
}

/// Give up on a request after `limit`, unless it set its own timeout.
fn timeout(
    limit: Duration,
) -> impl for<'a> Fn(
    reqwest::Request,
    &'a mut Extensions,
    Next<'a>,
) -> BoxFuture<'a, reqwest_middleware::Result<reqwest::Response>>
+ Send
+ Sync
+ 'static {
    move |mut request, extensions, next| {
        request.timeout_mut().get_or_insert(limit);
        Box::pin(next.run(request, extensions))
    }
}

/// Count the call toward the request that made it.
fn count<'a>(
    request: reqwest::Request,
    extensions: &'a mut Extensions,
    next: Next<'a>,
) -> BoxFuture<'a, reqwest_middleware::Result<reqwest::Response>> {
    Box::pin(async move {
        let started = Instant::now();
        let response = next.run(request, extensions).await;
        tally::call(started.elapsed());
        response
    })
}
