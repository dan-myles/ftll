//! Usage is a snapshot. The commander does the sums off the UI thread.
//! A price edit goes through the usual revision-checked settings command.

mod chart;

use super::view::{action_row, card};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{self, Theme, parts, parts::Tone, space, text};
use ftll_client::Update;
use ftll_design::theme::brand;
use ftll_protocol::settings::{self, Level};
use ftll_protocol::usage::{Day, PRICES, Price, Spending};
use ftll_protocol::{Command, ProjectId, Reply, RequestId};
use rune::{El, TextEdit, col, el, row, text_input};

const DAYS: [u8; 4] = [1, 7, 30, 90];

#[derive(Default)]
pub struct Dashboard {
    pub days: u8,
    pub models: Option<Vec<Spending>>,
    pub daily: Vec<Day>,
    pub project: Option<ProjectId>,
    pub edit: Option<Edit>,
    pub(super) pending: Option<RequestId>,
    error: Option<String>,
}

pub struct Edit {
    model: String,
    fields: [TextEdit; 4],
    custom: bool,
    choosing: bool,
    revision: u64,
}

fn prices(s: &State) -> Vec<Price> {
    s.settings
        .commander
        .as_ref()
        .and_then(|v| v.get(PRICES, &Level::Global))
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

fn saving(s: &State) -> bool {
    super::saving(s, PRICES, &Level::Global)
}

impl State {
    pub(super) fn open_usage(&mut self) {
        let days = self.settings.usage.days;
        self.load_usage(if days == 0 { 7 } else { days });
        let project = self
            .current_project()
            .or_else(|| self.store.shell.projects.first().map(|p| p.id.clone()));
        self.settings.usage.project = project.clone();
        if let Some(project) = project
            && self.outbox.is_some()
        {
            self.load_limits(project);
        }
    }

    pub(super) fn prices_saved(&mut self) {
        // A report already in flight may have read the old prices.
        self.settings.usage.pending = None;
        self.settings.usage.edit = None;
        self.load_usage(self.settings.usage.days);
    }

    pub(super) fn load_usage(&mut self, days: u8) {
        if self.settings.usage.days == days && self.settings.usage.pending.is_some() {
            return;
        }
        let request = self
            .outbox
            .as_ref()
            .map(|o| o.send(Command::Settings(settings::Command::Usage { days })));
        let data = &mut self.settings.usage;
        data.days = days;
        data.pending = request;
        data.error = None;
        data.models = None;
        data.daily.clear();
    }

    pub(super) fn usage_update(&mut self, update: &Update) {
        let data = &mut self.settings.usage;
        match update {
            Update::Replied {
                request,
                reply: Reply::Settings(settings::Reply::Usage { days, models, daily }),
            } if data.pending.as_ref() == Some(request) && *days == data.days => {
                data.models = Some(models.clone());
                data.daily.clone_from(daily);
                data.pending = None;
            }
            Update::Failed { request, error, .. } if data.pending.as_ref() == Some(request) => {
                data.pending = None;
                data.error = Some(error.message.clone());
            }
            _ => {}
        }
    }

    pub(super) fn edit_price(&mut self, model: &str) {
        let Some(revision) = self.settings.commander.as_ref().map(|v| v.rev) else {
            return;
        };
        if saving(self) {
            return;
        }
        let p = prices(self).into_iter().find(|p| p.model == model);
        let fields = p
            .as_ref()
            .map(|p| [p.input, p.output, p.cache_read, p.cache_write].map(|x| TextEdit::new(x.to_string())))
            .unwrap_or_default();
        self.settings.usage.edit = Some(Edit {
            model: model.into(),
            fields,
            custom: p.is_some(),
            choosing: false,
            revision,
        });
        self.settings.error = None;
    }

    pub(super) fn close_price(&mut self) {
        if self.settings.usage.edit.take().is_some() {
            self.settings.error = None;
        }
    }

    pub(super) fn save_price(&mut self, reset: bool) {
        if saving(self) {
            return;
        }
        let Some(edit) = &self.settings.usage.edit else {
            return;
        };
        if self
            .settings
            .commander
            .as_ref()
            .is_none_or(|v| v.rev != edit.revision)
        {
            self.settings.error = Some(localized!(
                self,
                "Settings changed. Reopen Custom prices to review the latest rates.",
                "Los ajustes cambiaron. Vuelve a abrir Precios personalizados para revisar las tarifas actuales."
            ));
            return;
        }
        let mut list = prices(self);
        list.retain(|p| p.model != edit.model);
        if !reset {
            let [input, output, cache_read, cache_write] = edit
                .fields
                .each_ref()
                .map(|edit| edit.text.trim().parse::<f64>().unwrap_or(f64::NAN));
            let p = Price {
                model: edit.model.clone(),
                input,
                output,
                cache_read,
                cache_write,
            };
            if !p.valid() {
                self.settings.error = Some(
                    self.tr("Enter all four rates in dollars per million tokens. Use 0 for a free rate.")
                        .into(),
                );
                return;
            }
            list.push(p);
        }
        self.set_setting(PRICES, (!list.is_empty()).then(|| serde_json::json!(list)));
    }
}

fn price_models(s: &State) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    s.settings
        .usage
        .models
        .iter()
        .flatten()
        .filter_map(|m| m.model.clone())
        .chain(prices(s).into_iter().map(|p| p.model))
        .filter(|model| settings::is_model(model) && seen.insert(model.clone()))
        .collect()
}

