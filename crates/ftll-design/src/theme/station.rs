//! Setup shows a phase plot. The optional Lookout backdrop retains its illustrated masthead.
use super::{Texture, Theme, motion, space};
use rune::{Curve, Easing, El, Pixels, Shape, canvas, el};
pub const STRIP: f32 = 76.0;

/// A title over the clear sky. The optional texture never sits under a row of text.
pub fn masthead(th: &Theme, illustrated: bool) -> El {
    let show = illustrated && th.texture != Texture::Off;
    let height = if show { STRIP } else { super::size::BAR };
    let mut head = el().key("sidebar-brand").window_drag().w_full().h(height);
    if show {
        head = head.fill(th.panel).child(
            strip(th)
                .absolute(0.0, 0.0)
                .opacity(if th.texture == Texture::Quiet { 0.45 } else { 1.0 }),
        );
    }
    head.child(crate::parts::brand(th).absolute(space::X4, space::X4))
}

/// A family of fifty phase-shifted traces projected on a tilted plane.
/// The scan is stored as one alpha channel so both appearances use the same plate.
fn plot(th: &Theme) -> &'static Pixels {
    use std::sync::OnceLock;
    static PLATE: [OnceLock<Pixels>; 2] = [const { OnceLock::new() }; 2];
    PLATE[usize::from(th.dark)].get_or_init(|| {
        let data = include_bytes!("../../assets/station/phase.png");
        let decoder = png::Decoder::new(std::io::Cursor::new(data));
        let mut reader = decoder.read_info().expect("phase plot");
        let mut alpha = vec![0; reader.output_buffer_size().expect("bounded plot")];
        let info = reader.next_frame(&mut alpha).expect("complete plot");
        let ink = th.ink.premul_srgb(1.);
        let [r, g, b, _] = ink.map(|v| (v * 255.).round() as u8);
        let mut bytes = Vec::with_capacity(alpha.len() * 4);
        for a in alpha {
            bytes.extend_from_slice(&[r, g, b, a]);
        }
        Pixels::from_rgba(info.width, info.height, bytes)
    })
}

/// Crosshairs index the edges of the plate. Keep its aspect ratio through the panel transition.
pub fn cover(th: &Theme, w: f32, h: f32, approach: bool) -> El {
    let side = (w - 2. * space::X10).min(h - 4. * space::X10).max(1.);
    let mut grid = Shape::new();
    // Four registration marks and two mirrored scales leave the drawing clear.
    for x in [0., side] {
        for y in [0., side] {
            grid = grid
                .rect([x - 5., y - 0.5, 10., 1.], th.ink3)
                .rect([x - 0.5, y - 5., 1., 10.], th.ink3);
        }
    }
    for i in 1..40 {
        let x = (side * i as f32 / 40.).round();
        let length = if i % 5 == 0 { 7. } else { 3. };
        for y in [0., side - length] {
            grid = grid.rect([x - 0.5, y, 1., length], th.line_strong);
        }
    }
    let scan = el()
        .role("presentation")
        .pixels(plot(th))
        .key("phase-plot")
        .absolute(0., 0.)
        .size(side, side)
        .origin(0.5, 0.5)
        .rotate(if approach && !th.reduced_motion {
            -9.0_f32.to_radians()
        } else {
            0.
        })
        .rotate_motion(Curve::tween(motion::MARK_REVEAL, Easing::EASE_IN_OUT));
    el().absolute(0., 0.).size(w, h).fill(th.well).child(
        canvas(grid)
            .absolute((w - side) * 0.5, (h - side) * 0.5)
            .size(side, side)
            .child(scan),
    )
}

fn strip(th: &Theme) -> El {
    use std::sync::OnceLock;
    static ART: [OnceLock<Pixels>; 2] = [const { OnceLock::new() }; 2];
    let p = ART[usize::from(th.dark)].get_or_init(|| {
        let data: &[u8] = match th.dark {
            true => include_bytes!("../../assets/station/dark-strip.png"),
            false => include_bytes!("../../assets/station/light-strip.png"),
        };
        let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
        decoder.set_transformations(png::Transformations::ALPHA);
        let mut reader = decoder.read_info().expect("embedded Lookout PNG");
        let mut pixels = vec![0; reader.output_buffer_size().expect("bounded Lookout artwork")];
        let info = reader.next_frame(&mut pixels).expect("complete Lookout artwork");
        Pixels::from_rgba(info.width, info.height, pixels)
    });
    el().role("presentation").w_full().h_full().pixels(p)
}
