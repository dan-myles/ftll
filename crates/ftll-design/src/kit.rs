//! The rune-kit bridge: rune-kit's components, drawn in FTLL's tokens.
//!
//! [`kit`] maps every `Kit` token onto a [`Theme`] role: radii onto the scale, elevations onto
//! `lift`, overlay surfaces onto the `Float` glass with its blur, buttons onto the control radius, type onto
//! Space Grotesk, springs onto the motion classes. [`markdown`] does the same for Markdown, code fences
//! and diffs. Views take both from here and never start from `Kit::neutral`.
//!
//! Colour stays meaningful through the bridge: the kit's accent (links, checks, focus, the
//! selected item) is ink, not a hue, because blue means "working" and amber means "waiting".

use rune::Color;
use rune::row;
use rune_kit::diff::{DiffLook, DiffState, DiffView, FoldRow};

use crate::parts::{Glyph, glyph_sized};
use crate::theme::text::{clipped, line};
use rune_kit::syntax::{Syntax, SyntaxTheme};
use rune_kit::{
    ButtonMetrics, BySize, DialogMetrics, Elevation, FieldMetrics, IconButtonMetrics, KeybindMetrics, Kit,
    MarkdownStyle, Metrics, Motion, Palette, PopupBackdrop, PopupRowMetrics, Radius, StateColors, TextRoles,
    Type,
};

use crate::theme::elevation::{Lift, shadows};
use crate::theme::syntax::syntax;
use crate::theme::{Theme, blur, motion, over, radius, size, space, text, tint};

