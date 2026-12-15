//! Lanes: bulk byte streams beside a link's control traffic.
//!
//! One side opens a lane and gets a [`LaneTicket`], which it hands to the other side inside any
//! message (typically the reply to `blob.get` or a terminal open). The other side accepts the
//! ticket once; a second accept, or one after [`TICKET_TTL_MS`], is refused. A lane carries bytes
//! both ways, each direction with its own credit window, so a receiver that stops reading stalls
//! only its own lane. Frame layout is in [`crate::link`].

use serde::{Deserialize, Serialize};

/// Bytes a receiver grants a lane direction when it accepts, and keeps topped up as it reads.
pub const DEFAULT_WINDOW: u32 = 1024 * 1024;

/// The largest data frame a sender writes. Control frames wait behind at most one of these.
pub const DATA_CHUNK: usize = 64 * 1024;

/// The largest blob a machine stores or sends.
pub const MAX_BLOB: u64 = 1 << 30;

/// How long a ticket stays acceptable after it is opened.
pub const TICKET_TTL_MS: u64 = 30_000;

/// Names a lane on one link. The dialer of the link allocates odd ids and the acceptor even ones,
/// so the two sides never collide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LaneId(pub u64);

impl std::fmt::Display for LaneId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "lane {}", self.0)
    }
}

/// What a lane carries. Informational: the link moves bytes the same way for every kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaneKind {
    /// One content-addressed file.
    Blob,
    /// Live output of a command or log.
    Tail,
    /// PTY bytes one way, keystrokes and resizes the other.
    Terminal,
    // Build hosts and device mirrors (F1)
    /// A leased device's screen, as Simlock frames it, one way; input messages
    /// ([`crate::fleet::Input`]) the other.
    Screen,
    // Baku (B1)
    /// A thread's 3D scene: its takes and frames one way ([`crate::scene::Down`]), the viewer's
    /// size and orbit the other ([`crate::scene::Up`]).
    Stage,
}

/// Where the ticket's lane runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaneRoute {
    /// On the link the ticket arrived on, relayed by the commander when the far end is a
    /// satellite. The only route today; a direct app-to-satellite route can be added beside it.
    #[default]
    Link,
}

/// The right to accept one lane, once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneTicket {
    pub lane: LaneId,
    pub kind: LaneKind,
    /// Total bytes the opener will send, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default)]
    pub route: LaneRoute,
}

/// A blob's SHA-256, lowercase hex. Events reference blobs by this and never inline them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct BlobId(String);

impl BlobId {
    /// Accepts exactly 64 lowercase hex digits.
    pub fn parse(hex: &str) -> Option<Self> {
        let valid = hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        valid.then(|| Self(hex.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for BlobId {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value).ok_or_else(|| format!("not a sha-256 hex digest: {value:?}"))
    }
}

impl From<BlobId> for String {
    fn from(value: BlobId) -> Self {
        value.0
    }
}

impl std::fmt::Display for BlobId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tickets_default_to_the_link_route() {
        let ticket: LaneTicket = serde_json::from_str(r#"{"lane":3,"kind":"blob"}"#).unwrap();
        assert_eq!(
            ticket,
            LaneTicket {
                lane: LaneId(3),
                kind: LaneKind::Blob,
                size: None,
                route: LaneRoute::Link,
            }
        );
        assert_eq!(
            serde_json::to_string(&ticket).unwrap(),
            r#"{"lane":3,"kind":"blob","route":"link"}"#
        );
    }

    #[test]
    fn blob_ids_are_lowercase_sha256_hex() {
        let good = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert!(BlobId::parse(good).is_some());
        assert!(BlobId::parse(&good.to_uppercase()).is_none());
        assert!(BlobId::parse(&good[1..]).is_none());
        assert!(BlobId::parse("../../etc/passwd").is_none());
        assert!(serde_json::from_str::<BlobId>("\"abc\"").is_err());
        let parsed: BlobId = serde_json::from_str(&format!("\"{good}\"")).unwrap();
        assert_eq!(parsed.as_str(), good);
    }
}
