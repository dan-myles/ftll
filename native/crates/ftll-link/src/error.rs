use std::sync::Arc;

use ftll_protocol::RpcError;
use ftll_protocol::link::Refusal;

/// Why a link operation failed. Cheap to clone: one close reason fans out to every waiter.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LinkError {
    /// The link is gone. The text says why: a goodbye, an I/O error, a protocol violation.
    #[error("link closed: {0}")]
    Closed(Arc<str>),
    /// The handshake was refused by the other side.
    #[error("{0}")]
    Refused(Refusal),
    /// The request's deadline passed before a reply came.
    #[error("timed out after {0:?}")]
    Timeout(std::time::Duration),
    /// The other side answered the request with an error.
    #[error("{0}")]
    Remote(RpcError),
    /// A frame would exceed the receiver's limit, so it was never sent.
    #[error("frame of {size} bytes exceeds the {limit}-byte limit")]
    TooLarge { size: usize, limit: u32 },
    /// Too much is already queued for the other side, which isn't keeping up.
    #[error("the link is overloaded: {0}")]
    Overloaded(&'static str),
    /// A payload isn't the JSON its reader expected.
    #[error("bad payload: {0}")]
    Payload(Arc<str>),
    /// A lane was abandoned by either side, or its ticket was refused.
    #[error("lane reset: {0}")]
    LaneReset(Arc<str>),
}

impl LinkError {
    pub fn closed(reason: impl Into<String>) -> Self {
        Self::Closed(reason.into().into())
    }

    pub fn lane_reset(reason: impl Into<String>) -> Self {
        Self::LaneReset(reason.into().into())
    }

    pub(crate) fn payload(error: serde_json::Error) -> Self {
        Self::Payload(error.to_string().into())
    }

    /// True when the link itself is gone, so a new one is needed. False for errors that only
    /// concern one request or lane.
    pub fn is_link_lost(&self) -> bool {
        matches!(self, Self::Closed(_) | Self::Refused(_))
    }
}