pub(super) fn editor(s: &State, th: &Theme, edit: &Edit, window: (f32, f32)) -> El {
    let busy = saving(s);
    let fields = [
        localized!(th, "Input per million tokens", "Entrada por millón de tokens"),
        localized!(th, "Output per million tokens", "Salida por millón de tokens"),
        th.tr("Cache read").to_owned(),
        th.tr("Cache write").to_owned(),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, name)| {
        col()
            .gap(space::X1)
            .child(text::para(th, &name, brand::geist(14., 500., 21.)).color(th.ink))
            .child(
                text_input(&edit.fields[i], th.text(text::UI))
                    .key(format!("price-{i}"))
                    .label(name)
                    .placeholder("0.00", th.ink3)
                    .single_line()
                    .w_full()
                    .color(th.ink)
                    .fill(th.well)
                    .radius(theme::radius::CONTROL)
                    .px(space::X3)
                    .py(space::X2)
                    .border(1.0, th.line_strong)
                    .disabled(busy)
                    .on_edit_opt(move |s: &mut State| Some(&mut s.settings.usage.edit.as_mut()?.fields[i]))
                    .on_submit(|s: &mut State, _| s.save_price(false)),
            )
    });
    let width = (window.0 - 96.).clamp(210., 464.);
    let mut fields = fields;
    let choices = edit.choosing.then(|| {
        theme::motion::unfold(
            col()
                .key("price-models")
                .w_full()
                .max_h(130.)
                .scroll(rune::ScrollSpec { stick_bottom: false })
                .children(price_models(s).into_iter().enumerate().map(|(i, model)| {
                    theme::button(th, &format!("price-model-{i}"), &model, Tone::Quiet)
                        .on_press(move |s: &mut State| s.edit_price(&model))
                })),
        )
    });
    let title = localized!(th, "Custom prices", "Precios personalizados");
    let details = localized!(
        th,
        "Estimates apply to completed runs. Prices are in US dollars per million tokens. Output includes reasoning.",
        "Las estimaciones se aplican a ejecuciones terminadas. Precios en dólares por millón de tokens. La salida incluye el razonamiento."
    );
    let picker = parts::picker(th, &edit.model)
        .key("price-model")
        .w_full()
        .min_h(42.)
        .disabled(busy)
        .focusable(true)
        .on_press(|s: &mut State| {
            if let Some(edit) = s.settings.usage.edit.as_mut() {
                edit.choosing = !edit.choosing;
            }
        });
    col()
        .key("price-editor")
        .role("dialog")
        .label(title.clone())
        .w(width)
        .gap(18.)
        .child(text::line(th, title, brand::geist(24., 480., 36.)).color(th.ink))
        .child(
            col()
                .gap(8.)
                .w_full()
                .child(text::line(th, th.tr("Model"), brand::geist(14., 500., 21.)).color(th.ink))
                .child(picker)
                .children(choices),
        )
        .children(fields.by_ref().take(2).map(|field| field.w_full()))
        .child(
            row()
                .w_full()
                .gap(12.)
                .children(fields.map(|field| field.w(0.).grow(1.).shrink())),
        )
        .child(text::para(th, details, brand::geist(14., 400., 21.)).color(th.ink2))
        .children(
            s.settings
                .error
                .as_ref()
                .map(|error| super::view::failure(th, "price-error", error)),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(space::X2)
                .children(edit.custom.then(|| {
                    theme::button(th, "price-reset", th.tr("Use reported cost"), Tone::Quiet)
                        .disabled(busy)
                        .on_press(|s: &mut State| s.save_price(true))
                }))
                .child(el().grow(1.0))
                .child(
                    theme::button(th, "price-cancel", th.tr("Cancel"), Tone::Quiet)
                        .disabled(busy)
                        .on_press(State::close_price),
                )
                .child(
                    theme::button(
                        th,
                        "price-save",
                        &if busy {
                            th.tr("Saving…").to_owned()
                        } else {
                            localized!(th, "Save prices", "Guardar precios")
                        },
                        Tone::Primary,
                    )
                    .disabled(busy)
                    .on_press(|s: &mut State| s.save_price(false)),
                ),
        )
}

