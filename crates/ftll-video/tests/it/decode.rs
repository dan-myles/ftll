use std::time::Instant;

use ftll_video::{Decoder, Error, Frame, Picture, Tag, encode_frame};

use crate::{HEIGHT, WIDTH, fixture_frames};

fn decode_all(frames: &[Frame]) -> Vec<Picture> {
    let mut decoder = Decoder::new();
    frames
        .iter()
        .filter_map(|f| decoder.push(f).expect("frame decodes"))
        .collect()
}

#[test]
fn the_fixture_decodes_to_thirty_moving_pictures() {
    let pictures = decode_all(&fixture_frames());
    assert_eq!(pictures.len(), 30);
    for p in &pictures {
        assert_eq!((p.width, p.height), (WIDTH, HEIGHT));
        assert_eq!(p.rgba.len(), (WIDTH * HEIGHT * 4) as usize);
        assert!(p.rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 255), "opaque");
    }

    // testsrc2's top-left is coloured bars, not black.
    let first = &pictures[0];
    let corner = (0..40)
        .flat_map(|y| (0..40).map(move |x| ((y * WIDTH + x) * 4) as usize))
        .map(|i| &first.rgba[i..i + 3])
        .collect::<Vec<_>>();
    assert!(
        corner.iter().any(|px| px.iter().any(|&c| c > 32)),
        "top-left is all black"
    );
    assert!(corner.iter().any(|px| px != &corner[0]), "top-left is one colour");

    let changed = first
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(pictures[9].rgba.as_chunks::<4>().0)
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 16))
        .count();
    assert!(
        changed > 1000,
        "only {changed} pixels changed between pictures 1 and 10"
    );
}

/// Keep-alives and seeds draw nothing, a late joiner's deltas wait for a keyframe, a second
/// DESCRIPTION rebuilds the session, and ENDED ends the stream for good.
#[test]
fn stream_control_frames() {
    let frames = fixture_frames();
    let (meta, description, units) = (&frames[0], &frames[1], &frames[2..]);
    let alive = Frame {
        tag: Tag::ALIVE,
        payload: vec![],
    };
    let seed = Frame {
        tag: Tag::SEED,
        payload: vec![1, 2, 3],
    };

    let mut decoder = Decoder::new();
    assert_eq!(decoder.push(meta), Ok(None));
    assert_eq!(decoder.push(&units[0]), Err(Error::Missing("description frame")));
    assert_eq!(decoder.push(description), Ok(None));
    // Joined late: deltas 5 to 8 give nothing, the keyframe at 9 and its deltas give pictures.
    for unit in &units[5..9] {
        assert_eq!(decoder.push(unit), Ok(None));
    }
    assert_eq!(units[9].tag, Tag::KEYFRAME);
    assert!(decoder.push(&units[9]).unwrap().is_some());
    assert!(decoder.push(&units[10]).unwrap().is_some());
    assert_eq!(decoder.push(&alive), Ok(None));
    assert_eq!(decoder.push(&seed), Ok(None));
    assert!(decoder.push(&units[11]).unwrap().is_some());

    // The encoder restarts: a new DESCRIPTION, then a keyframe.
    assert_eq!(decoder.push(description), Ok(None));
    assert_eq!(decoder.push(&units[12]), Ok(None));
    assert!(decoder.push(&units[18]).unwrap().is_some());

    let ended = Frame {
        tag: Tag::ENDED,
        payload: br#"{"reason":"lease released"}"#.to_vec(),
    };
    assert_eq!(decoder.push(&ended), Err(Error::Ended("lease released".into())));
    assert_eq!(
        decoder.push(&units[19]),
        Err(Error::Ended("lease released".into()))
    );

    // Bounds and the codecs this build can't decode are explicit errors.
    let meta = |json: &str| Frame {
        tag: Tag::META,
        payload: json.as_bytes().to_vec(),
    };
    let mut decoder = Decoder::new();
    assert_eq!(
        decoder.push(&meta(r#"{"codec":"h264","width":16385,"height":10,"fps":30}"#)),
        Err(Error::BadSize {
            width: 16385,
            height: 10
        })
    );
    assert_eq!(
        decoder.push(&meta(r#"{"codec":"mjpeg","width":360,"height":780,"fps":30}"#)),
        Err(Error::Unsupported("mjpeg decode"))
    );
    assert!(matches!(
        decoder.push(&Frame {
            tag: Tag::DESCRIPTION,
            payload: encode_frame(Tag::SEED, &[])
        }),
        Err(Error::Missing(_))
    ));
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test -p ftll-video --release --test it decode::"
)]
fn a_picture_decodes_in_under_4_ms() {
    let frames = fixture_frames();
    decode_all(&frames); // warm up the decoder
    let rounds = 10;
    let start = Instant::now();
    let mut pictures = 0;
    for _ in 0..rounds {
        pictures += decode_all(&frames).len();
    }
    let per = start.elapsed() / pictures as u32;
    eprintln!("decode: {per:?} a 360x780 picture over {pictures}, session setup included");
    assert_eq!(pictures, 30 * rounds);
    assert!(per.as_micros() < 4000, "{per:?} a picture");
}