/// The kit tokens for `th`. Cheap enough to build per view; cache it per theme if a view builds
/// many kit components. rune-kit's `Dialog` fills with `layer_01` and can't blur, so that surface
/// is the Float tint made opaque over the ground; [`crate::parts::dialog`] is the blurring one.
pub fn kit(th: &Theme) -> Kit {
    let state = |c: Color| StateColors {
        bg: c.alpha(tint::WASH),
        fg: c,
        border: c.alpha(tint::EDGE),
        icon: c,
    };
    let quiet = StateColors {
        bg: th.select,
        fg: th.ink2,
        border: th.press,
        icon: th.ink2,
    };
    let focus = th.ink.alpha(tint::FOCUS);
    let c = Palette {
        page: th.base,
        bg_base: th.well,
        bg_deep: th.base,
        layer_01: over(th.float, th.base),
        layer_02: th.select,
        layer_03: th.press,
        layer_04: th.ink3,
        bg_inverse: th.action,
        bg_contrast: th.action,
        bg_button_neutral: th.select,
        bg_icon_button_contrast: th.action,
        bg_accent: th.action,
        submit_highlight: th.line_strong,
        submit_hover: th.on_action.alpha(tint::ON_ACTION_HOVER),
        submit_fg: th.on_action,
        submit_icon: th.on_action,
        text_base: th.ink,
        text_muted: th.ink2,
        text_faint: th.ink3,
        text_inverse: th.on_action,
        text_contrast: th.on_action,
        text_accent: th.ink,
        icon_base: th.ink,
        icon_muted: th.ink2,
        icon_faint: th.ink3,
        icon_inverse: th.on_action,
        icon_contrast: th.on_action,
        icon_accent: th.ink,
        border_muted: th.line,
        border_base: th.line_strong,
        border_strong: th.ink3,
        border_focus: focus,
        hover: th.hover,
        pressed: th.press,
        contrast_hover: th.on_action.alpha(tint::ON_ACTION_HOVER),
        contrast_pressed: th.on_action.alpha(tint::ON_ACTION_PRESS),
        scrim: th.scrim,
        depth_top: th.line_strong,
        depth_bottom: th.line,
        white: if th.dark { th.action } else { th.raised },
        black: if th.dark { th.on_action } else { th.ink },
        knob: if th.dark { th.ink } else { th.raised },
        knob_on: if th.dark { th.ink } else { th.raised },
        success: state(th.ok),
        warning: state(th.signal),
        danger: state(th.fail),
        info: quiet,
        surface_base: th.select,
        surface_weak: th.hover,
        surface_hover: th.hover,
        surface_raised: th.raised,
        surface_raised_base: th.raised,
        surface_raised_hover: over(th.hover, th.raised),
        surface_float: th.float,
        surface_disabled: th.hover,
        border_weak: th.line,
        border_hover: th.line_strong,
        border_active: focus,
        border_disabled: th.hover,
        text_strong: th.ink,
        text_weak: th.ink2,
        text_invert_strong: th.on_action,
        icon_weaker: th.ink3,
        std_border: th.line,
        std_icon: th.ink2,
        std_icon_invert: th.on_action,
        std_icon_strong: th.ink,
        std_text: th.ink,
    };
    let with_rim = |lift| {
        let mut layers = vec![crate::theme::elevation::rim(th)];
        layers.extend(shadows(th, lift));
        layers
    };
    let mut elevation = Elevation::default();
    elevation.raised = with_rim(Lift::One);
    elevation.floating = with_rim(Lift::Three);
    elevation.overlay = with_rim(Lift::Three);
    elevation.md = shadows(th, Lift::Two);
    elevation.knob = shadows(th, Lift::One);
    let ty = Type {
        ui: text::UI,
        ui_medium: text::UI_STRONG,
        ui_compact: text::UI,
        small: text::UI,
        small_medium: text::UI_STRONG,
        body: text::READ,
        body_medium: text::READ_STRONG,
        text_small: text::UI,
        text_small_medium: text::UI_STRONG,
        text_xsmall: text::UI,
        text_xsmall_medium: text::UI_STRONG,
        mono: text::CODE,
    };
    let button = |height: f32, padding_x: f32| ButtonMetrics {
        height,
        padding_x,
        radius: radius::CONTROL,
        icon: size::GLYPH,
    };
    let icon_button = |size: f32| IconButtonMetrics {
        size,
        radius: radius::CONTROL,
        icon: crate::theme::size::GLYPH,
    };
    let mut k = Kit {
        dark: th.dark,
        c,
        elevation,
        glyph: rune_kit::glyphs::DEFAULT,
        ty,
        radius: Radius {
            xs: radius::CHIP,
            sm: radius::CHIP,
            md: radius::CONTROL,
            lg: radius::CARD,
            xl: radius::FLOAT,
        },
        motion: Motion {
            control: motion::SNAP,
            overlay: motion::FLOAT_IN,
            disclosure: motion::SETTLE,
            hover: Some((motion::HAND.into(), motion::HAND.into())),
            press: Some((motion::HAND.into(), motion::PRESS.into())),
        },
        blend_over: None,
        ring: None,
        invalid_text: false,
        segments_fit_labels: false,
        popover_escape: true,
        forced: None,
        metrics: Metrics::default(),
        roles: TextRoles {
            meta: Some(th.ink3),
            link: Some(th.ink),
            code: Some(th.ink),
            added: Some(th.ok),
            removed: Some(th.fail),
            error: Some(th.fail),
        },
    };
    k.metrics.button = Some(BySize {
        mini: button(size::CHIP, space::X2),
        small: button(size::PILL, space::X3),
        regular: button(size::CONTROL, space::X3 + 2.0),
        large: button(size::CONTROL, space::X3 + 2.0),
        extra_large: button(size::CONTROL_LG, space::X5),
    });
    k.metrics.icon_button = Some(BySize {
        mini: icon_button(size::CHIP),
        small: icon_button(size::PILL),
        regular: icon_button(size::CONTROL),
        large: icon_button(size::CONTROL),
        extra_large: icon_button(size::FIELD),
    });
    k.metrics.field = Some(FieldMetrics {
        height: size::FIELD,
        large_height: size::FIELD,
        padding_x: space::X3,
        radius: radius::CONTROL,
        focus_width: 2.0,
        focus_offset: 2.0,
    });
    k.metrics.keybind = Some(KeybindMetrics {
        height: size::KEY_CAP,
        padding_x: 5.0,
        radius: radius::CHIP,
        border_width: 1.0,
        border_color: th.line_strong,
        label: text::FIGURE,
    });
    k.metrics.dialog = Some(DialogMetrics {
        radius: radius::FLOAT,
        padding: space::X5,
        title: Some(text::TITLE),
    });
    k.metrics.popup_row = Some(PopupRowMetrics {
        height: size::ROW,
        radius: radius::CONTROL,
    });
    let sigma = if th.blur { blur::FLOAT } else { 0.0 };
    k.metrics.popup_backdrop = Some(PopupBackdrop::tinted(sigma, th.float));
    k.with_text_scale(th.text_scale)
}