fn count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1e6)
    } else if n >= 10_000 {
        format!("{:.1}k", n as f64 / 1e3)
    } else {
        n.to_string()
    }
}

fn limits(s: &State, th: &Theme) -> Option<El> {
    let project = s.settings.usage.project.as_ref()?;
    let projects = &s.store.shell.projects;
    let index = projects.iter().position(|p| p.id == *project)?;
    let mut rows = Vec::new();
    let picker = if projects.len() > 1 {
        let next = &projects[(index + 1) % projects.len()];
        let mut name = next.name.chars().take(24).collect::<String>();
        if name.len() < next.name.len() {
            name.push('…');
        }
        let next = next.id.clone();
        theme::button(
            th,
            "usage-next",
            &localized!(th, "Show limits for {name}", "Mostrar límites de {name}"),
            Tone::Quiet,
        )
        .on_press(move |s: &mut State| {
            s.settings.usage.project = Some(next.clone());
            s.load_limits(next.clone());
        })
    } else {
        el()
    };
    let known = s.composer.limits.get(project);
    let limits = known.and_then(|k| k.limits.as_ref());
    let about = match limits {
        Some(l) if !l.meters.is_empty() => l.account.as_str(),
        _ if known.is_none() => th.tr("Waiting for the project's machine."),
        _ => th.tr("No account limits available. Refresh to check again."),
    };
    rows.push(action_row(th, &projects[index].name, about, picker));
    if let Some(limits) = limits {
        for (i, m) in limits.meters.iter().enumerate() {
            let reset = m
                .resets_at
                .map(|at| {
                    localized!(
                        th,
                        "Resets {}",
                        "Se restablece {}",
                        crate::hub::automation::view::until(th, s.sidebar.now(), at)
                    )
                })
                .unwrap_or_default();
            rows.push(action_row(
                th,
                &m.label,
                &reset,
                row()
                    .center_y()
                    .gap(space::X3)
                    .child(
                        parts::progress(
                            th,
                            theme::dither::id::HOST + 1000 + i as u32,
                            m.percent / 100.0,
                            false,
                            0,
                        )
                        .w(3.0 * theme::size::METER)
                        .label(localized!(
                            th,
                            "{} · {:.0}% used",
                            "{} · {:.0}% utilizado",
                            m.label,
                            m.percent
                        )),
                    )
                    .child(
                        text::line(
                            th,
                            localized!(th, "{:.0}% used", "{:.0}% utilizado", m.percent),
                            text::UI_STRONG,
                        )
                        .color(th.ink),
                    ),
            ));
        }
    }
    Some(card(th, th.tr("Account limits"), rows))
}

