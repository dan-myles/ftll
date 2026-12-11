//! Agents' visuals (V1): the chart series palette, and FTLL's tokens as CSS custom properties.
//!
//! The commander renders an agent's HTML with Blitz (`ftll-visual`), which can't link Rune, so it
//! reads the tokens as text: [`css_tokens`] writes them, the files under
//! `crates/ftll-visual/assets/` hold what it wrote, and `tests/it/design.rs` fails when the two
//! differ (`FTLL_BLESS=1` rewrites them). One source, no dependency edge.
//!
//! **Series.** Four hues in a fixed order, built from FTLL's own tokens: `live` first (FTLL's
//! colour for work in motion; the brand's amber is "waiting on you" and is never a series), then
//! a pink that is no token's (it stands apart from the rest), then `ok`'s green and `merged`'s
//! violet. Each takes its token's hue at a lightness and chroma stepped for charts on `raised`.
//! Checked with the dataviz validator in both themes: every adjacent pair clears the CVD target
//! (worst ΔE 9.8 dark, 10.7 light) and the normal-vision floor (worst 26.6), every slot clears
//! 3:1, and the first three pass the all-pairs test, so a scatter carries three. Past four, a
//! chart folds the rest into "Other" in `ink3`.

use rune::{Color, oklch};

use super::{Theme, radius, space, text};

/// How many series a chart colours before it folds the rest into "Other".
pub const SERIES: usize = 4;
/// How many series a scatter colours: the slots that pass the all-pairs test.
pub const SCATTER_SERIES: usize = 3;
/// The one series hue that is no token's: a pink, between `merged` and `fail`.
const PINK: f32 = 355.0;

/// `c`'s OKLCH hue, in degrees.
pub fn hue(c: Color) -> f32 {
    let [_, a, b, _] = c.to_oklab();
    b.atan2(a).to_degrees().rem_euclid(360.0)
}

/// The series colours for `th`, in assignment order: `live`, pink, `ok`, `merged`, each at its
/// token's hue.
pub fn series(th: &Theme) -> [Color; SERIES] {
    // (lightness, chroma) per slot, stepped for each ground.
    let steps: [(f32, f32); SERIES] = if th.dark {
        [(0.70, 0.12), (0.59, 0.17), (0.67, 0.15), (0.64, 0.16)]
    } else {
        [(0.52, 0.12), (0.48, 0.19), (0.58, 0.13), (0.50, 0.17)]
    };
    let hues = [hue(th.live), PINK, hue(th.ok), hue(th.merged)];
    std::array::from_fn(|i| oklch(steps[i].0, steps[i].1, hues[i]))
}

/// Series `i`'s colour: its slot, or `ink3` ("Other") past the palette.
pub fn series_colour(th: &Theme, i: usize) -> Color {
    series(th).get(i).copied().unwrap_or(th.ink3)
}

/// `c` as CSS: `#rrggbb`, or `rgba(r, g, b, a)` when translucent.
pub fn css_colour(c: Color) -> String {
    use rune::theme::srgb_encode as encode;
    let b = |x: f32| (encode(x.clamp(0.0, 1.0)) * 255.0).round() as u8;
    if c.a >= 0.999 {
        format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
    } else {
        format!("rgba({}, {}, {}, {:.3})", b(c.r), b(c.g), b(c.b), c.a)
    }
}

/// FTLL's tokens for `th` as a `:root` block of CSS custom properties: the grounds, inks, lines
/// and status colours, the series, the type scale, radii and the space grid. A visual's ground
/// is `raised`: it sits in a card.
pub fn css_tokens(th: &Theme) -> String {
    let mut vars: Vec<(String, String)> = Vec::new();
    let mut colour = |name: &str, c: Color| vars.push((name.into(), css_colour(c)));
    colour("ground", th.raised);
    colour("well", th.well);
    colour("bubble", th.bubble);
    colour("line", th.line);
    colour("line-strong", th.line_strong);
    colour("ink", th.ink);
    colour("ink2", th.ink2);
    colour("ink3", th.ink3);
    colour("live", th.live);
    colour("ok", th.ok);
    colour("fail", th.fail);
    colour("ok-wash", th.ok.alpha(super::tint::WASH));
    colour("ok-edge", th.ok.alpha(super::tint::EDGE));
    colour("fail-wash", th.fail.alpha(super::tint::WASH));
    colour("fail-edge", th.fail.alpha(super::tint::EDGE));
    colour("live-wash", th.live.alpha(super::tint::WASH));
    colour("live-edge", th.live.alpha(super::tint::EDGE));
    for (i, c) in series(th).into_iter().enumerate() {
        colour(&format!("series-{}", i + 1), c);
    }
    colour("series-other", th.ink3);
    let px = |v: f32| format!("{v}px");
    for (name, style) in [
        ("ui", text::UI),
        ("read", text::READ),
        ("title", text::TITLE),
        ("figure", text::FIGURE),
        ("code", text::CODE),
        ("display", text::DISPLAY),
    ] {
        vars.push((format!("size-{name}"), px(style.size)));
        vars.push((format!("line-{name}"), px(style.line_height)));
        vars.push((format!("weight-{name}"), format!("{}", style.weight)));
        vars.push((format!("tracking-{name}"), px(style.tracking)));
    }
    for (name, r) in [
        ("chip", radius::CHIP),
        ("control", radius::CONTROL),
        ("card", radius::CARD),
    ] {
        vars.push((format!("radius-{name}"), px(r)));
    }
    for (i, s) in [space::X1, space::X2, space::X3, space::X4, space::X5, space::X6]
        .into_iter()
        .enumerate()
    {
        vars.push((format!("space-{}", i + 1), px(s)));
    }
    let mut out = format!(
        "/* Generated from ftll-design ({} theme) by theme::visual::css_tokens. Do not edit. */\n:root {{\n",
        if th.dark { "dark" } else { "light" }
    );
    for (name, value) in vars {
        out.push_str(&format!("  --{name}: {value};\n"));
    }
    out.push_str("}\n");
    out
}