/// Markdown, code fences and diffs in the transcript: `READ` prose capped at the prose measure,
/// `TITLE` for h1 and h2, `READ_STRONG` for h3 and bold, code in a `well`, syntax from
/// [`crate::theme::syntax`].
pub fn markdown(th: &Theme) -> MarkdownStyle {
    let k = kit(th);
    let theme = syntax_theme(th, &k);
    MarkdownStyle::from_kit(&k)
        .text(th.ink)
        .muted(th.ink2)
        .link(th.ink)
        .link_underline(th.ink3)
        .inline_code_bg(th.select)
        .inline_code_text(th.ink)
        .inline_code_font(text::CODE.size / text::READ.size, 400.0)
        .code_block(th.well, th.line)
        .code_block_font(th.text(text::CODE))
        .code_block_radius(radius::CONTROL)
        .code_block_padding(space::X3, space::X3)
        .quote(th.line_strong, 2.0, space::X3, th.ink2)
        .rule(th.line)
        // Tables are hairline rules on the ground, as a web page's: rune-kit's outlined table
        // rounds its frame at 6 pt, off the radius scale.
        .table_outline(None)
        .table_rules(th.line)
        .body_font(th.text(text::READ))
        .heading_font(1, th.text(text::TITLE))
        .heading_font(2, th.text(text::TITLE))
        .heading_font(3, th.text(text::READ_STRONG))
        .heading_font(4, th.text(text::READ_STRONG))
        .strong_weight(text::READ_STRONG.weight)
        .paragraph_margin(0.0, space::X3)
        .prose_width(size::PROSE)
        .text_width(size::MEASURE)
        .diff(th.add_bg, th.del_bg)
        .diff_text(th.ink, th.ink)
        .diff_hunk(th.ink3)
        .selection(th.text_select)
        .syntax_theme(theme)
}

/// Code colours with no hue of their own: every token kind takes an ink, or a status colour
/// mixed toward ink (DESIGN.md section 3.1, "Syntax").
pub fn syntax_theme(th: &Theme, k: &Kit) -> SyntaxTheme {
    let s = syntax(th);
    [
        (Syntax::Keyword, s.keyword),
        (Syntax::String, s.string),
        (Syntax::Number, s.number),
        (Syntax::Comment, s.comment),
        (Syntax::Type, s.type_),
        (Syntax::Function, th.ink),
        (Syntax::Property, th.ink),
        (Syntax::Punctuation, s.plain),
        (Syntax::Inserted, th.ok),
        (Syntax::Deleted, th.fail),
        (Syntax::Parameter, th.ink),
        (Syntax::Heading, th.ink),
        (Syntax::Link, th.ink),
        (Syntax::Operator, s.plain),
        (Syntax::Regex, s.string),
        (Syntax::Attribute, s.type_),
        (Syntax::Variable, th.ink),
    ]
    .into_iter()
    .fold(SyntaxTheme::from_kit(k), |t, (kind, c)| t.with(kind, c))
    .with_weight(Syntax::Keyword, text::UI_STRONG.weight)
}

/// Diffs in the right panel and in tool output: line washes in `add_bg` and `del_bg`, numbers in
/// `ink3`, counts in `ok` and `fail`, headers on the select fill, code in `CODE`. No bar down a
/// changed line's edge.
pub fn diff_look(th: &Theme) -> DiffLook {
    let k = kit(th);
    DiffLook::from_kit(&k)
        .bg(Color::TRANSPARENT)
        .text(th.ink)
        .muted(th.ink2)
        .faint(th.ink3)
        .border(th.line)
        .header(th.base)
        .hover(th.hover)
        .added(th.add_bg, th.add_bg, th.ok.alpha(tint::CHANGED_WORDS))
        .added_bar(Color::TRANSPARENT)
        .added_number(th.ink3)
        .added_count(th.ok)
        .removed(th.del_bg, th.del_bg, th.fail.alpha(tint::CHANGED_WORDS))
        .removed_bar(Color::TRANSPARENT)
        .removed_number(th.ink3)
        .removed_count(th.fail)
        .gap(th.well)
        .separator(th.line)
        .empty(th.well)
        .selected(th.select, th.select)
        .selection(th.select)
        .accent(th.select, th.ink)
}

