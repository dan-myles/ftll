use bytes::Bytes;
use sentry::types::Dsn;
use serde::Deserialize;

use crate::error::Error;
use crate::modules::signals::{Signals, SignalsFailure, forward};
use crate::services::telemetry::Destination;

/// The first line of a Sentry envelope: where the browser meant to send it.
#[derive(Deserialize)]
struct Header {
    dsn: String,
}

/// Forward a Sentry envelope, unchanged, to the project its header names, if
/// that project is in this application's organization.
#[tracing::instrument(name = "signals.envelope", skip_all)]
pub(crate) async fn envelope(signals: &Signals, body: Bytes) -> Result<(), Error<SignalsFailure>> {
    let first = body.split(|byte| *byte == b'\n').next().unwrap_or_default();
    let header: Header = serde_json::from_slice(first).map_err(|_| SignalsFailure::BatchInvalid)?;
    let dsn: Dsn = header
        .dsn
        .parse()
        .map_err(|_| SignalsFailure::BatchInvalid)?;

    let Some(ours) = &signals.0.sentry else {
        return Ok(());
    };
    if dsn.host() != ours {
        return Err(SignalsFailure::BatchInvalid.into());
    }

    let to = Destination {
        url: format!(
            "{}://{}/api/{}/envelope/",
            dsn.scheme(),
            dsn.host(),
            dsn.project_id()
        ),
        headers: Default::default(),
    };
    forward::forward(&signals.0.http, &to, "application/x-sentry-envelope", body).await?;
    Ok(())
}
