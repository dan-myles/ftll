use ftll_video::{Codec, Frame, Meta, Tag};

use crate::{HEIGHT, WIDTH, fixture_frames};

/// Annex-B into Simlock frames and back through the splitter: META, one DESCRIPTION (the SPS and
/// PPS repeat unchanged before every keyframe), then 30 access units with an IDR
/// at 0, 9, 18 and 27 (x264 counts `-g 10` that way).
#[test]
fn annexb_round_trips_through_the_splitter() {
    let frames = fixture_frames();
    let tags = frames.iter().map(|f| f.tag).collect::<Vec<_>>();
    assert_eq!(tags[0], Tag::META);
    assert_eq!(tags[1], Tag::DESCRIPTION);
    let units = &frames[2..];
    assert_eq!(units.len(), 30);
    for (i, unit) in units.iter().enumerate() {
        let want = if i % 9 == 0 { Tag::KEYFRAME } else { Tag::DELTA };
        assert_eq!(unit.tag, want, "access unit {i}");
        assert_avcc_without_parameter_sets(unit);
    }

    let meta = Meta::parse(&frames[0].payload).unwrap();
    assert_eq!(
        (meta.codec, meta.width, meta.height, meta.fps),
        (Codec::H264, WIDTH, HEIGHT, 10.0)
    );

    // avcC: version 1, 4-byte NAL lengths, one SPS (type 7) and one PPS (type 8).
    let avcc = &frames[1].payload;
    assert_eq!((avcc[0], avcc[4] & 3, avcc[5] & 0x1f), (1, 3, 1));
    let sps_len = u16::from_be_bytes([avcc[6], avcc[7]]) as usize;
    assert_eq!(avcc[8] & 0x1f, 7);
    assert_eq!(avcc[8 + sps_len], 1);
    assert_eq!(avcc[8 + sps_len + 3] & 0x1f, 8);
}

fn assert_avcc_without_parameter_sets(frame: &Frame) {
    let mut rest = &frame.payload[..];
    let mut slices = 0;
    while !rest.is_empty() {
        let len = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        let kind = rest[4] & 0x1f;
        assert!(kind != 7 && kind != 8, "SPS or PPS left in an access unit");
        assert!(
            !rest[4..4 + len].windows(3).any(|w| w == [0, 0, 1]),
            "a start code in a NAL"
        );
        slices += usize::from(kind == 1 || kind == 5);
        rest = &rest[4 + len..];
    }
    assert!(slices > 0);
}
