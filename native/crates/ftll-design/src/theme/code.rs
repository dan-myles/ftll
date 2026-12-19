//! Code mode and the window controls shared with Construct.
use super::{Texture, Theme, brand, glass, size, swatch};
use rune::{Color, El, ImageFilter, Pixels, Shadow, el};
use std::sync::LazyLock;

pub const KEY: f32 = 44.;
pub const RAIL_WIDTH: f32 = 58.;
pub const KEY_RADIUS: f32 = 8.;
pub const GAP: f32 = 6.;

pub fn bar(th: &Theme) -> Color {
    if th.dark { swatch("#101215") } else { th.panel }
}

pub fn selected(th: &Theme) -> (Color, Color, Color) {
    if th.dark {
        (swatch("#48352A"), swatch("#77523D"), swatch("#F1B28B"))
    } else {
        (swatch("#F5E2D5"), swatch("#C2977B"), swatch("#843E1D"))
    }
}

pub fn frost(th: &Theme, e: El, lights: bool) -> El {
    let (fill, edge, r, blur, opacity) = if lights {
        ("#171B21", "#3B4149", 20., 26., 0.76)
    } else {
        ("#1C2026", "#3C424B", 12., 24., 0.65)
    };
    let (fill, edge) = if th.dark {
        (swatch(fill), swatch(edge))
    } else {
        (th.raised, th.line_strong)
    };
    let e = e.radius(r).border(1., edge).box_shadow(Shadow {
        y: if lights { 12. } else { 10. },
        blur: if lights { 34. } else { 28. },
        color: th.shadow.alpha(if th.dark { 0.25 } else { 0.11 }),
        ..Default::default()
    });
    if th.solid {
        e.fill(fill)
    } else {
        e.fill(fill.alpha(opacity)).backdrop_blur(blur)
    }
}

pub fn channel(th: &Theme) -> El {
    static DITHER: LazyLock<Pixels> =
        LazyLock::new(|| brand::decode(include_bytes!("../../assets/brand/code-channel.png")));
    let e = el()
        .w(size::RAIL)
        .h_full()
        .border_sides(glass::RIGHT, th.line)
        .fill(if th.dark { swatch("#0F1114") } else { th.panel });
    if th.solid || th.texture == Texture::Off {
        return e;
    }
    e.child(
        el().w_full()
            .h_full()
            .pixels(&DITHER)
            .image_filter(ImageFilter::Nearest),
    )
}

pub const ACTIVE_ROW: f32 = 59.;
pub const ROW_PITCH: f32 = 64.;

pub fn row_fill(th: &Theme) -> Color {
    if th.dark {
        swatch("#292624")
    } else {
        swatch("#EADDD3")
    }
}

pub fn branch(th: &Theme) -> Color {
    if th.dark {
        swatch("#C49D84")
    } else {
        swatch("#804326")
    }
}

pub fn activity(th: &Theme) -> El {
    let color = brand::palette(th).sage;
    rune::row()
        .size(16., 16.)
        .items_end()
        .gap(2.)
        .children([5., 10., 7., 14.].map(|height| el().w(2.).h(height).fill(color)))
}

/// Waiting on a command, inset in the transcript.
pub fn approval(th: &Theme, card: El) -> El {
    let (fill, edge) = if th.dark {
        (swatch("#1B1918"), swatch("#734F38"))
    } else {
        (swatch("#FCF3EC"), swatch("#C3977B"))
    };
    card.px(16.)
        .pt(13.)
        .pb(17.)
        .radius(10.)
        .fill(fill)
        .border(1., edge)
}

pub const INSPECTOR: f32 = 540.;

pub fn tab(th: &Theme, key: &str, name: &str, glyph: &'static rune::Icon, named: bool, selected: bool) -> El {
    use super::{icon, motion, text};
    let ink = if selected { th.ink } else { th.ink3 };
    let button = rune::row()
        .key(format!("panel-tab-{key}"))
        .role("tab")
        .label(name.to_owned())
        .help(name.to_owned())
        .a11y_selected(selected)
        .focusable(true)
        .hit()
        .h_full()
        .px(if named { 10. } else { 6. })
        .gap(7.)
        .center_y()
        .child(icon::small(glyph, ink))
        .children(named.then(|| text::line(th, name, brand::geist(13., 450., 20.)).color(ink)));
    if selected {
        button.border_sides([0., 0., 2., 0.], brand::palette(th).copper)
    } else {
        motion::hover(button, th.hover)
    }
}
