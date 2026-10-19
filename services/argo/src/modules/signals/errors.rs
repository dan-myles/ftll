//! Why the relay refused a batch. The browser SDKs only read the status, so
//! these never reach the API contract.

use strum::{IntoStaticStr, VariantArray};

use crate::error::Failure;

/// What a relay endpoint can fail with, besides a defect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, IntoStaticStr, VariantArray)]
#[strum(serialize_all = "snake_case")]
pub enum SignalsFailure {
    /// The request came from another site's page.
    #[error("Send telemetry from the application's own pages.")]
    ForeignOrigin,
    /// The body is larger than a beacon may carry.
    #[error("The batch is too large.")]
    BatchTooLarge,
    /// The body is neither OTLP JSON nor OTLP protobuf.
    #[error("Send OTLP as JSON or protobuf.")]
    MediaTypeUnsupported,
    /// The body does not decode as OTLP, or as a Sentry envelope for this
    /// application.
    #[error("The batch could not be read.")]
    BatchInvalid,
}

impl Failure for SignalsFailure {
    fn status(self) -> http::StatusCode {
        match self {
            Self::ForeignOrigin => http::StatusCode::FORBIDDEN,
            Self::BatchTooLarge => http::StatusCode::PAYLOAD_TOO_LARGE,
            Self::MediaTypeUnsupported => http::StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::BatchInvalid => http::StatusCode::BAD_REQUEST,
        }
    }
}
