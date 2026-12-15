//! h264 through OpenH264 where there is no VideoToolbox (Linux, Windows): Cisco's BSD-licensed
//! decoder, built from source by the `openh264` crate. A session per DESCRIPTION, fed the
//! parameter sets and then each access unit as Annex B, drained before `decode` returns.
//!
//! No unsafe code here: the `openh264` crate holds the FFI.

use std::sync::atomic::{AtomicUsize, Ordering};

use openh264::formats::YUVSource;

use crate::avcc::Avcc;
use crate::{Error, Picture};

const START: [u8; 4] = [0, 0, 0, 1];

/// Sessions open now ([`crate::live_sessions`]).
static LIVE: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn live() -> usize {
    LIVE.load(Ordering::SeqCst)
}

pub(crate) struct Session {
    decoder: openh264::decoder::Decoder,
    nal_length_size: usize,
    /// One access unit as Annex B, reused between pictures.
    annexb: Vec<u8>,
}

impl Session {
    pub fn new(avcc: &Avcc) -> Result<Session, Error> {
        let mut decoder = openh264::decoder::Decoder::new().map_err(|_| Error::Platform {
            what: "open an OpenH264 decoder",
            status: -1,
        })?;
        let mut sets = Vec::new();
        for set in avcc.sps.iter().chain(&avcc.pps) {
            sets.extend_from_slice(&START);
            sets.extend_from_slice(set);
        }
        // Parameter sets alone make no picture; a decoder that refuses them refuses the stream.
        decoder
            .decode(&sets)
            .map_err(|_| Error::BadDescription("OpenH264 refused the parameter sets"))?;
        LIVE.fetch_add(1, Ordering::SeqCst);
        Ok(Session {
            decoder,
            nal_length_size: avcc.nal_length_size,
            annexb: Vec::new(),
        })
    }

    /// One access unit of length-prefixed NAL units (already checked whole) into a picture, or
    /// none while the decoder still waits on what it needs.
    pub fn decode(&mut self, unit: &[u8]) -> Result<Option<Picture>, Error> {
        self.annexb.clear();
        let mut rest = unit;
        while !rest.is_empty() {
            let (prefix, after) = rest.split_at(self.nal_length_size);
            let len = prefix.iter().fold(0usize, |n, &b| (n << 8) | usize::from(b));
            self.annexb.extend_from_slice(&START);
            self.annexb.extend_from_slice(&after[..len]);
            rest = &after[len..];
        }
        let decoded = self.decoder.decode(&self.annexb).map_err(|_| Error::Platform {
            what: "decode a picture",
            status: -1,
        })?;
        let Some(yuv) = decoded else {
            return Ok(None);
        };
        let (width, height) = yuv.dimensions();
        let (width, height) = (
            u32::try_from(width).map_err(|_| Error::BadAccessUnit("picture too wide"))?,
            u32::try_from(height).map_err(|_| Error::BadAccessUnit("picture too tall"))?,
        );
        crate::frame::check_size(width, height)?;
        let mut rgba = vec![0; yuv.rgba8_len()];
        yuv.write_rgba8(&mut rgba);
        Ok(Some(Picture { width, height, rgba }))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}
