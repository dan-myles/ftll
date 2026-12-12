//! The lookout above the lake. A separate wide composition keeps the dish and the
//! horizon recognisable at sidebar size. Both are embedded, each decoded once per appearance.
use super::{Texture, Theme, motion, space};
use rune::{Curve, Easing, El, Pixels, el};
pub const STRIP: f32 = 76.0;

/// A title over the clear sky. The optional texture never sits under a row of text.
pub fn masthead(th: &Theme, illustrated: bool) -> El {
    let show = illustrated && th.texture != Texture::Off;
    let height = if show { STRIP } else { super::size::BAR };
    let mut head = el().key("sidebar-brand").window_drag().w_full().h(height);
    if show {
        head = head.fill(th.panel).child(
            scene(th, Layer::Strip)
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
pub fn cover(th: &Theme, w: f32, h: f32, approach: bool) -> El {
    // Both layers share the 480 × 680 source grid. Only the bowl and receiver
    // turn around the bearing at (150, 383). The mast stays on the ridge.
    let scale = (w / 480.0).max(h / 680.0);
    let (width, height) = (480.0 * scale, 680.0 * scale);
    let dish = scene(th, Layer::Dish)
        .key("lookout-dish")
        .absolute(80.0 * scale, 280.0 * scale)
        .size(144.0 * scale, 128.0 * scale)
        .origin(70.0 / 144.0, 103.0 / 128.0)
        .rotate(if approach && !th.reduced_motion {
            -9.0_f32.to_radians()
        } else {
            0.0
        })
        .rotate_motion(Curve::tween(motion::MARK_REVEAL, Easing::EASE_IN_OUT));
    scene(th, Layer::Lake)
        .absolute((w - width) * 0.5, h - height)
        .size(width, height)
        .child(dish)
}

#[derive(Clone, Copy)]
enum Layer {
    Lake,
    Dish,
    Strip,
}

fn scene(th: &Theme, layer: Layer) -> El {
    use std::sync::OnceLock;
    static ART: [OnceLock<Pixels>; 6] = [const { OnceLock::new() }; 6];
    let p = ART[2 * layer as usize + usize::from(th.dark)].get_or_init(|| {
        let data: &[u8] = match (th.dark, layer) {
            (true, Layer::Lake) => include_bytes!("../../assets/station/dark-art.png"),
            (false, Layer::Lake) => include_bytes!("../../assets/station/light-art.png"),
            (true, Layer::Dish) => include_bytes!("../../assets/station/dark-dish.png"),
            (false, Layer::Dish) => include_bytes!("../../assets/station/light-dish.png"),
            (true, Layer::Strip) => include_bytes!("../../assets/station/dark-strip.png"),
            (false, Layer::Strip) => include_bytes!("../../assets/station/light-strip.png"),
        };
        // The dish is transparent outside its silhouette. Expand the landscape
        // and strip to the same RGBA format once, before the first frame.
        let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
        decoder.set_transformations(png::Transformations::ALPHA);
        let mut reader = decoder.read_info().expect("embedded Lookout PNG");
        let mut pixels = vec![0; reader.output_buffer_size().expect("bounded Lookout artwork")];
        let info = reader.next_frame(&mut pixels).expect("complete Lookout artwork");
        Pixels::from_rgba(info.width, info.height, pixels)
    });
    el().role("presentation").w_full().h_full().pixels(p)
}
