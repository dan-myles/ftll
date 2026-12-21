//! Ids in OpenCode's own format, for messages FTLL names before sending.

use std::sync::{Mutex, PoisonError};

/// A new id in OpenCode's ascending format: `msg_`, the low 48 bits of `ms * 0x1000 + n` in hex
/// (`n` counts ids made in the same millisecond), then 14 random base62 characters. Ids sort by
/// creation time, as OpenCode's own do.
pub fn ascending_id(prefix: &str) -> String {
    const BASE62: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    static LAST: Mutex<(u64, u64)> = Mutex::new((0, 0));
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    #[allow(
        clippy::cast_possible_truncation,
        reason = "milliseconds fit in 64 bits for ages"
    )]
    let ms = ms as u64;
    let n = {
        let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        if last.0 == ms {
            last.1 += 1;
        } else {
            *last = (ms, 1);
        }
        last.1
    };
    let time = (ms.wrapping_mul(0x1000).wrapping_add(n)) & 0xffff_ffff_ffff;
    let mut random = [0u8; 14];
    let _ = getrandom::fill(&mut random);
    let tail: String = random
        .iter()
        .map(|b| BASE62[usize::from(*b) % 62] as char)
        .collect();
    format!("{prefix}_{time:012x}{tail}")
}

/// Whether `id` is safe as one segment of an OpenCode URL path: 1 to 256 bytes of ASCII letters,
/// digits and `._-:@`, so it can't add a segment, a query or an escape.
pub(crate) fn is_segment(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-:@".contains(&b))
}
