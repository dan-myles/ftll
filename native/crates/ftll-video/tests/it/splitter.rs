use ftll_video::{Error, Frame, FrameSplitter, MAX_FRAME_BYTES, Tag, encode_frame};

#[test]
fn one_byte_chunks_give_the_same_frames() {
    let meta = br#"{"codec":"h264","width":360,"height":780,"fps":30}"#;
    let frames = [
        Frame {
            tag: Tag::META,
            payload: meta.to_vec(),
        },
        Frame {
            tag: Tag::ALIVE,
            payload: vec![],
        },
        Frame {
            tag: Tag::KEYFRAME,
            payload: (0..=255).collect(),
        },
        Frame {
            tag: Tag(0x42),
            payload: vec![7],
        },
        Frame {
            tag: Tag::ENDED,
            payload: br#"{"reason":"released"}"#.to_vec(),
        },
    ];
    let stream: Vec<u8> = frames
        .iter()
        .flat_map(|f| encode_frame(f.tag, &f.payload))
        .collect();

    let mut splitter = FrameSplitter::new();
    let mut out = Vec::new();
    for byte in &stream {
        out.extend(splitter.push(std::slice::from_ref(byte)).unwrap());
    }
    assert_eq!(out, frames);
    assert_eq!(splitter.pending(), 0);

    // All at once, and with a frame split across two pushes, give the same frames.
    assert_eq!(FrameSplitter::new().push(&stream).unwrap(), frames);
    let mut splitter = FrameSplitter::new();
    let mut out = splitter.push(&stream[..70]).unwrap();
    assert_eq!(splitter.pending(), 70 - (5 + meta.len()) - 5);
    out.extend(splitter.push(&stream[70..]).unwrap());
    assert_eq!(out, frames);
}

#[test]
fn refuses_a_stream_without_meta_first_and_oversize_frames() {
    // The tag byte alone is enough to refuse, and the splitter stays refused.
    let mut splitter = FrameSplitter::new();
    let keyframe = encode_frame(Tag::KEYFRAME, &[0; 16]);
    assert_eq!(
        splitter.push(&keyframe[..5]),
        Err(Error::NoMetaFirst { tag: 0x02 })
    );
    assert_eq!(
        splitter.push(&keyframe[5..]),
        Err(Error::NoMetaFirst { tag: 0x02 })
    );

    // A length over 8 MiB fails from its header, before any payload is buffered.
    let mut splitter = FrameSplitter::new();
    splitter.push(&encode_frame(Tag::META, b"{}")).unwrap();
    let len = (MAX_FRAME_BYTES as u32 + 1).to_be_bytes();
    assert_eq!(
        splitter.push(&len),
        Err(Error::Oversize {
            len: MAX_FRAME_BYTES + 1
        })
    );

    assert_eq!(FrameSplitter::new().push(&[0, 0, 0, 0]), Err(Error::EmptyFrame));
}
