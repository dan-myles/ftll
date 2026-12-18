//! The stacked counts view for charts in the conversation.

pub use ftll_canvas::view::chart::view;
use rune::{El, col, el, row};

use crate::theme::{Theme, radius, text};

/// A pair of stacked counts can share the baseline and totals. Keep the full
/// axes and legend for measurements, missing values and explicit scale bounds.
pub(super) fn counts(th: &Theme, key: &str, spec: &ftll_chart::Spec, width: f32) -> Option<El> {
    use crate::theme::glass;
    use ftll_design::theme::brand::palette;

    let [lower, upper] = spec.series.as_slice() else {
        return None;
    };
    let categories = &spec.x.categories;
    let total_label = spec.y.label.as_deref()?;
    if spec.kind != ftll_chart::Kind::Bar
        || !spec.stacked
        || spec.y.unit.is_some()
        || spec.y.max.is_some()
        || spec.y.min.unwrap_or_default() != 0.
        || spec.height.is_some()
        || categories.len() < 3
        || width / (categories.len() as f32) < 18.
        || lower
            .values
            .iter()
            .chain(&upper.values)
            .any(|v| v.is_none_or(|n| n.fract() != 0.))
    {
        return None;
    }
    let pairs = lower
        .values
        .iter()
        .zip(&upper.values)
        .map(|(a, b)| (a.unwrap_or_default(), b.unwrap_or_default()));
    let peak = pairs.clone().map(|(a, b)| a + b).fold(0., f64::max);
    let a: f64 = lower.values.iter().flatten().sum();
    let b: f64 = upper.values.iter().flatten().sum();
    if peak == 0. || a + b > 2_f64.powi(f64::MANTISSA_DIGITS as i32) {
        return None;
    }
    let p = palette(th);
    let mut bars = row()
        .w_full()
        .h(139.)
        .gap(10.)
        .border_sides(glass::BOTTOM, p.border);
    for (label, (low, high)) in categories.iter().zip(pairs) {
        let help = format!("{label} · {} {low} · {} {high}", lower.name, upper.name);
        let height = |v: f64| (v / peak * 136.) as f32;
        bars = bars.child(
            col()
                .w(0.)
                .grow(1.)
                .h_full()
                .justify_end()
                .gap(3.)
                .label(help.clone())
                .help(help)
                .children((high > 0.).then(|| {
                    el().w_full()
                        .h(height(high))
                        .fill(p.chart_3)
                        .radius(radius::CHART)
                }))
                .children(
                    (low > 0.).then(|| el().w_full().h(height(low)).fill(p.live).radius(radius::CHART)),
                ),
        );
    }
    let mut labels = row().w_full().gap(12.);
    let mut totals = row()
        .key(format!("visual-totals-{key}"))
        .w_full()
        .gap(12.)
        .py(20.)
        .border_sides(glass::HORIZONTAL, p.border);
    for (i, (name, value)) in [(total_label, a + b), (&lower.name, a), (&upper.name, b)]
        .into_iter()
        .enumerate()
    {
        if i > 0 {
            labels = labels.child(el().grow(1.));
        }
        labels = labels.child(
            text::clipped(th, &categories[i * (categories.len() - 1) / 2], text::TURN_META)
                .color(p.muted_foreground)
                .shrink(),
        );
        let number = ftll_chart::layout::format(value, 1., None);
        totals = totals.child(
            col()
                .w(0.)
                .grow(1.)
                .gap(3.)
                .child(
                    text::clipped(th, name, text::TURN_DETAIL)
                        .color(p.muted_foreground)
                        .help(name.to_owned()),
                )
                .child(
                    text::clipped(th, &number, text::RESULT_VALUE)
                        .color(p.foreground)
                        .help(number),
                ),
        );
    }
    Some(
        col()
            .key(format!("chart-{key}"))
            .w_full()
            .gap(24.)
            .child(col().w_full().gap(14.).child(bars).child(labels))
            .child(totals),
    )
}
