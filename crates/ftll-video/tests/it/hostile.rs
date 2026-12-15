//! A screen stream comes from another machine, so the decoder takes whatever arrives: truncated,
//! corrupted and oversized units and random bytes give errors, never a crash or a hang, and
//! decoding picks up again at the next good keyframe. Each case runs on its own thread under a
//! deadline, so a hang fails the test instead of stalling the run.

use std::time::Duration;

use ftll_video::{Decoder, Frame, FrameSplitter, Tag, encode_frame};

use crate::fixture_frames;

/// Runs `case` on a thread and fails if it doesn't finish within a minute.
fn bounded(case: impl FnOnce() + Send + 'static) {
    let (done, finished) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        case();
        let _ = done.send(());
    });
    match finished.recv_timeout(Duration::from_secs(60)) {
        Ok(()) => handle.join().expect("the case panicked"),
        Err(_) => panic!("the decoder hung"),
    }
}

/// A small deterministic generator (xorshift), so a failure repeats.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.next() as u8).collect()
    }
}

/// The fixture's META and DESCRIPTION, and its keyframes.
fn parts() -> (Vec<Frame>, Vec<Frame>) {
    let frames = fixture_frames();
    let head = frames
        .iter()
        .filter(|f| f.tag == Tag::META || f.tag == Tag::DESCRIPTION)
        .cloned()
        .collect();
    let keys = frames
        .iter()
        .filter(|f| f.tag == Tag::KEYFRAME)
        .cloned()
        .collect();
    (head, keys)
}

fn ready(head: &[Frame]) -> Decoder {
    let mut decoder = Decoder::new();
    for frame in head {
        let pushed = decoder.push(frame);
        // Where h264 has no decoder yet, the description is refused, explicitly.
        if Decoder::supports(ftll_video::Codec::H264) {
            assert_eq!(pushed.unwrap(), None);
        }
    }
    decoder
}

#[cfg(target_os = "macos")]
#[test]
fn bad_units_give_errors_and_the_next_keyframe_decodes() {
    bounded(|| {
        let (head, keys) = parts();
        let key = &keys[0];
        let mut decoder = ready(&head);
        let bad = |payload: Vec<u8>| Frame {
            tag: Tag::KEYFRAME,
            payload,
        };
        // Truncated: half a keyframe.
        let half = bad(key.payload[..key.payload.len() / 2].to_vec());
        let truncated = decoder.push(&half);
        assert!(truncated.is_err() || truncated == Ok(None), "{truncated:?}");
        // Oversized: a NAL length past the end of the unit.
        let mut long = key.payload.clone();
        long[..4].copy_from_slice(&u32::MAX.to_be_bytes());
        let oversized = decoder.push(&bad(long));
        assert!(
            oversized.as_ref().is_err_and(|e| e.recoverable()),
            "{oversized:?}"
        );
        // Corrupted: slice data overwritten, lengths intact.
        let mut corrupt = key.payload.clone();
        for byte in corrupt.iter_mut().skip(16).step_by(3) {
            *byte ^= 0xA5;
        }
        let _ = decoder.push(&bad(corrupt));
        // A delta after a bad picture is skipped, not decoded against garbage.
        let delta = Frame {
            tag: Tag::DELTA,
            payload: keys[1].payload.clone(),
        };
        let _ = decoder.push(&delta);
        // The next good keyframe decodes.
        let picture = decoder
            .push(&keys[1])
            .expect("a good keyframe decodes")
            .expect("a picture");
        assert_eq!((picture.width, picture.height), (crate::WIDTH, crate::HEIGHT));
    });
}

#[test]
fn thousands_of_random_units_never_crash_or_hang_the_decoder() {
    bounded(|| {
        let (head, keys) = parts();
        let mut rng = Rng(0x5eed_f1f1_0042);
        let mut decoder = ready(&head);
        for _ in 0..3000 {
            let len = (rng.next() % 2048) as usize;
            let tag = if rng.next().is_multiple_of(2) {
                Tag::KEYFRAME
            } else {
                Tag::DELTA
            };
            let mut payload = rng.bytes(len);
            // Half the time, a plausible length prefix, so the bytes reach the decoder itself.
            if rng.next().is_multiple_of(2) && len >= 5 {
                payload[..4].copy_from_slice(&((len - 4) as u32).to_be_bytes());
                payload[4] = [0x65, 0x41, 0x01][(rng.next() % 3) as usize];
            }
            let _ = decoder.push(&Frame { tag, payload });
        }
        if Decoder::supports(ftll_video::Codec::H264) {
            assert!(decoder.push(&keys[2]).expect("a good keyframe decodes").is_some());
        }
    });
}

#[test]
fn thousands_of_random_byte_chunks_never_crash_or_hang_the_splitter() {
    bounded(|| {
        let mut rng = Rng(0xf1_5bd0_7701);
        for _ in 0..3000 {
            let mut splitter = FrameSplitter::new();
            // A real META first now and then, so later frames get past the first check.
            if rng.next().is_multiple_of(2) {
                let _ = splitter.push(&encode_frame(
                    Tag::META,
                    br#"{"codec":"h264","width":360,"height":780,"fps":10}"#,
                ));
            }
            let len = (rng.next() % 512) as usize;
            let chunk = rng.bytes(len);
            if let Ok(frames) = splitter.push(&chunk) {
                let mut decoder = Decoder::new();
                for frame in &frames {
                    let _ = decoder.push(frame);
                }
            }
        }
    });
}
