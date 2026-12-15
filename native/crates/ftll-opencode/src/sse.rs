//! Server-sent events, decoded from arbitrary byte chunks into the `data` of each event.

/// Recovery: bytes one event (or one line of it) may have, at most. A larger one ends the stream;
/// what it said comes back with the read-back that follows.
pub const MAX_EVENT: usize = 16 * 1024 * 1024;

/// An event past [`MAX_EVENT`].
#[derive(Debug, PartialEq, Eq)]
pub struct TooLarge;

/// Feeds chunks in, takes whole events out. Comments (`: heartbeat`) and fields other than `data`
/// are dropped.
#[derive(Debug, Default)]
pub struct SseDecoder {
    buffer: Vec<u8>,
    data: Option<String>,
}

impl SseDecoder {
    /// Adds `chunk` and returns the data of every event it completed; [`TooLarge`] once an event
    /// passes [`MAX_EVENT`], after which the decoder is spent.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<String>, TooLarge> {
        self.buffer.extend_from_slice(chunk);
        let mut events = Vec::new();
        while let Some(end) = self.buffer.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\n', '\r']);
            if line.is_empty() {
                events.extend(self.data.take());
            } else if let Some(value) = line.strip_prefix("data:") {
                let value = value.strip_prefix(' ').unwrap_or(value);
                match &mut self.data {
                    Some(data) => {
                        data.push('\n');
                        data.push_str(value);
                    }
                    None => self.data = Some(value.to_owned()),
                }
            }
            if self.data.as_ref().is_some_and(|data| data.len() > MAX_EVENT) {
                return Err(TooLarge);
            }
        }
        if self.buffer.len() > MAX_EVENT {
            return Err(TooLarge);
        }
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_split_across_chunks_come_out_whole() {
        let mut decoder = SseDecoder::default();
        assert!(decoder.push(b"data: {\"a\":").unwrap().is_empty());
        assert!(decoder.push(b"1}\n").unwrap().is_empty());
        assert_eq!(
            decoder.push(b"\n: heartbeat\n\ndata: x\r\n\r\n").unwrap(),
            ["{\"a\":1}", "x"]
        );
    }

    #[test]
    fn multi_line_data_joins_with_newlines() {
        let mut decoder = SseDecoder::default();
        assert_eq!(decoder.push(b"event: m\ndata: a\ndata: b\n\n").unwrap(), ["a\nb"]);
    }

    /// Recovery: an event past the bound, whole or still unterminated, ends the stream rather
    /// than grow without limit.
    #[test]
    fn an_event_past_the_bound_is_refused() {
        let mut decoder = SseDecoder::default();
        let big = vec![b'x'; MAX_EVENT + 1];
        assert_eq!(
            decoder.push(&[b"data: ".as_slice(), &big].concat()),
            Err(TooLarge)
        );
        let mut decoder = SseDecoder::default();
        let half = vec![b'x'; MAX_EVENT / 2 + 1];
        let line = [b"data: ".as_slice(), &half, b"\n"].concat();
        assert!(decoder.push(&line).unwrap().is_empty());
        assert_eq!(decoder.push(&line), Err(TooLarge), "two lines of one event");
    }
}
