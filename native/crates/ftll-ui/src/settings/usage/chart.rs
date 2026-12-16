//! The provider table and the daily bars describe the same finished runs.
use ftll_design::theme::brand;
use ftll_protocol::usage::{Day, Spending};
use rune::{El, col, el, row};
use std::collections::BTreeMap;

use super::count;
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{Theme, glass, motion, radius, text};

#[derive(Default)]
struct Total {
    runs: u64,
    input: u64,
    output: u64,
    cost: f64,
}

impl Total {
    fn add(&mut self, model: &Spending) {
        self.runs = self.runs.saturating_add(model.runs);
        self.input = self.input.saturating_add(model.usage.input);
        self.output = self
            .output
            .saturating_add(model.usage.output)
            .saturating_add(model.usage.reasoning);
        self.cost += model.cost;
    }

    fn values(&self) -> [String; 4] {
        [
            count(self.runs),
            count(self.input),
            count(self.output),
            format!("${:.2}", self.cost),
        ]
    }
}

fn date(th: &Theme, day: &Day) -> String {
    let Ok(date) = day.date.parse::<jiff::civil::Date>() else {
        return day.date.clone();
    };
    match th.language {
        crate::theme::Language::English => date.strftime("%b %-d").to_string(),
        crate::theme::Language::Spanish => date.strftime("%-d/%-m").to_string(),
    }
}

fn bars(th: &Theme, days: &[Day]) -> El {
    let colors = brand::palette(th);
    let high = days
        .iter()
        .map(|d| d.input.saturating_add(d.output))
        .max()
        .unwrap_or_default()
        .max(1);
    let scale = 135. / high as f32;
    let gap = match days.len() {
        0..=15 => 10.,
        16..=30 => 6.,
        _ => 2.,
    };
    let chart = row()
        .justify_center()
        .key("usage-chart")
        .w_full()
        .h(139.)
        .border_sides(glass::BOTTOM, th.line)
        .gap(gap)
        .children(days.iter().map(|d| {
            let when = &d.date;
            let tip = localized!(
                th,
                "{when} · {} in · {} out",
                "{when} · {} de entrada · {} de salida",
                d.input,
                d.output
            );
            let mut bar = col()
                .key(format!("usage-day-{}", d.date))
                .role("img")
                .label(tip.clone())
                .help(tip)
                .grow(1.)
                .w(0.)
                .h(138.)
                .justify_end()
                .gap(3.);
            if days.len() == 1 {
                bar = bar.max_w(72.);
            }
            for (value, color) in [(d.output, colors.chart_3), (d.input, colors.live)] {
                if value > 0 {
                    bar = bar.child(
                        el().w_full()
                            .h(value as f32 * scale)
                            .radius(radius::CHART)
                            .fill(color),
                    );
                }
            }
            bar
        }));
    let label = |i: usize| text::line(th, date(th, &days[i]), brand::mono(12., 400., 18.)).color(th.ink2);
    let mut dates = row().w_full().justify_center().child(label(0));
    if days.len() > 1 {
        dates = dates
            .child(el().grow(1.))
            .child(label(days.len() / 2))
            .child(el().grow(1.))
            .child(label(days.len() - 1));
    }
    let key = |word: &str, color| {
        row()
            .gap(5.)
            .center_y()
            .child(el().size(7., 7.).fill(color))
            .child(text::line(th, word, brand::mono(12., 400., 18.)).color(th.ink2))
    };
    col()
        .key("usage-daily")
        .w_full()
        .gap(13.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.)
                .child(
                    text::line(
                        th,
                        localized!(th, "Tokens per day", "Tokens por día"),
                        brand::SECTION,
                    )
                    .grow(1.)
                    .help(localized!(
                        th,
                        "Runs count on the day they finish in your construct’s time zone.",
                        "Las ejecuciones cuentan el día que terminan en la zona horaria del constructo."
                    ))
                    .color(th.ink),
                )
                .child(key(th.tr("Input"), colors.live))
                .child(key(th.tr("Output"), colors.chart_3)),
        )
        .child(col().w_full().gap(14.).child(chart).child(dates))
}

pub(super) fn report(s: &State, th: &Theme, models: &[Spending], daily: &[Day]) -> Vec<El> {
    let mut total = Total::default();
    let mut providers = BTreeMap::<Option<&str>, Total>::new();
    for model in models {
        let id = model
            .model
            .as_deref()
            .and_then(|m| m.split_once('/'))
            .map(|(id, _)| id);
        providers.entry(id).or_default().add(model);
        total.add(model);
    }
    let runs = localized!(th, "Runs", "Ejecuciones");
    let labels = [
        runs.clone(),
        localized!(th, "Input tokens", "Tokens de entrada"),
        localized!(th, "Output tokens", "Tokens de salida"),
        localized!(th, "Estimated API cost", "Coste estimado de la API"),
    ];
    let stats = row()
        .key("usage-totals")
        .w_full()
        .py(20.)
        .gap(12.)
        .center_y()
        .flex_wrap()
        .border_sides([1., 0., 1., 0.], th.line)
        .children(
            labels
                .into_iter()
                .zip(total.values())
                .enumerate()
                .map(|(i, (label, value))| {
                    col()
                        .grow(1.)
                        .min_w(140.)
                        .w(0.)
                        .gap(3.)
                        .child(text::para(th, label, brand::geist(13., 400., 20.)).color(th.ink2))
                        .child(
                            text::line(th, value, text::RESULT_VALUE)
                                .key(format!("usage-total-{i}"))
                                .color(th.ink),
                        )
                }),
        );
    let mut out = vec![motion::screen(stats)];
    if !daily.is_empty() {
        out.push(motion::screen(bars(th, daily)));
    }
    let line = |name: String, values: [String; 4], header: bool| {
        let (style, color) = if header {
            (brand::geist(13., 400., 20.), th.ink2)
        } else {
            (brand::geist(14., 400., 22.), th.ink)
        };

        let table = row()
            .w_full()
            .center_y()
            .gap(15.)
            .min_h(if header { 42. } else { 44. })
            .child(
                text::para(th, name, style)
                    .color(color)
                    .grow(1.)
                    .min_w(130.)
                    .w(0.)
                    .wrap_anywhere(),
            )
            .children(
                values
                    .into_iter()
                    .zip([90., 130., 130., 110.])
                    .map(|(value, width)| text::para(th, value, style).color(color).w(width).wrap_anywhere()),
            );
        if header {
            table
        } else {
            table.border_sides(glass::TOP, th.line)
        }
    };
    let heading = line(
        th.tr("Provider").to_owned(),
        [
            runs,
            th.tr("Input").into(),
            th.tr("Output").into(),
            localized!(th, "Estimate", "Estimación"),
        ],
        true,
    );
    let mut providers = providers.into_iter().collect::<Vec<_>>();
    providers.sort_by_key(|(_, total)| std::cmp::Reverse(total.runs));
    let table = col()
        .key("usage-providers")
        .w_full()
        .child(heading)
        .children(providers.into_iter().map(|(id, total)| {
            let name = match id {
                None => th.tr("OpenCode default").to_owned(),
                Some("opencode") => "OpenCode".into(),
                Some(id) => crate::settings::accounts::provider_name(s, id),
            };
            line(name, total.values(), false)
        }));
    out.push(motion::screen(
        col().key("usage-provider-table").w_full().scroll_x().child(table),
    ));
    out
}
