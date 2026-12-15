//! Annex-B h264 (start codes) into a Simlock stream, for stand-in daemons and tests.

use crate::avcc::Avcc;
use crate::frame::{Codec, Meta, Tag, encode_frame};

const SEI: u8 = 6;
const SPS: u8 = 7;
const PPS: u8 = 8;
const AUD: u8 = 9;
const SLICE: u8 = 1;
const IDR: u8 = 5;

/// Turns an Annex-B h264 elementary stream into Simlock's wire form: META, then DESCRIPTION (an
/// avcC from the first SPS and PPS, and again whenever they change), then one KEYFRAME (an IDR)
/// or DELTA per access unit, its NAL units length-prefixed and without SPS or PPS.
pub fn simlock_frames_from_annexb(annexb: &[u8], width: u32, height: u32, fps: u32) -> Vec<u8> {
    let meta = Meta {
        codec: Codec::H264,
        width,
        height,
        fps: f64::from(fps),
    };
    let meta = serde_json::to_vec(&meta).expect("meta serializes");
    let mut out = encode_frame(Tag::META, &meta);

    let mut writer = Writer::default();
    for nal in nal_units(annexb) {
        let kind = nal[0] & 0x1f;
        // A new access unit starts at an AUD, SPS, PPS or SEI, or at a slice whose
        // first_mb_in_slice is 0 (its ue(v) code is a single 1 bit), once the current one has a slice.
        let starts_unit = match kind {
            AUD | SPS | PPS | SEI => true,
            SLICE | IDR => nal.get(1).is_some_and(|b| b & 0x80 != 0),
            _ => false,
        };
        if starts_unit && writer.has_slice {
            writer.flush(&mut out);
        }
        match kind {
            SPS => writer.sps = Some(nal.to_vec()),
            PPS => writer.pps = Some(nal.to_vec()),
            _ => {
                if kind == SLICE || kind == IDR {
                    writer.has_slice = true;
                    writer.idr |= kind == IDR;
                }
                writer.unit.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                writer.unit.extend_from_slice(nal);
            }
        }
    }
    writer.flush(&mut out);
    out
}

#[derive(Default)]
struct Writer {
    sps: Option<Vec<u8>>,
    pps: Option<Vec<u8>>,
    /// The avcC last written, to write a new one only when the parameter sets change.
    described: Option<Vec<u8>>,
    unit: Vec<u8>,
    has_slice: bool,
    idr: bool,
}

impl Writer {
    fn flush(&mut self, out: &mut Vec<u8>) {
        if !self.has_slice {
            return;
        }
        if let (Some(sps), Some(pps)) = (&self.sps, &self.pps) {
            let avcc = Avcc::encode(sps, pps);
            if self.described.as_ref() != Some(&avcc) {
                out.extend_from_slice(&encode_frame(Tag::DESCRIPTION, &avcc));
                self.described = Some(avcc);
            }
        }
        let tag = if self.idr { Tag::KEYFRAME } else { Tag::DELTA };
        out.extend_from_slice(&encode_frame(tag, &self.unit));
        self.unit.clear();
        self.has_slice = false;
        self.idr = false;
    }
}

/// The NAL units between start codes (`00 00 01`, or `00 00 00 01`), trailing zeros dropped.
fn nal_units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= data.len() {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends = starts
        .iter()
        .skip(1)
        .map(|&s| s - 3)
        .chain(std::iter::once(data.len()))
        .collect::<Vec<_>>();
    starts.into_iter().zip(ends).filter_map(move |(s, e)| {
        let mut nal = &data[s..e];
        while let [rest @ .., 0] = nal {
            nal = rest;
        }
        (!nal.is_empty()).then_some(nal)
    })
}