pub fn page(s: &State, th: &Theme) -> Vec<El> {
    let data = &s.settings.usage;
    let i = DAYS.iter().position(|d| *d == data.days).unwrap_or(1);
    let first = price_models(s).into_iter().next();
    let header = row()
        .w_full()
        .gap(12.)
        .center_y()
        .flex_wrap()
        .child(
            col()
                .grow(1.)
                .min_w(180.)
                .gap(6.)
                .child(text::line(th, th.tr("Usage"), brand::PAGE_TITLE).color(th.ink))
                .child(
                    text::para(
                        th,
                        localized!(
                            th,
                            "Finished runs across all machines. Costs are estimates.",
                            "Ejecuciones terminadas en todos los equipos. Los costes son estimados."
                        ),
                        brand::geist(15., 400., 23.),
                    )
                    .color(th.ink2),
                ),
        )
        .child(
            theme::button(
                th,
                "usage-prices",
                &localized!(th, "Custom prices", "Precios personalizados"),
                Tone::Secondary,
            )
            .disabled(first.is_none() || s.settings.commander.is_none() || saving(s))
            .on_press(move |s: &mut State| {
                if let Some(model) = &first {
                    s.edit_price(model)
                }
            }),
        );
    let mut out = vec![
        header,
        row()
            .flex_wrap()
            .w_full()
            .center_y()
            .gap(space::X2)
            .child(parts::segmented_with(
                th,
                "usage-period",
                &[
                    th.tr("Today"),
                    th.tr("7 days"),
                    th.tr("30 days"),
                    th.tr("90 days"),
                ],
                i,
                |s: &mut State, i| s.load_usage(DAYS[i]),
            ))
            .child(el().grow(1.0))
            .child(
                theme::button(th, "usage-refresh", th.tr("Refresh"), Tone::Quiet)
                    .disabled(data.pending.is_some())
                    .on_press(|s: &mut State| {
                        s.load_usage(s.settings.usage.days);
                        if let Some(p) = s.settings.usage.project.clone() {
                            s.composer.limits.remove(&p);
                            s.load_limits(p);
                        }
                    }),
            ),
    ];
    if let Some(error) = &data.error {
        out.push(super::view::failure(th, "usage-error", error));
    } else if let Some(models) = &data.models {
        if !models.is_empty() {
            out.extend(chart::report(s, th, models, &data.daily));
        }
        let mut tokens = 0u64;
        let mut cached = 0u64;
        let mut prompt = 0u64;
        let mut rows = Vec::new();
        for (index, m) in models.iter().enumerate() {
            let u = m.usage;
            let cache = u.cache_read.saturating_add(u.cache_write);
            let output = u.output.saturating_add(u.reasoning);
            prompt = prompt.saturating_add(u.input).saturating_add(cache);
            cached = cached.saturating_add(u.cache_read);
            tokens = tokens
                .saturating_add(u.input)
                .saturating_add(output)
                .saturating_add(cache);
            let name = m.model.as_deref().unwrap_or(th.tr("OpenCode default"));
            let detail = localized!(
                th,
                "{} in · {} out · {} cache read · {} cache write",
                "{} de entrada · {} de salida · {} leídos de caché · {} escritos en caché",
                count(u.input),
                count(output),
                count(u.cache_read),
                count(u.cache_write)
            );
            let mut controls = row()
                .gap(space::X3)
                .center_y()
                .child(text::line(th, format!("${:.2}", m.cost), text::UI_STRONG).color(th.ink));
            if settings::is_model(name) {
                let model = name.to_owned();
                controls = controls.child(
                    theme::button(
                        th,
                        &format!("price-edit-{index}"),
                        if m.custom {
                            th.tr("Edit price")
                        } else {
                            th.tr("Set price")
                        },
                        Tone::Quiet,
                    )
                    .disabled(saving(s) || s.settings.commander.is_none())
                    .on_press(move |s: &mut State| s.edit_price(&model)),
                );
            }
            rows.push(action_row(th, name, &detail, controls));
        }
        let inactive = prices(s)
            .into_iter()
            .filter(|p| !models.iter().any(|m| m.model.as_ref() == Some(&p.model)))
            .enumerate()
            .map(|(i, p)| {
                let model = p.model.clone();
                action_row(
                    th,
                    &p.model,
                    th.tr("No usage in this period"),
                    theme::button(
                        th,
                        &format!("price-inactive-{i}"),
                        th.tr("Edit price"),
                        Tone::Quiet,
                    )
                    .disabled(saving(s))
                    .on_press(move |s: &mut State| s.edit_price(&model)),
                )
            })
            .collect::<Vec<_>>();
        if rows.is_empty() {
            out.push(
                text::para(
                    th,
                    th.tr("No finished runs reported usage in this period."),
                    text::READ,
                )
                .key("usage-empty")
                .color(th.ink2),
            );
        } else {
            let hit = if prompt == 0 {
                th.tr("No input").into()
            } else {
                localized!(
                    th,
                    "{:.0}% cache hits",
                    "{:.0}% de aciertos de caché",
                    cached as f64 * 100.0 / prompt as f64
                )
            };
            out.push(text::figure(th, format!("{} tokens · {hit}", count(tokens))).color(th.ink2));
            out.push(card(th, th.tr("By model"), rows));
        }
        if !inactive.is_empty() {
            out.push(card(th, th.tr("Other custom prices"), inactive));
        }
    } else {
        out.push(text::line(th, th.tr("Reading usage…"), text::UI).color(th.ink2));
    }
    out.extend(limits(s, th));
    out
}
