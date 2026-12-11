//! An image's size in pixels from its header (PNG, JPEG, GIF, WebP), read from the start of a
//! base64 `data:` URI without decoding the whole image. The transcript lays a thumbnail out at
//! this size before the image decodes, so nothing moves when it does.

use base64::Engine;

/// Base64 read at most: enough for a JPEG whose frame header follows a large EXIF block.
const HEAD: usize = 256 * 1024;

/// The size of the image in a base64 `data:` URI, if its header says.
pub fn of_data_uri(uri: &str) -> Option<[u32; 2]> {
    let (meta, data) = uri.strip_prefix("data:")?.split_once(',')?;
    if !meta.ends_with(";base64") {
        return None;
    }
    let head = &data[..data.len().min(HEAD) / 4 * 4];
    let bytes = base64::engine::general_purpose::STANDARD.decode(head).ok()?;
    of_bytes(&bytes)
}

fn be16(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?)))
}

fn le16(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?)))
}

fn le24(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at + 3)?;
    Some(u32::from(s[0]) | u32::from(s[1]) << 8 | u32::from(s[2]) << 16)
}

/// The size an image's header gives, if it is one of the formats above.
pub fn of_bytes(b: &[u8]) -> Option<[u32; 2]> {
    let size = if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        let w = u32::from_be_bytes(b.get(16..20)?.try_into().ok()?);
        let h = u32::from_be_bytes(b.get(20..24)?.try_into().ok()?);
        [w, h]
    } else if b.starts_with(b"GIF8") {
        [le16(b, 6)?, le16(b, 8)?]
    } else if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        match b.get(12..16)? {
            b"VP8 " => [le16(b, 26)? & 0x3fff, le16(b, 28)? & 0x3fff],
            b"VP8L" => {
                let bits = u32::from_le_bytes(b.get(21..25)?.try_into().ok()?);
                [(bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1]
            }
            b"VP8X" => [le24(b, 24)? + 1, le24(b, 27)? + 1],
            _ => return None,
        }
    } else if b.starts_with(&[0xff, 0xd8]) {
        jpeg(b)?
    } else {
        return None;
    };
    (size[0] > 0 && size[1] > 0).then_some(size)
}

/// Walks a JPEG's segments to its frame header.
fn jpeg(b: &[u8]) -> Option<[u32; 2]> {
    let mut at = 2;
    loop {
        while *b.get(at)? != 0xff {
            at += 1;
        }
        while *b.get(at)? == 0xff {
            at += 1;
        }
        let marker = *b.get(at)?;
        at += 1;
        match marker {
            // Start of a frame, except DHT (c4), JPG (c8) and DAC (cc).
            0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                return Some([be16(b, at + 5)?, be16(b, at + 3)?]);
            }
            // Markers with no length.
            0x01 | 0xd0..=0xd9 => {}
            _ => at += usize::try_from(be16(b, at)?).ok()?,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_give_sizes_and_anything_else_none() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(640u32.to_be_bytes());
        png.extend(480u32.to_be_bytes());
        assert_eq!(of_bytes(&png), Some([640, 480]));
        let gif = b"GIF89a\x20\x03\x58\x02";
        assert_eq!(of_bytes(gif), Some([800, 600]));
        // SOI, an APP0 of 16 bytes, then SOF0 with height 300 and width 200.
        let mut jpg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 16];
        jpg.extend([0; 14]);
        jpg.extend([0xff, 0xc0, 0, 17, 8, 0x01, 0x2c, 0x00, 0xc8]);
        assert_eq!(of_bytes(&jpg), Some([200, 300]));
        let uri = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&png)
        );
        assert_eq!(of_data_uri(&uri), Some([640, 480]));
        assert_eq!(of_bytes(b"not an image"), None);
        assert_eq!(of_data_uri("data:text/plain,hi"), None);
    }
}
