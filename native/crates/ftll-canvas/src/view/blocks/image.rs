use ftll_design::theme::{brand, text};
use ftll_protocol::{
    canvas::{Node, Value},
    lane::BlobId,
};
use rune::{El, SurfaceFit, el};

use super::word;
use crate::view::Ctx;

pub(super) fn image(cx: &Ctx<'_>, node: &Node) -> El {
    let image = match node.props.get("blob") {
        Some(Value::Text(id)) => BlobId::parse(id).and_then(|id| cx.live.image(&id)),
        _ => None,
    };
    let frame = el().radius(brand::RADIUS_CARD).clip_rounded(brand::RADIUS_CARD);
    let Some(image) = image else {
        let p = brand::palette(cx.theme);
        return frame
            .fill(p.well)
            .border(1., p.border)
            .center()
            .child(text::line(cx.theme, "Image unavailable", text::CAPTION).color(p.muted_foreground));
    };
    // Even animated blobs are stills here. A private playhead leaves other
    // views of the same decoded image alone.
    let still = image.is_animated().then(|| {
        let control = rune::AnimationControl::new();
        control.pause();
        control.seek_frame(0);
        image.controlled(&control)
    });
    let pixels = still.as_ref().unwrap_or_else(|| image.pixels());
    let frame = frame.role("img");
    match word(node, "fit") {
        Some("cover") => frame.pixels_fit(pixels, SurfaceFit::Fill),
        Some("stretch") => frame.pixels(pixels),
        _ => frame.pixels_fit(pixels, SurfaceFit::Fit),
    }
}
