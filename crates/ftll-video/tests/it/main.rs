//! ftll-video's integration tests: one binary, a module per subject.

mod annexb;
mod decode;
mod hostile;
mod splitter;
#[cfg(feature = "surface")]
mod surface;

/// The fixture: 3 s of ffmpeg's testsrc2 at 10 fps, 360x780, baseline h264, a keyframe every 10
/// frames, SPS and PPS repeated before each (see the crate's tests/fixtures).
pub const FIXTURE: &[u8] = include_bytes!("../fixtures/screen.h264");
pub const WIDTH: u32 = 360;
pub const HEIGHT: u32 = 780;

/// The fixture as one Simlock stream, cut into frames.
pub fn fixture_frames() -> Vec<ftll_video::Frame> {
    let stream = ftll_video::simlock_frames_from_annexb(FIXTURE, WIDTH, HEIGHT, 10);
    ftll_video::FrameSplitter::new()
        .push(&stream)
        .expect("the fixture splits")
}
