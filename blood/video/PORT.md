# ftll-video

| Rust | Blood |
| --- | --- |
| Cargo.toml | package.blood |
| src/lib.rs, src/frame.rs | frame.blood, frame_tests.blood |
| src/annexb.rs, src/avcc.rs | annexb.blood |
| src/decoder.rs | decoder.blood |
| src/vt.rs | vt.blood, decoder.blood |
| src/oh264.rs | dropped for macOS, no software decoder for other targets yet |
| tests/fixtures/screen.h264 | examples/screen.h264, examples/play.blood |

Provide VT. Feed splitter().push chunks into decoder().push, then present
the current buffer to an external slot and draw mirror in a ui.View.
Clear the slot on unmount and close the linear decoder. The decoder owns
the retained picture, so keep it alive through present. For a worker handoff,
call Decoder.retain_pixel after a successful picture. Zero means no buffer.
Every nonzero result owns one reference independent of the decoder. Release it
exactly once with VT.release after binding, skipping or replacing that frame. There is no CPU
RGBA readback API or live-session diagnostic yet.

Run ftll.video.play.main with .snaps present. It decodes the Annex B fixture
through Simlock framing and VideoToolbox and presents each frame offscreen.
Its timer covers the picture push through synchronous output, excluding
configuration, presentation and disk writes.
