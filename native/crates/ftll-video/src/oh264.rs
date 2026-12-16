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
    /// Pictures shown in a surface so far, each one's frame id.
    #[cfg_attr(
        not(feature = "surface"),
        allow(dead_code, reason = "counted only when pictures go to a surface")
    )]
    shown: u64,
}

impl Session {
    pub fn new(avcc: &Avcc, _target: crate::Target<'_>) -> Result<Session, Error> {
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
            shown: 0,
        })
    }

    /// One access unit of length-prefixed NAL units (already checked whole) into a picture, or
    /// none while the decoder still waits on what it needs.
    pub fn decode(&mut self, unit: &[u8], target: crate::Target<'_>) -> Result<Option<Picture>, Error> {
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
        if let Some(surface) = target {
            #[cfg(feature = "surface")]
            {
                self.shown += 1;
                surface
                    .push_bytes(surface_frame(&yuv, width, height), self.shown)
                    .map_err(|_| Error::Platform {
                        what: "show a picture",
                        status: -1,
                    })?;
                return Ok(Some(Picture {
                    width,
                    height,
                    rgba: Vec::new(),
                }));
            }
            #[cfg(not(feature = "surface"))]
            match *surface {}
        }
        let mut rgba = vec![0; yuv.rgba8_len()];
        yuv.write_rgba8(&mut rgba);
        Ok(Some(Picture { width, height, rgba }))
    }
}

/// The picture as the surface takes it: NV12 (the GPU turns it into colour), or BGRA when a side
/// is odd, which 4:2:0 can't carry.
#[cfg(feature = "surface")]
fn surface_frame(
    yuv: &openh264::decoder::DecodedYUV<'_>,
    width: u32,
    height: u32,
) -> rune::native_surface::ByteFrame {
    use rune::native_surface::{ByteFrame, ColorInfo, Format};
    let (w, h) = (width as usize, height as usize);
    if w % 2 == 1 || h % 2 == 1 {
        let mut bgra = vec![0; yuv.rgba8_len()];
        yuv.write_rgba8(&mut bgra);
        for px in bgra.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        return ByteFrame {
            width,
            height,
            format: Format::Bgra,
            color: ColorInfo::default(),
            planes: [bgra, Vec::new()],
        };
    }
    let (y_stride, u_stride, v_stride) = yuv.strides();
    let mut luma = Vec::with_capacity(w * h);
    for row in yuv.y().chunks(y_stride).take(h) {
        luma.extend_from_slice(&row[..w]);
    }
    let mut chroma = Vec::with_capacity(w * h / 2);
    let rows = yuv.u().chunks(u_stride).zip(yuv.v().chunks(v_stride));
    for (u, v) in rows.take(h / 2) {
        for (u, v) in u[..w / 2].iter().zip(&v[..w / 2]) {
            chroma.extend_from_slice(&[*u, *v]);
        }
    }
    ByteFrame {
        width,
        height,
        // h264's usual video range; the stream's colour description isn't read.
        format: Format::Nv12Video,
        color: ColorInfo::default(),
        planes: [luma, chroma],
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::SeqCst);
    }
}
