//! Frames into pictures.

use crate::avcc::{Avcc, check_access_unit};
use crate::frame::{Codec, Ended, Frame, Meta, Tag};
use crate::{Error, MAX_FRAME_BYTES};

/// A decoded picture: straight (not premultiplied) RGBA8, row-major, `width * 4` bytes a row.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}x{})", self.width, self.height)
    }
}

/// Decodes one Simlock stream, frame by frame, on the caller's thread.
pub struct Decoder {
    meta: Option<Meta>,
    /// The platform session, built from the latest DESCRIPTION.
    #[cfg(target_os = "macos")]
    session: Option<crate::vt::Session>,
    #[cfg(target_os = "macos")]
    nal_length_size: usize,
    /// Set when a session is (re)built: deltas are skipped until the next keyframe, so a late
    /// joiner or a restarted encoder never decodes a picture against a missing reference.
    awaiting_keyframe: bool,
    ended: Option<String>,
}

impl Default for Decoder {
    fn default() -> Decoder {
        Decoder::new()
    }
}

impl Decoder {
    pub fn new() -> Decoder {
        Decoder {
            meta: None,
            #[cfg(target_os = "macos")]
            session: None,
            #[cfg(target_os = "macos")]
            nal_length_size: 4,
            awaiting_keyframe: true,
            ended: None,
        }
    }

    /// Whether this build decodes `codec` at all.
    pub fn supports(codec: Codec) -> bool {
        matches!(codec, Codec::H264) && cfg!(target_os = "macos")
    }

    /// The latest meta frame: codec, size and frame rate.
    pub fn meta(&self) -> Option<&Meta> {
        self.meta.as_ref()
    }

    /// Takes the next frame. KEYFRAME and DELTA give a picture; META, DESCRIPTION, SEED, ALIVE
    /// and unknown tags give none. A DELTA before the first keyframe after a DESCRIPTION gives
    /// none too. ENDED gives [`Error::Ended`], as does every frame after it.
    pub fn push(&mut self, frame: &Frame) -> Result<Option<Picture>, Error> {
        if let Some(reason) = &self.ended {
            return Err(Error::Ended(reason.clone()));
        }
        if frame.payload.len() >= MAX_FRAME_BYTES {
            return Err(Error::Oversize {
                len: frame.payload.len() + 1,
            });
        }
        match frame.tag {
            Tag::META => {
                let meta = Meta::parse(&frame.payload)?;
                if !Decoder::supports(meta.codec) {
                    return Err(unsupported(meta.codec));
                }
                self.meta = Some(meta);
                Ok(None)
            }
            Tag::DESCRIPTION => {
                let meta = self.meta.as_ref().ok_or(Error::Missing("meta frame"))?;
                if meta.codec != Codec::H264 {
                    return Err(Error::BadDescription("description in a non-h264 stream"));
                }
                let avcc = Avcc::parse(&frame.payload)?;
                self.describe(&avcc)?;
                self.awaiting_keyframe = true;
                Ok(None)
            }
            Tag::KEYFRAME | Tag::DELTA => {
                let meta = self.meta.as_ref().ok_or(Error::Missing("meta frame"))?;
                if meta.codec != Codec::H264 {
                    return Err(unsupported(meta.codec));
                }
                if frame.tag == Tag::DELTA && self.awaiting_keyframe {
                    return Ok(None);
                }
                let picture = match self.decode(&frame.payload) {
                    Ok(picture) => picture,
                    Err(error) => {
                        // A bad picture: what follows refers to it, so wait for a keyframe.
                        self.awaiting_keyframe = true;
                        return Err(error);
                    }
                };
                if frame.tag == Tag::KEYFRAME {
                    self.awaiting_keyframe = false;
                }
                Ok(picture)
            }
            Tag::ENDED => {
                let reason = serde_json::from_slice::<Ended>(&frame.payload)
                    .map(|e| e.reason)
                    .unwrap_or_else(|_| String::from_utf8_lossy(&frame.payload).into_owned());
                self.ended = Some(reason.clone());
                Err(Error::Ended(reason))
            }
            _ => Ok(None),
        }
    }

    #[cfg(target_os = "macos")]
    fn describe(&mut self, avcc: &Avcc) -> Result<(), Error> {
        // Drop the old session first: it may hold decoder hardware the new one needs.
        self.session = None;
        self.session = Some(crate::vt::Session::new(avcc)?);
        self.nal_length_size = avcc.nal_length_size;
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    fn describe(&mut self, _avcc: &Avcc) -> Result<(), Error> {
        Err(Error::Unsupported("h264 decode on this platform"))
    }

    #[cfg(target_os = "macos")]
    fn decode(&mut self, unit: &[u8]) -> Result<Option<Picture>, Error> {
        let session = self.session.as_mut().ok_or(Error::Missing("description frame"))?;
        check_access_unit(unit, self.nal_length_size)?;
        let Some(picture) = session.decode(unit)? else {
            return Ok(None);
        };
        crate::frame::check_size(picture.width, picture.height)?;
        Ok(Some(picture))
    }

    #[cfg(not(target_os = "macos"))]
    fn decode(&mut self, unit: &[u8]) -> Result<Option<Picture>, Error> {
        check_access_unit(unit, 4)?;
        Err(Error::Unsupported("h264 decode on this platform"))
    }
}

fn unsupported(codec: Codec) -> Error {
    match codec {
        Codec::Mjpeg => Error::Unsupported("mjpeg decode"),
        Codec::H264 => Error::Unsupported("h264 decode on this platform"),
    }
}
