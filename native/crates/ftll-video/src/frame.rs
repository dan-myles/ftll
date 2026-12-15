//! Simlock's framing: `u32` big-endian length (payload + 1), a tag byte, the payload.

use serde::{Deserialize, Serialize};

use crate::{Error, MAX_DIMENSION, MAX_FRAME_BYTES};

/// A frame's tag byte. Unknown tags pass through the splitter; the decoder skips them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Tag(pub u8);

impl Tag {
    /// An avcC record (SPS and PPS), before the first picture and after every encoder restart.
    pub const DESCRIPTION: Tag = Tag(0x01);
    /// An access unit that starts a picture sequence (AVCC NAL units), or a whole JPEG for mjpeg.
    pub const KEYFRAME: Tag = Tag(0x02);
    /// An access unit that depends on earlier ones.
    pub const DELTA: Tag = Tag(0x03);
    /// Skipped.
    pub const SEED: Tag = Tag(0x04);
    /// JSON [`Meta`]: always first, and again when the size changes.
    pub const META: Tag = Tag(0x05);
    /// An empty keep-alive: no new picture.
    pub const ALIVE: Tag = Tag(0x06);
    /// JSON [`Ended`]: the last frame.
    pub const ENDED: Tag = Tag(0x07);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub tag: Tag,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    H264,
    Mjpeg,
}

/// A meta frame's JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    pub codec: Codec,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
}

impl Meta {
    /// Parses and bounds-checks a meta payload.
    pub fn parse(payload: &[u8]) -> Result<Meta, Error> {
        let meta: Meta = serde_json::from_slice(payload).map_err(|e| Error::BadMeta(e.to_string()))?;
        check_size(meta.width, meta.height)?;
        Ok(meta)
    }
}

/// An ended frame's JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ended {
    #[serde(default)]
    pub reason: String,
}

pub(crate) fn check_size(width: u32, height: u32) -> Result<(), Error> {
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(Error::BadSize { width, height });
    }
    Ok(())
}

/// One frame in Simlock's wire form.
///
/// # Panics
/// If the payload is so large its length doesn't fit the `u32` length field.
pub fn encode_frame(tag: Tag, payload: &[u8]) -> Vec<u8> {
    let len = u32::try_from(payload.len() + 1).expect("frame length fits a u32");
    let mut out = Vec::with_capacity(5 + payload.len());
    out.extend_from_slice(&len.to_be_bytes());
    out.push(tag.0);
    out.extend_from_slice(payload);
    out
}

/// Cuts a byte stream, pushed in chunks of any size, into whole frames.
///
/// It refuses a frame over [`MAX_FRAME_BYTES`] and a stream whose first frame isn't META. After
/// an error the stream is broken: every later push returns the same error.
#[derive(Debug, Default)]
pub struct FrameSplitter {
    buf: Vec<u8>,
    /// Where unread bytes start in `buf`.
    read: usize,
    seen_first: bool,
    failed: Option<Error>,
}

impl FrameSplitter {
    pub fn new() -> FrameSplitter {
        FrameSplitter::default()
    }

    /// Adds `chunk` and returns every frame it completes, in order.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<Frame>, Error> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        self.buf.extend_from_slice(chunk);
        let mut frames = Vec::new();
        let result = loop {
            match self.next_frame() {
                Ok(Some(frame)) => frames.push(frame),
                Ok(None) => break Ok(frames),
                Err(e) => break Err(e),
            }
        };
        // Drop what's been read once it's most of the buffer, so a long stream doesn't grow it.
        if self.read > 0 && self.read * 2 >= self.buf.len() {
            self.buf.drain(..self.read);
            self.read = 0;
        }
        if let Err(e) = &result {
            self.failed = Some(e.clone());
        }
        result
    }

    /// Bytes held that don't make a whole frame yet.
    pub fn pending(&self) -> usize {
        self.buf.len() - self.read
    }

    fn next_frame(&mut self) -> Result<Option<Frame>, Error> {
        let rest = &self.buf[self.read..];
        let Some(head) = rest.first_chunk::<4>() else {
            return Ok(None);
        };
        let len = u32::from_be_bytes(*head) as usize;
        if len == 0 {
            return Err(Error::EmptyFrame);
        }
        if len > MAX_FRAME_BYTES {
            return Err(Error::Oversize { len });
        }
        // The tag is known as soon as it arrives, so a bad first frame fails before its payload.
        if !self.seen_first
            && let Some(&tag) = rest.get(4)
            && Tag(tag) != Tag::META
        {
            return Err(Error::NoMetaFirst { tag });
        }
        if rest.len() < 4 + len {
            return Ok(None);
        }
        let tag = Tag(rest[4]);
        let payload = rest[5..4 + len].to_vec();
        self.read += 4 + len;
        self.seen_first = true;
        Ok(Some(Frame { tag, payload }))
    }
}