/// A `DiffView` of the `DiffState` that `get` and `get_mut` reach, drawn in the diff look, the
/// FTLL syntax colours and `CODE`, with FTLL's own file header (rune-kit's draws its counts at a
/// fixed 12 pt, off the type scale, as does its summary fold row; the line-info fold row uses the
/// code size).
pub fn diff_view<S: 'static>(
    th: &Theme,
    key: &str,
    get: fn(&S) -> &DiffState,
    get_mut: fn(&mut S) -> &mut DiffState,
) -> DiffView<S> {
    let header_th = *th;
    let view = DiffView::new(get, get_mut);
    let view = match th.language {
        crate::theme::Language::English => view,
        crate::theme::Language::Spanish => view.labels(spanish_diff),
    };
    view.key(key.to_string())
        .look(diff_look(th))
        .syntax_theme(syntax_theme(th, &kit(th)))
        .code_font(th.text(text::CODE))
        .fold_row(FoldRow::LineInfo)
        .file_header(move |s: &S, file, collapsed| {
            let th = &header_th;
            let f = &get(s).files()[file];
            row()
                .w_full()
                .h_full()
                .px(space::X3)
                .gap(space::X2)
                .center_y()
                .hit()
                .on_press(move |s: &mut S| get_mut(s).set_collapsed(file, !collapsed))
                .child(glyph_sized(
                    if collapsed { Glyph::Chevron } else { Glyph::Down },
                    th.ink3,
                    size::MARK,
                ))
                .child(clipped(th, f.path(), text::CODE).color(th.ink).grow(1.0))
                .child(line(th, format!("+{}", f.additions()), text::CODE).color(th.ok))
                .child(line(th, format!("−{}", f.deletions()), text::CODE).color(th.fail))
        })
}

fn spanish_diff(label: rune_kit::diff::DiffLabel<'_>) -> Option<String> {
    use rune_kit::diff::{DiffLabel as D, FileStatus, LineKind};
    let unchanged = |n| match n {
        1 => "1 línea sin cambios".to_owned(),
        _ => format!("{n} líneas sin cambios"),
    };
    Some(match label {
        D::List => "Cambios".into(),
        D::Line { kind, number, text } => {
            let kind = match kind {
                LineKind::Added => "añadida",
                LineKind::Removed => "eliminada",
                LineKind::Context => "sin cambios",
            };
            format!("Línea {number} {kind}: {text}")
        }
        D::CommentLine => "Comentar esta línea".into(),
        D::NoNewlineAtEndOfFile => "Falta el salto de línea al final del archivo".into(),
        D::UnchangedLines(n) | D::UnmodifiedLines(n) => unchanged(n),
        D::UnchangedLinesBefore { count, header } => format!("{}, luego {header}", unchanged(count)),
        D::ShowHiddenLines(1) => "Mostrar 1 línea oculta".into(),
        D::ShowHiddenLines(n) => format!("Mostrar {n} líneas ocultas"),
        D::ShowMoreLinesAbove(1) => "Mostrar 1 línea más arriba".into(),
        D::ShowMoreLinesAbove(n) => format!("Mostrar {n} líneas más arriba"),
        D::ShowMoreLinesBelow(1) => "Mostrar 1 línea más abajo".into(),
        D::ShowMoreLinesBelow(n) => format!("Mostrar {n} líneas más abajo"),
        D::ShowAllLines(1) => "Mostrar la línea".into(),
        D::ShowAllLines(n) => format!("Mostrar las {n} líneas"),
        D::ExpandFile => "Expandir archivo".into(),
        D::CollapseFile => "Contraer archivo".into(),
        D::FileStatus(status) => match status {
            FileStatus::Added => "Añadido",
            FileStatus::Deleted => "Eliminado",
            FileStatus::Renamed => "Renombrado",
            FileStatus::Copied => "Copiado",
            FileStatus::Modified => "Modificado",
        }
        .into(),
        D::FileSummary {
            path,
            renamed_from,
            additions,
            deletions,
        } => {
            let from = renamed_from
                .map(|old| format!(", antes {old}"))
                .unwrap_or_default();
            format!("{path}{from}, líneas añadidas: {additions}, eliminadas: {deletions}")
        }
        D::BinaryFile => "No se muestra el archivo binario".into(),
        D::MovedWithoutChanges => "Archivo trasladado sin cambios".into(),
        D::ModeChanged => "Se ha cambiado el modo del archivo".into(),
        D::EmptyFile => "Archivo vacío".into(),
        D::NoChanges => "Sin cambios".into(),
        _ => return None,
    })
}
