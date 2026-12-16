//! Provider identifiers from LobeHub. The monochrome marks use the text colour.
use super::{Theme, brand};
use rune::{El, FillRule, Pixels, Shape, canvas, el};
use std::sync::OnceLock;

macro_rules! color_mark {
    ($name:literal) => {{
        static IMAGE: OnceLock<Pixels> = OnceLock::new();
        el().pixels(
            IMAGE.get_or_init(|| {
                brand::decode(include_bytes!(concat!("../../assets/providers/", $name, ".png")))
            }),
        )
    }};
}

pub fn mark(th: &Theme, id: &str, side: f32) -> Option<El> {
    let mono = |path: &str| {
        canvas(path.lines().fold(Shape::new().view_box(24., 24.), |shape, d| {
            shape.fill_svg_with(d, FillRule::EvenOdd, th.ink)
        }))
    };
    let icon = match id {
        "anthropic" => color_mark!("claude"),
        "google-antigravity" => color_mark!("antigravity"),
        "openai" | "codex" => mono(include_str!("../../assets/providers/openai.path")),
        "github-copilot" => mono(include_str!("../../assets/providers/githubcopilot.path")),
        "poe" => mono(include_str!("../../assets/providers/poe.path")),
        "opencode" => mono(include_str!("../../assets/providers/opencode.path")),
        _ => return None,
    };
    Some(icon.role("presentation").size(side, side))
}
