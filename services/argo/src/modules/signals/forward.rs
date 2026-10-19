//! Posting a cleaned batch onward.

use anyhow::Result;
use bytes::Bytes;
use http::header::CONTENT_TYPE;

use crate::services::outbound;
use crate::services::telemetry::Destination;

/// Post `body` to `to` as `content_type`. A refusal is logged and dropped:
/// telemetry is best effort, and a retrying browser would only add load.
pub(super) async fn forward(
    http: &outbound::Client,
    to: &Destination,
    content_type: &'static str,
    body: Bytes,
) -> Result<()> {
    let mut request = http
        .post(&to.url)
        .header(CONTENT_TYPE, content_type)
        .body(body);
    for (name, value) in &to.headers {
        request = request.header(name, value);
    }

    let status = request.send().await?.status();
    if !status.is_success() {
        tracing::warn!(
            status = status.as_u16(),
            "The telemetry backend refused a relayed batch"
        );
    }
    Ok(())
}
