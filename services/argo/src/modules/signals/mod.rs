//! Signals: the browser's and the native app's traces, logs, and errors,
//! relayed to where Argo sends its own. Owns no table and depends on no
//! module.
//!
//! Neither client can hold the backend's ingest token, and ad blockers drop
//! requests to telemetry vendors and to paths that look like them, so pages
//! post to Argo on their own origin under `/api/v1/signals`, the native app
//! posts to the same paths on its stage's origin, and Argo forwards with its
//! own credentials. OTLP batches are cleaned first (see `otlp`);
//! Sentry envelopes pass through unchanged, but only to this application's
//! Sentry organization. These routes speak OTLP and Sentry's envelope
//! protocol rather than the API's, so they stay out of the OpenAPI document.
//!
//! Anyone can post here. Before real traffic, rate limit these paths at the
//! edge; see docs/DEPLOYMENTS.md.

mod errors;
mod forward;
mod handlers;
mod otlp;
mod routes;

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use bytes::Bytes;
use sentry::types::Dsn;

use crate::error::Error;
use crate::services::outbound::{self, Http};
use crate::services::telemetry::{Destination, Destinations};
use crate::shared::visitor::Visitor;

pub use errors::SignalsFailure;
pub use routes::router;

/// How a batch is encoded.
#[derive(Debug, Clone, Copy)]
pub enum Encoding {
    Json,
    Protobuf,
}

/// Which client sent a batch, which becomes its `service.name`.
#[derive(Debug, Clone, Copy)]
pub enum Client {
    /// One of the application's pages.
    Browser,
    /// The native app, which is no page and sends no page origin.
    Native,
}

impl Client {
    fn service(self) -> &'static str {
        match self {
            Self::Browser => "browser",
            Self::Native => "native",
        }
    }
}

/// The relay, and where it forwards.
#[derive(Clone)]
pub struct Signals(Arc<Inner>);

struct Inner {
    http: outbound::Client,
    traces: Option<Destination>,
    logs: Option<Destination>,
    /// The `deployment.*` resource attributes every relayed record is filed
    /// under: Argo's own environment and stage.
    deployment: Vec<(String, String)>,
    /// Sentry's ingest host for this application's organization, from
    /// Argo's own DSN; envelopes for any other host are refused.
    sentry: Option<String>,
}

impl Signals {
    /// Relay to `destinations`, filing records under `deployment`, and
    /// Sentry envelopes to the organization of `dsn`.
    pub fn new(
        destinations: Destinations,
        deployment: Vec<(String, String)>,
        dsn: Option<&str>,
        http: &Http,
    ) -> Result<Self> {
        let sentry = dsn
            .map(|dsn| {
                dsn.parse::<Dsn>()
                    .map(|dsn| dsn.host().to_owned())
                    .context("SENTRY_DSN is not a Sentry DSN")
            })
            .transpose()?;
        Ok(Self(Arc::new(Inner {
            http: http.client(Duration::from_secs(5)),
            traces: destinations.traces,
            logs: destinations.logs,
            deployment,
            sentry,
        })))
    }

    /// Clean and forward an OTLP trace batch from `visitor`'s `client`.
    pub async fn spans(
        &self,
        client: Client,
        encoding: Encoding,
        body: &[u8],
        visitor: Option<&Visitor>,
    ) -> Result<(), Error<SignalsFailure>> {
        handlers::spans::spans(self, client, encoding, body, visitor).await
    }

    /// Clean and forward an OTLP log batch from `visitor`'s `client`.
    pub async fn records(
        &self,
        client: Client,
        encoding: Encoding,
        body: &[u8],
        visitor: Option<&Visitor>,
    ) -> Result<(), Error<SignalsFailure>> {
        handlers::records::records(self, client, encoding, body, visitor).await
    }

    /// Forward a Sentry envelope to this application's organization.
    pub async fn envelope(&self, body: Bytes) -> Result<(), Error<SignalsFailure>> {
        handlers::envelope::envelope(self, body).await
    }
}

/// What Argo stamps on a batch from `visitor`'s `client`.
fn stamp(signals: &Signals, client: Client, visitor: Option<&Visitor>) -> otlp::Stamp {
    otlp::Stamp {
        service: client.service(),
        deployment: signals.0.deployment.clone(),
        visitor: visitor
            .map(|visitor| {
                let mut ids = vec![
                    ("enduser.pseudo.id", visitor.anonymous.clone()),
                    ("session.id", visitor.session.clone()),
                ];
                ids.extend(
                    visitor
                        .previous
                        .clone()
                        .map(|previous| ("session.previous_id", previous)),
                );
                ids
            })
            .unwrap_or_default(),
    }
}
