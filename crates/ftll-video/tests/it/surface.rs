//! Pictures straight into a `rune::NativeSurface` (the `surface` feature): every picture lands
//! in the surface as 4:2:0 the GPU converts (VideoToolbox's own buffer on macOS), and only its
//! size comes back.

use std::time::Instant;

use ftll_video::{Decoder, Frame};
use rune::native_surface::Format;

use crate::{HEIGHT, WIDTH, fixture_frames};

fn into(surface: &rune::NativeSurface, frames: &[Frame]) -> usize {
    let mut decoder = Decoder::for_surface(surface.clone());
    let mut pictures = 0;
    for frame in frames {
        if let Some(picture) = decoder.push(frame).expect("frame decodes") {
            assert_eq!((picture.width, picture.height), (WIDTH, HEIGHT));
            assert!(picture.rgba.is_empty(), "the pixels went to the surface");
            pictures += 1;
        }
    }
    pictures
}

#[test]
fn every_picture_lands_in_the_surface_as_nv12() {
    let surface = rune::NativeSurface::new();
    let before = surface.revision();
    assert_eq!(into(&surface, &fixture_frames()), 30);
    let latest = surface.latest().expect("a picture in the surface");
    assert_eq!(latest.size, [WIDTH, HEIGHT]);
    assert_eq!(latest.format, Format::Nv12Video);
    assert_eq!(latest.id, 30, "one frame id a picture");
    assert!(surface.revision() > before);
}

/// What the surface saves the decode thread: no RGBA conversion or copy. Printed beside the
/// RGBA path for the record (Q2); the budget is the same 4 ms.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test -p ftll-video --release --features surface --test it surface::"
)]
fn a_picture_reaches_the_surface_in_under_4_ms() {
    let frames = fixture_frames();
    let surface = rune::NativeSurface::new();
    into(&surface, &frames);
    let rounds = 10;
    let start = Instant::now();
    let pictures: usize = (0..rounds).map(|_| into(&surface, &frames)).sum();
    let per = start.elapsed() / pictures as u32;
    let start = Instant::now();
    for _ in 0..rounds {
        let mut decoder = Decoder::new();
        for frame in &frames {
            let _ = decoder.push(frame);
        }
    }
    let rgba = start.elapsed() / pictures as u32;
    eprintln!("surface: {per:?} a 360x780 picture, RGBA {rgba:?}, over {pictures}");
    assert!(per.as_micros() < 4000, "{per:?} a picture");
}
