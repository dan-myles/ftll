//! F1: the device mirror's decode half. Simlock streams a phone's screen as frames (a 4-byte
//! big-endian length, a tag byte, a payload); [`FrameSplitter`] cuts a byte stream into
//! [`Frame`]s and [`Decoder`] turns them into straight RGBA [`Picture`]s the app can draw.
//!
//! h264 decodes with VideoToolbox on macOS and with OpenH264 elsewhere (or on macOS with the
//! `openh264` feature, so its path is tested there too). Simlock's mjpeg fallback answers
//! [`Error::Unsupported`] until it gets a decoder (zune-jpeg; docs/FLEET.md §5.2).
//! This crate is a codec, not machine access: it reads no files and starts no processes.

#![deny(unsafe_op_in_unsafe_fn)]

mod annexb;
mod avcc;
mod decoder;
mod frame;
#[cfg(any(not(target_os = "macos"), feature = "openh264"))]
mod oh264;
#[cfg(all(target_os = "macos", not(feature = "openh264")))]
#[allow(
    unsafe_code,
    reason = "VideoToolbox's FFI, the workspace's one unsafe module (AGENTS.md)"
)]
mod vt;

#[cfg(any(not(target_os = "macos"), feature = "openh264"))]
use oh264 as backend;
#[cfg(all(target_os = "macos", not(feature = "openh264")))]
use vt as backend;

pub use annexb::simlock_frames_from_annexb;
pub use decoder::{Decoder, Picture};
pub use frame::{Codec, Ended, Frame, FrameSplitter, Meta, Tag, encode_frame};

/// How many decode sessions (VideoToolbox or OpenH264) are open in this process now: each [`Decoder`] holds at
/// most one, and gives it back when it is dropped. Tests check watches leave none behind.
pub fn live_sessions() -> usize {
    backend::live()
}

/// Where a session's pictures go: back to the caller as RGBA (`None`), or into a surface that
/// draws them. Without the `surface` feature there is no surface to name.
#[cfg(feature = "surface")]
pub(crate) type Target<'a> = Option<&'a rune::NativeSurface>;
#[cfg(not(feature = "surface"))]
pub(crate) type Target<'a> = Option<&'a std::convert::Infallible>;

/// The largest frame Simlock sends: its length field (tag and payload) at most this many bytes.
pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;
/// The widest or tallest picture this crate decodes, in pixels.
pub const MAX_DIMENSION: u32 = 16384;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("frame of {len} bytes is over the {MAX_FRAME_BYTES}-byte limit")]
    Oversize { len: usize },
    #[error("frame with an empty length field (no tag)")]
    EmptyFrame,
    #[error("stream must start with a meta frame, got tag {tag:#04x}")]
    NoMetaFirst { tag: u8 },
    #[error("bad meta frame: {0}")]
    BadMeta(String),
    #[error("picture size {width}x{height} is zero or over {MAX_DIMENSION}")]
    BadSize { width: u32, height: u32 },
    #[error("bad h264 decoder configuration: {0}")]
    BadDescription(&'static str),
    #[error("bad h264 access unit: {0}")]
    BadAccessUnit(&'static str),
    #[error("a picture arrived before the stream's {0}")]
    Missing(&'static str),
    #[error("not supported here: {0}")]
    Unsupported(&'static str),
    #[error("decoder failed: {what} (status {status})")]
    Platform { what: &'static str, status: i32 },
    #[error("stream ended: {0}")]
    Ended(String),
}

impl Error {
    /// Whether the stream goes on after this: a bad picture is skipped and decoding picks up at
    /// the next keyframe. The rest end the stream.
    pub fn recoverable(&self) -> bool {
        matches!(
            self,
            Error::BadAccessUnit(_) | Error::Platform { .. } | Error::Missing(_) | Error::BadDescription(_)
        )
    }
}
