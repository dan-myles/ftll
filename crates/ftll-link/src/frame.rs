//! Frames: encoding and decoding, and reading one from a byte stream. Layout is in
//! [`ftll_protocol::link`].

use ftll_protocol::link::kind;
use tokio::io::{AsyncRead, AsyncReadExt};

/// Bytes before a frame's body: `len: u32` and `kind: u8`.
pub const HEADER: usize = 5;

/// The largest handshake frame either side reads, before frame limits are agreed.
pub const MAX_HANDSHAKE: u32 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    Handshake(Vec<u8>),
    Request {
        id: u64,
        timeout_ms: u32,
        payload: Vec<u8>,
    },
    Reply {
        id: u64,
        payload: Vec<u8>,
    },
    Error {
        id: u64,
        payload: Vec<u8>,
    },
    Notify(Vec<u8>),
    Cancel {
        id: u64,
    },
    Ping(u64),
    Pong(u64),
    Goodbye(String),
    LaneAccept {
        lane: u64,
        window: u32,
    },
    LaneData {
        lane: u64,
        data: Vec<u8>,
    },
    LaneCredit {
        lane: u64,
        bytes: u32,
    },
    LaneEnd {
        lane: u64,
    },
    LaneReset {
        lane: u64,
        reason: String,
    },
    /// An optional kind this side doesn't know; skipped.
    Unknown(u8),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FrameError {
    #[error("frame of {len} bytes exceeds the {limit}-byte limit")]
    TooLarge { len: u32, limit: u32 },
    #[error("empty frame")]
    Empty,
    #[error("unknown frame kind {0:#04x}")]
    UnknownKind(u8),
    #[error("truncated {0} frame")]
    Truncated(&'static str),
    #[error("{0} frame is not UTF-8")]
    NotUtf8(&'static str),
}

impl Frame {
    /// The bytes after the length field: kind plus body.
    pub fn wire_len(&self) -> usize {
        1 + match self {
            Frame::Handshake(p) | Frame::Notify(p) => p.len(),
            Frame::Request { payload, .. } => 12 + payload.len(),
            Frame::Reply { payload, .. } | Frame::Error { payload, .. } => 8 + payload.len(),
            Frame::Cancel { .. } | Frame::Ping(_) | Frame::Pong(_) | Frame::LaneEnd { .. } => 8,
            Frame::Goodbye(reason) => reason.len(),
            Frame::LaneAccept { .. } | Frame::LaneCredit { .. } => 12,
            Frame::LaneData { data, .. } => 8 + data.len(),
            Frame::LaneReset { reason, .. } => 8 + reason.len(),
            Frame::Unknown(_) => 0,
        }
    }

    /// Appends the whole frame, length prefix included.
    pub fn encode(&self, out: &mut Vec<u8>) {
        let len = u32::try_from(self.wire_len()).expect("frame length fits in u32");
        out.reserve(4 + len as usize);
        out.extend_from_slice(&len.to_be_bytes());
        match self {
            Frame::Handshake(p) => {
                out.push(kind::HANDSHAKE);
                out.extend_from_slice(p);
            }
            Frame::Request {
                id,
                timeout_ms,
                payload,
            } => {
                out.push(kind::REQUEST);
                out.extend_from_slice(&id.to_be_bytes());
                out.extend_from_slice(&timeout_ms.to_be_bytes());
                out.extend_from_slice(payload);
            }
            Frame::Reply { id, payload } => {
                out.push(kind::REPLY);
                out.extend_from_slice(&id.to_be_bytes());
                out.extend_from_slice(payload);
            }
            Frame::Error { id, payload } => {
                out.push(kind::ERROR);
                out.extend_from_slice(&id.to_be_bytes());
                out.extend_from_slice(payload);
            }
            Frame::Notify(p) => {
                out.push(kind::NOTIFY);
                out.extend_from_slice(p);
            }
            Frame::Cancel { id } => {
                out.push(kind::CANCEL);
                out.extend_from_slice(&id.to_be_bytes());
            }
            Frame::Ping(nonce) => {
                out.push(kind::PING);
                out.extend_from_slice(&nonce.to_be_bytes());
            }
            Frame::Pong(nonce) => {
                out.push(kind::PONG);
                out.extend_from_slice(&nonce.to_be_bytes());
            }
            Frame::Goodbye(reason) => {
                out.push(kind::GOODBYE);
                out.extend_from_slice(reason.as_bytes());
            }
            Frame::LaneAccept { lane, window } => {
                out.push(kind::LANE_ACCEPT);
                out.extend_from_slice(&lane.to_be_bytes());
                out.extend_from_slice(&window.to_be_bytes());
            }
            Frame::LaneData { lane, data } => {
                out.extend_from_slice(&lane_data_header(*lane, data.len())[4..]);
                out.extend_from_slice(data);
            }
            Frame::LaneCredit { lane, bytes } => {
                out.push(kind::LANE_CREDIT);
                out.extend_from_slice(&lane.to_be_bytes());
                out.extend_from_slice(&bytes.to_be_bytes());
            }
            Frame::LaneEnd { lane } => {
                out.push(kind::LANE_END);
                out.extend_from_slice(&lane.to_be_bytes());
            }
            Frame::LaneReset { lane, reason } => {
                out.push(kind::LANE_RESET);
                out.extend_from_slice(&lane.to_be_bytes());
                out.extend_from_slice(reason.as_bytes());
            }
            Frame::Unknown(k) => out.push(*k),
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + self.wire_len());
        self.encode(&mut out);
        out
    }

    /// Decodes a frame's kind and body (everything after the length field).
    pub fn decode(kind_byte: u8, mut body: Vec<u8>) -> Result<Frame, FrameError> {
        fn u64_at(body: &[u8], at: usize, what: &'static str) -> Result<u64, FrameError> {
            body.get(at..at + 8)
                .map(|b| u64::from_be_bytes(b.try_into().expect("8 bytes")))
                .ok_or(FrameError::Truncated(what))
        }
        fn u32_at(body: &[u8], at: usize, what: &'static str) -> Result<u32, FrameError> {
            body.get(at..at + 4)
                .map(|b| u32::from_be_bytes(b.try_into().expect("4 bytes")))
                .ok_or(FrameError::Truncated(what))
        }
        fn text(body: Vec<u8>, what: &'static str) -> Result<String, FrameError> {
            String::from_utf8(body).map_err(|_| FrameError::NotUtf8(what))
        }
        fn exact(body: &[u8], len: usize, what: &'static str) -> Result<(), FrameError> {
            if body.len() == len {
                Ok(())
            } else {
                Err(FrameError::Truncated(what))
            }
        }
        Ok(match kind_byte {
            kind::HANDSHAKE => Frame::Handshake(body),
            kind::REQUEST => {
                let id = u64_at(&body, 0, "request")?;
                let timeout_ms = u32_at(&body, 8, "request")?;
                body.drain(..12);
                Frame::Request {
                    id,
                    timeout_ms,
                    payload: body,
                }
            }
            kind::REPLY | kind::ERROR => {
                let id = u64_at(&body, 0, "reply")?;
                body.drain(..8);
                if kind_byte == kind::REPLY {
                    Frame::Reply { id, payload: body }
                } else {
                    Frame::Error { id, payload: body }
                }
            }
            kind::NOTIFY => Frame::Notify(body),
            kind::CANCEL => {
                exact(&body, 8, "cancel")?;
                Frame::Cancel {
                    id: u64_at(&body, 0, "cancel")?,
                }
            }
            kind::PING | kind::PONG => {
                exact(&body, 8, "ping")?;
                let nonce = u64_at(&body, 0, "ping")?;
                if kind_byte == kind::PING {
                    Frame::Ping(nonce)
                } else {
                    Frame::Pong(nonce)
                }
            }
            kind::GOODBYE => Frame::Goodbye(text(body, "goodbye")?),
            kind::LANE_ACCEPT => {
                exact(&body, 12, "lane accept")?;
                Frame::LaneAccept {
                    lane: u64_at(&body, 0, "lane accept")?,
                    window: u32_at(&body, 8, "lane accept")?,
                }
            }
            kind::LANE_DATA => {
                let lane = u64_at(&body, 0, "lane data")?;
                body.drain(..8);
                Frame::LaneData { lane, data: body }
            }
            kind::LANE_CREDIT => {
                exact(&body, 12, "lane credit")?;
                Frame::LaneCredit {
                    lane: u64_at(&body, 0, "lane credit")?,
                    bytes: u32_at(&body, 8, "lane credit")?,
                }
            }
            kind::LANE_END => {
                exact(&body, 8, "lane end")?;
                Frame::LaneEnd {
                    lane: u64_at(&body, 0, "lane end")?,
                }
            }
            kind::LANE_RESET => {
                let lane = u64_at(&body, 0, "lane reset")?;
                body.drain(..8);
                Frame::LaneReset {
                    lane,
                    reason: text(body, "lane reset")?,
                }
            }
            k if k >= kind::OPTIONAL => Frame::Unknown(k),
            k => return Err(FrameError::UnknownKind(k)),
        })
    }
}

/// The 13 bytes before a lane data frame's payload, so a sender can write the payload from its
/// own buffer without copying it into a frame.
pub fn lane_data_header(lane: u64, data_len: usize) -> [u8; 13] {
    let len = u32::try_from(9 + data_len).expect("lane chunk fits in u32");
    let mut header = [0u8; 13];
    header[..4].copy_from_slice(&len.to_be_bytes());
    header[4] = kind::LANE_DATA;
    header[5..].copy_from_slice(&lane.to_be_bytes());
    header
}

/// Errors from [`read_frame`]: the stream's, or a frame that breaks the rules.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Frame(#[from] FrameError),
}

/// Reads one frame of at most `limit` bytes (kind and body). `Ok(None)` on a clean end of stream
/// between frames. Not cancel-safe: dropping it mid-frame loses the stream's place.
pub async fn read_frame<R: AsyncRead + Unpin>(
    reader: &mut R,
    limit: u32,
) -> Result<Option<Frame>, ReadError> {
    let mut len = [0u8; 4];
    let mut filled = 0;
    while filled < 4 {
        let n = reader.read(&mut len[filled..]).await?;
        if n == 0 {
            if filled == 0 {
                return Ok(None);
            }
            return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
        }
        filled += n;
    }
    let len = u32::from_be_bytes(len);
    if len == 0 {
        return Err(FrameError::Empty.into());
    }
    if len > limit {
        return Err(FrameError::TooLarge { len, limit }.into());
    }
    let kind_byte = reader.read_u8().await?;
    let mut body = vec![0u8; len as usize - 1];
    reader.read_exact(&mut body).await?;
    Ok(Some(Frame::decode(kind_byte, body)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Chunky, Rng};

    fn every_kind(rng: &mut Rng) -> Vec<Frame> {
        let mut bytes = |max: usize| {
            let len = rng.below(max as u64 + 1) as usize;
            (0..len).map(|_| rng.next_u64() as u8).collect::<Vec<u8>>()
        };
        let a = bytes(3000);
        let b = bytes(3000);
        let c = bytes(3000);
        let d = bytes(3000);
        let e = bytes(70_000);
        vec![
            Frame::Handshake(a),
            Frame::Request {
                id: 7,
                timeout_ms: 30_000,
                payload: b,
            },
            Frame::Reply {
                id: u64::MAX,
                payload: c,
            },
            Frame::Error { id: 0, payload: d },
            Frame::Notify(Vec::new()),
            Frame::Cancel { id: 9 },
            Frame::Ping(1),
            Frame::Pong(2),
            Frame::Goodbye("shutting down: é".into()),
            Frame::LaneAccept {
                lane: 3,
                window: 1 << 20,
            },
            Frame::LaneData { lane: 3, data: e },
            Frame::LaneCredit {
                lane: 3,
                bytes: 65_536,
            },
            Frame::LaneEnd { lane: 3 },
            Frame::LaneReset {
                lane: 4,
                reason: "dropped".into(),
            },
            Frame::Unknown(0x90),
        ]
    }

    #[test]
    fn every_frame_round_trips() {
        let mut rng = Rng::new(1);
        for frame in every_kind(&mut rng) {
            let bytes = frame.to_bytes();
            assert_eq!(bytes.len(), 4 + frame.wire_len());
            let len = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
            assert_eq!(len, bytes.len() - 4);
            assert_eq!(Frame::decode(bytes[4], bytes[5..].to_vec()).unwrap(), frame);
        }
    }

    #[test]
    fn the_lane_header_matches_the_encoder() {
        let frame = Frame::LaneData {
            lane: 42,
            data: vec![1, 2, 3],
        };
        let bytes = frame.to_bytes();
        assert_eq!(&bytes[..13], &lane_data_header(42, 3));
    }

    #[test]
    fn bad_frames_are_rejected() {
        assert_eq!(Frame::decode(0x7f, vec![]), Err(FrameError::UnknownKind(0x7f)));
        assert_eq!(
            Frame::decode(kind::CANCEL, vec![0; 7]),
            Err(FrameError::Truncated("cancel"))
        );
        assert_eq!(
            Frame::decode(kind::CANCEL, vec![0; 9]),
            Err(FrameError::Truncated("cancel"))
        );
        assert_eq!(
            Frame::decode(kind::REQUEST, vec![0; 11]),
            Err(FrameError::Truncated("request"))
        );
        assert_eq!(
            Frame::decode(kind::GOODBYE, vec![0xff, 0xfe]),
            Err(FrameError::NotUtf8("goodbye"))
        );
        assert_eq!(Frame::decode(0x80, vec![1, 2, 3]), Ok(Frame::Unknown(0x80)));
    }

    #[tokio::test]
    async fn oversized_and_empty_frames_fail_before_allocating() {
        let mut huge = Vec::new();
        huge.extend_from_slice(&u32::MAX.to_be_bytes());
        huge.push(kind::NOTIFY);
        let error = read_frame(&mut huge.as_slice(), 1024).await.unwrap_err();
        assert!(matches!(
            error,
            ReadError::Frame(FrameError::TooLarge {
                len: u32::MAX,
                limit: 1024
            })
        ));
        let empty = 0u32.to_be_bytes();
        let error = read_frame(&mut empty.as_slice(), 1024).await.unwrap_err();
        assert!(matches!(error, ReadError::Frame(FrameError::Empty)));
    }

    #[tokio::test]
    async fn a_stream_cut_mid_frame_is_an_error_but_a_clean_end_is_not() {
        let bytes = Frame::Ping(5).to_bytes();
        assert_eq!(read_frame(&mut &bytes[..0], 1024).await.unwrap(), None);
        for cut in 1..bytes.len() {
            let error = read_frame(&mut &bytes[..cut], 1024).await.unwrap_err();
            assert!(matches!(error, ReadError::Io(ref e) if e.kind() == std::io::ErrorKind::UnexpectedEof));
        }
    }

    /// Property: any sequence of frames, written back to back and read through arbitrary partial
    /// reads, comes out as the same sequence.
    #[tokio::test]
    async fn frames_survive_arbitrary_partial_reads() {
        for seed in 0..200 {
            let mut rng = Rng::new(seed);
            let mut frames = every_kind(&mut rng);
            rng.shuffle(&mut frames);
            let mut wire = Vec::new();
            for frame in &frames {
                frame.encode(&mut wire);
            }
            let mut reader = Chunky::new(wire.as_slice(), seed);
            let mut read = Vec::new();
            while let Some(frame) = read_frame(&mut reader, 1 << 20).await.unwrap() {
                read.push(frame);
            }
            assert_eq!(read, frames, "seed {seed}");
        }
    }
}
