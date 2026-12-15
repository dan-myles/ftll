//! The AVCDecoderConfigurationRecord (ISO/IEC 14496-15 §5.3.3.1) Simlock sends as DESCRIPTION.

use crate::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Avcc {
    pub sps: Vec<Vec<u8>>,
    pub pps: Vec<Vec<u8>>,
    /// Bytes in each NAL unit's length prefix in the access units: 1, 2 or 4.
    pub nal_length_size: usize,
}

impl Avcc {
    pub fn parse(data: &[u8]) -> Result<Avcc, Error> {
        let bad = Error::BadDescription;
        let [
            version,
            _profile,
            _compat,
            _level,
            length_byte,
            sps_byte,
            rest @ ..,
        ] = data
        else {
            return Err(bad("shorter than its header"));
        };
        if *version != 1 {
            return Err(bad("not version 1"));
        }
        let nal_length_size = usize::from(length_byte & 0x03) + 1;
        if nal_length_size == 3 {
            return Err(bad("3-byte NAL lengths"));
        }
        let mut rest = rest;
        let sps = sets(&mut rest, usize::from(sps_byte & 0x1f))?;
        let (&pps_count, after) = rest.split_first().ok_or(bad("no PPS count"))?;
        rest = after;
        let pps = sets(&mut rest, usize::from(pps_count))?;
        if sps.is_empty() || pps.is_empty() {
            return Err(bad("no SPS or no PPS"));
        }
        Ok(Avcc {
            sps,
            pps,
            nal_length_size,
        })
    }

    /// A record with one SPS and one PPS and 4-byte NAL lengths.
    pub fn encode(sps: &[u8], pps: &[u8]) -> Vec<u8> {
        let profile = |i: usize| sps.get(i).copied().unwrap_or(0);
        let mut out = vec![1, profile(1), profile(2), profile(3), 0xfc | 3, 0xe0 | 1];
        push_set(&mut out, sps);
        out.push(1);
        push_set(&mut out, pps);
        out
    }
}

fn sets(rest: &mut &[u8], count: usize) -> Result<Vec<Vec<u8>>, Error> {
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let (len, after) = rest
            .split_first_chunk::<2>()
            .ok_or(Error::BadDescription("cut off in a parameter set"))?;
        let len = usize::from(u16::from_be_bytes(*len));
        if len == 0 || after.len() < len {
            return Err(Error::BadDescription("cut off in a parameter set"));
        }
        out.push(after[..len].to_vec());
        *rest = &after[len..];
    }
    Ok(out)
}

fn push_set(out: &mut Vec<u8>, set: &[u8]) {
    let len = u16::try_from(set.len()).expect("a parameter set fits 64 KiB");
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(set);
}

/// Checks that an access unit is whole NAL units, each with a `size`-byte length prefix.
pub(crate) fn check_access_unit(data: &[u8], size: usize) -> Result<(), Error> {
    if data.is_empty() {
        return Err(Error::BadAccessUnit("empty"));
    }
    let mut rest = data;
    while !rest.is_empty() {
        if rest.len() < size {
            return Err(Error::BadAccessUnit("cut off in a NAL length"));
        }
        let len = rest[..size]
            .iter()
            .fold(0usize, |n, &b| (n << 8) | usize::from(b));
        if len == 0 || rest.len() - size < len {
            return Err(Error::BadAccessUnit("NAL length past the end"));
        }
        rest = &rest[size + len..];
    }
    Ok(())
}
