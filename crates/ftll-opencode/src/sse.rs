//! Server-sent events, decoded from arbitrary byte chunks into the `data` of each event.

/// Feeds chunks in, takes whole events out. Comments (`: heartbeat`) and fields other than `data`
/// are dropped.
#[derive(Debug, Default)]
pub struct SseDecoder {
    buffer: Vec<u8>,
    data: Option<String>,
}

impl SseDecoder {
    /// Adds `chunk` and returns the data of every event it completed.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<String> {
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
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_split_across_chunks_come_out_whole() {
        let mut decoder = SseDecoder::default();
        assert!(decoder.push(b"data: {\"a\":").is_empty());
        assert!(decoder.push(b"1}\n").is_empty());
        assert_eq!(
            decoder.push(b"\n: heartbeat\n\ndata: x\r\n\r\n"),
            ["{\"a\":1}", "x"]
        );
    }

    #[test]
    fn multi_line_data_joins_with_newlines() {
        let mut decoder = SseDecoder::default();
        assert_eq!(decoder.push(b"event: m\ndata: a\ndata: b\n\n"), ["a\nb"]);
    }
}
