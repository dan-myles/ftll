//! The lookout above the lake. A separate wide composition keeps the dish and the
//! horizon recognisable at sidebar size. Both are embedded, each decoded once per appearance.
use super::{Texture, Theme, photo, space};
use rune::{El, Pixels, el};
pub const STRIP: f32 = 76.0;

/// A title over the clear sky. The optional texture never sits under a row of text.
pub fn masthead(th: &Theme, illustrated: bool) -> El {
    let show = illustrated && th.texture != Texture::Off;
    let height = if show { STRIP } else { super::size::BAR };
    let mut head = el().key("sidebar-brand").window_drag().w_full().h(height);
    if show {
        head = head.fill(th.panel).child(
            scene(th, true)
                .absolute(0.0, 0.0)
                .opacity(if th.texture == Texture::Quiet { 0.45 } else { 1.0 }),
        );
    }
    head.child(crate::parts::brand(th).absolute(space::X4, space::X4))
}

/// The foot of both illustrations is dark, including the day scene.
pub fn signature(th: &Theme, px: f32, reveal: f32) -> super::dither::Spec {
    let night = Theme::new(true);
    super::dither::Spec {
        lo: night.ink,
        hi: night.ink2,
        ..super::dither::Spec::mark(th, px, reveal)
    }
}

/// Keep the original aspect ratio of the sun and the dish. Crop the sky first in short windows.
pub fn cover(th: &Theme, w: f32, h: f32) -> El {
    let width = w.max(h * 480.0 / 680.0);
    let height = width * 680.0 / 480.0;
    scene(th, false)
        .absolute((w - width) * 0.5, h - height)
        .size(width, height)
}

fn scene(th: &Theme, strip: bool) -> El {
    use std::sync::OnceLock;
    static ART: [OnceLock<Pixels>; 4] = [const { OnceLock::new() }; 4];
    let p = ART[2 * usize::from(strip) + usize::from(th.dark)].get_or_init(|| {
        let data: &[u8] = match (th.dark, strip) {
            (true, false) => include_bytes!("../../assets/station/dark-art.png"),
            (false, false) => include_bytes!("../../assets/station/light-art.png"),
            (true, true) => include_bytes!("../../assets/station/dark-strip.png"),
            (false, true) => include_bytes!("../../assets/station/light-strip.png"),
        };
        let pic = photo::decode(data);
        let pixels = pic
            .rgb
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect();
        Pixels::from_rgba(pic.w as u32, pic.h as u32, pixels)
    });
    el().role("presentation").w_full().h_full().pixels(p)
}
