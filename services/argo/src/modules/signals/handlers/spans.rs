use bytes::Bytes;
use opentelemetry_proto::tonic::collector::trace::v1::ExportTraceServiceRequest;
use prost::Message;

use crate::error::Error;
use crate::modules::signals::{Client, Encoding, Signals, SignalsFailure, forward, otlp, stamp};
use crate::shared::visitor::Visitor;

/// Decode a client's trace batch, clean it, and forward it as protobuf.
#[tracing::instrument(name = "signals.spans", skip_all)]
pub(crate) async fn spans(
    signals: &Signals,
    client: Client,
    encoding: Encoding,
    body: &[u8],
    visitor: Option<&Visitor>,
) -> Result<(), Error<SignalsFailure>> {
    let mut batch: ExportTraceServiceRequest = match encoding {
        Encoding::Json => serde_json::from_slice(body).map_err(|_| SignalsFailure::BatchInvalid)?,
        Encoding::Protobuf => Message::decode(body).map_err(|_| SignalsFailure::BatchInvalid)?,
    };

    let Some(to) = &signals.0.traces else {
        return Ok(());
    };
    if !otlp::spans(&mut batch, &stamp(signals, client, visitor)) {
        return Ok(());
    }
    forward::forward(
        &signals.0.http,
        to,
        "application/x-protobuf",
        Bytes::from(batch.encode_to_vec()),
    )
    .await?;
    Ok(())
}
