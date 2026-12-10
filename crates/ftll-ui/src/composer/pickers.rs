//! The toolbar under the field: attach, the thread's model, its effort (the model's variants) and
//! mode, a slot for the approvals unit's permission mode, the context window, and send. The model
//! picker is Cmd/Ctrl+Shift+M; the effort picker Cmd/Ctrl+Shift+E.

use ftll_protocol::composer::MAX_PROMPT_CHARS;
use ftll_protocol::{Command, InteractionMode, ModelInfo};
use rune::{Align, El, Key, KeyEvent, Side, TextEdit, Tx, col, row, text_input};

use super::input::{self, mod_key};
use super::prefs::FollowUp;
use crate::app::State;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Theme, glass, motion, radius, size, space, text};

#[derive(Debug, Clone, PartialEq)]
pub enum Picker {
    Model { search: Box<TextEdit>, selected: usize },
    Effort { selected: usize },
}

/// Models whose name, id or provider contains every word of `search`, in list order.
pub fn filter<'a>(models: &'a [ModelInfo], search: &str) -> Vec<&'a ModelInfo> {
    let words: Vec<String> = search.split_whitespace().map(str::to_lowercase).collect();
    models
        .iter()
        .filter(|m| {
            let hay = format!("{} {} {}", m.name, m.id, m.provider_name).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect()
}

/// `12k / 200k`, or just the tokens when the window is unknown.
pub fn usage_label(tokens: u64, window: Option<u64>) -> String {
    let short = |n: u64| {
        if n >= 1_000_000 {
            format!("{:.1}M", n as f64 / 1_000_000.0)
        } else if n >= 1_000 {
            format!("{}k", n / 1_000)
        } else {
            n.to_string()
        }
    };
    match window {
        Some(window) => format!("{} / {}", short(tokens), short(window)),
        None => format!("{} tokens", short(tokens)),
    }
}

impl State {
    /// The models the picker offers: what the project's machine lists, less providers turned off
    /// in Settings, plus models added there by hand (Settings and providers).
    fn picker_models(&self) -> Vec<ModelInfo> {
        let Some(project) = self.current_project() else {
            return Vec::new();
        };
        let Some(models) = self.composer.models.get(&project) else {
            return Vec::new();
        };
        let off = crate::settings::providers::disabled(self);
        let mut all: Vec<ModelInfo> = models
            .models
            .iter()
            .filter(|m| !off.contains(&m.provider))
            .cloned()
            .collect();
        for custom in crate::settings::providers::custom(self) {
            let id = format!("{}/{}", custom.provider, custom.id);
            if off.contains(&custom.provider) || all.iter().any(|m| m.id == id) {
                continue;
            }
            // With its provider's models, after them; a provider the machine doesn't list, last.
            let last = all.iter().rposition(|m| m.provider == custom.provider);
            let provider_name =
                last.map_or_else(|| custom.provider.clone(), |at| all[at].provider_name.clone());
            let at = last.map_or(all.len(), |at| at + 1);
            all.insert(
                at,
                ModelInfo {
                    id,
                    name: if custom.name.is_empty() {
                        custom.id
                    } else {
                        custom.name
                    },
                    provider: custom.provider,
                    provider_name,
                    variants: Vec::new(),
                    context: None,
                    images: false,
                },
            );
        }
        match &self.composer.picker {
            Some(Picker::Model { search, .. }) => filter(&all, &search.text).into_iter().cloned().collect(),
            _ => all,
        }
    }

    pub fn open_model_picker(&mut self) {
        if self.selected.is_none() {
            return;
        }
        self.load_catalog();
        let current = self.current_thread().and_then(|t| t.model.clone());
        let selected = self
            .picker_models()
            .iter()
            .position(|m| Some(&m.id) == current.as_ref())
            .unwrap_or(0);
        self.composer.picker = Some(Picker::Model {
            search: Box::default(),
            selected,
        });
    }

    pub fn open_effort_picker(&mut self) {
        let Some(model) = self.current_model() else { return };
        if model.variants.is_empty() {
            return;
        }
        let current = self.current_thread().and_then(|t| t.variant.clone());
        let selected = current
            .and_then(|v| model.variants.iter().position(|m| *m == v))
            .map_or(0, |at| at + 1);
        self.composer.picker = Some(Picker::Effort { selected });
    }

    fn configure(&mut self, model: Option<String>, variant: Option<String>, mode: InteractionMode) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        self.send(Command::ThreadConfigure {
            thread,
            model: model.clone(),
            variant: variant.clone(),
            mode,
        });
        let prefs = &mut self.composer.prefs;
        prefs.default_model = model;
        prefs.default_variant = variant;
        prefs.default_mode = mode;
        self.save_prefs();
    }

    pub fn choose_model(&mut self, id: String) {
        let Some(thread) = self.current_thread().cloned() else {
            return;
        };
        let variant = thread.variant.filter(|v| {
            self.picker_models()
                .iter()
                .any(|m| m.id == id && m.variants.contains(v))
        });
        self.composer.picker = None;
        self.configure(Some(id), variant, thread.mode);
    }

    /// `None` is the model's default effort.
    pub fn choose_effort(&mut self, variant: Option<String>) {
        let Some(thread) = self.current_thread().cloned() else {
            return;
        };
        let model = thread
            .model
            .clone()
            .or_else(|| self.current_model().map(|m| m.id.clone()));
        self.composer.picker = None;
        self.configure(model, variant, thread.mode);
    }

    pub fn toggle_mode(&mut self) {
        let Some(thread) = self.current_thread().cloned() else {
            return;
        };
        let mode = match thread.mode {
            InteractionMode::Default => InteractionMode::Plan,
            InteractionMode::Plan => InteractionMode::Default,
        };
        self.configure(thread.model, thread.variant, mode);
    }

    fn picker_rows(&self) -> usize {
        match &self.composer.picker {
            Some(Picker::Model { .. }) => self.picker_models().len(),
            Some(Picker::Effort { .. }) => self.current_model().map_or(0, |m| m.variants.len() + 1),
            None => 0,
        }
    }

    fn accept_picker(&mut self, at: usize) {
        match &self.composer.picker {
            Some(Picker::Model { .. }) => {
                if let Some(id) = self.picker_models().get(at).map(|m| m.id.clone()) {
                    self.choose_model(id);
                }
            }
            Some(Picker::Effort { .. }) => {
                let variant = match at {
                    0 => None,
                    at => self.current_model().and_then(|m| m.variants.get(at - 1).cloned()),
                };
                self.choose_effort(variant);
            }
            None => {}
        }
    }
}

/// Up, Down, Return and Escape in an open picker.
fn picker_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    let count = s.picker_rows();
    let selected = match &mut s.composer.picker {
        Some(Picker::Model { selected, .. } | Picker::Effort { selected }) => selected,
        None => return false,
    };
    match key.key {
        Key::Down if count > 0 => *selected = (*selected + 1) % count,
        Key::Up if count > 0 => *selected = (*selected + count - 1) % count,
        Key::Enter => {
            let at = *selected;
            s.accept_picker(at);
            tx.focus("composer-input", false);
        }
        Key::Escape => {
            s.composer.picker = None;
            tx.focus("composer-input", false);
        }
        _ => return false,
    }
    true
}

pub fn toolbar(s: &State, th: &Theme) -> El {
    let thread = s.current_thread();
    let model = s.current_model();
    let model_label = match (model, thread.and_then(|t| t.model.as_ref())) {
        (Some(model), _) => model.name.clone(),
        (None, Some(id)) => id.clone(),
        (None, None) => "Default model".into(),
    };
    // The chips (attach, model, effort, mode, access) shrink first: a long model name ends in an
    // ellipsis rather than pushing the actions out of the card.
    let model_chip = motion::hover(
        row()
            .key("model-chip")
            .role("button")
            .label(format!("Model: {model_label} ({}Shift+M)", mod_key()))
            .hit()
            .focusable(true)
            .min_h(size::PILL)
            .shrink()
            // In a narrow column (a swarm's chat) the name ends in an ellipsis, never in nothing.
            .min_w(space::X12 * 2.0)
            .px(space::X2)
            .gap(space::X1)
            .center_y()
            .radius(radius::CHIP),
        th.hover,
    )
    .child(
        text::clipped(th, model_label.clone(), text::UI)
            .color(th.ink2)
            .shrink(),
    )
    .child(parts::glyph_sized(parts::Glyph::Down, th.ink3, size::MARK))
    .on_press_tx(|s: &mut State, tx: &mut Tx| {
        s.open_model_picker();
        tx.focus("model-search", false);
    });
    let mut chips = row()
        .key("composer-chips")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(space::X1)
        .center_y()
        .child(super::attachments::attach_button(th))
        .child(model_chip);
    if model.is_some_and(|m| !m.variants.is_empty()) {
        let effort = thread
            .and_then(|t| t.variant.clone())
            .unwrap_or_else(|| "Default effort".into());
        chips = chips.child(
            super::chip(th, "effort-chip", &effort)
                .label(format!("Effort: {effort} ({}Shift+E)", mod_key()))
                .on_press(|s: &mut State| s.open_effort_picker()),
        );
    }
    let plan = thread.is_some_and(|t| t.mode == InteractionMode::Plan);
    chips = chips
        .child(
            super::chip(th, "mode-chip", if plan { "Plan" } else { "Build" })
                .label(if plan {
                    "Plan mode: reads and plans only"
                } else {
                    "Build mode: works on the code"
                })
                .on_press(|s: &mut State| s.toggle_mode()),
        )
        // Fleet UI: the machine it runs on, when that isn't home.
        .children(crate::machines::thread::chip(s, th));
    // Narrow (a swarm's chat beside a docked panel): the chips on a row of their own, and the
    // access chip, without its keys, beside the actions.
    let compact = s.composer.width > 0.0 && s.composer.width < size::MEASURE_MIN;
    // Approvals: the thread's runtime mode, the access chip, and its menu.
    let access = crate::approvals::picker(s, th, !compact);
    let mut bar = row().w_full().gap(space::X1).center_y();
    let mut above = None;
    if compact {
        above = Some(chips.w_full());
        bar = bar.child(access).child(row().grow(1.0));
    } else {
        bar = bar.child(chips.child(access));
    }
    bar = bar.children(crate::approvals::picker_menu(s, th));
    let length = input::length(s);
    if length > MAX_PROMPT_CHARS * 9 / 10 {
        let color = if input::too_long(s) { th.fail } else { th.ink3 };
        bar = bar.child(
            text::line(th, format!("{length} / {MAX_PROMPT_CHARS}"), text::FIGURE)
                .key("composer-length")
                .color(color)
                .px(space::X2),
        );
    }
    if let Some(usage) = s.thread().and_then(|v| v.usage).filter(|u| u.context_tokens > 0) {
        let window = usage.context_window.or(model.and_then(|m| m.context));
        let full = window.is_some_and(|w| usage.context_tokens * 10 > w * 8);
        bar = bar.child(
            text::line(th, usage_label(usage.context_tokens, window), text::FIGURE)
                .key("context-usage")
                .label("Context window used")
                .color(if full { th.fail } else { th.ink3 })
                .px(space::X2),
        );
    }
    let bar = bar.child(send_buttons(s, th));
    let toolbar = col()
        .key("composer-toolbar")
        .w_full()
        .px(space::X3)
        .pb(space::X3)
        .gap(space::X1);
    toolbar.children(above).child(bar)
}

fn send_buttons(s: &State, th: &Theme) -> El {
    let empty = s.composer.draft.text.trim().is_empty() && s.composer.attachments.is_empty();
    let blocked = empty || input::too_long(s) || s.composer.reading();
    if s.composer.editing.is_some() {
        return theme::button(th, "send", "Save", Tone::Primary)
            .disabled(empty)
            .on_press(|s: &mut State| s.send_message());
    }
    if !s.running() {
        return theme::button(th, "send", "Send", Tone::Primary)
            .disabled(blocked)
            .on_press(|s: &mut State| s.send_message());
    }
    // What Return does; the other is ⌘Return, as the field says, or ⌘K. One button, so the
    // toolbar fits a swarm's narrow chat.
    let default = match s.composer.prefs.follow_up {
        FollowUp::Queue => "Queue",
        FollowUp::Steer => "Steer",
    };
    row()
        .gap(space::X2)
        .child(
            theme::button(th, "send", default, Tone::Primary)
                .disabled(blocked)
                .on_press(|s: &mut State| s.send_message()),
        )
        .child(
            parts::send_button(th, true, false)
                .key("stop")
                .on_press(|s: &mut State| s.stop()),
        )
}

fn option_row(
    th: &Theme,
    key: String,
    selected: bool,
    label: String,
    detail: Option<String>,
    at: usize,
) -> El {
    let row = row()
        .key(key)
        .role("option")
        .w_full()
        .h(size::ROW)
        .px(space::X3)
        .gap(space::X3)
        .center_y()
        .radius(radius::CONTROL)
        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
            s.accept_picker(at);
            tx.focus("composer-input", false);
        })
        .child(text::line(th, label, text::UI).color(th.ink).grow(1.0))
        .children(detail.map(|d| text::line(th, d, text::UI).color(th.ink3)));
    if selected {
        glass::lit(th, row)
    } else {
        motion::hover(row, th.hover)
    }
}

/// The open picker, above its chip.
pub fn view(s: &State, th: &Theme) -> Option<El> {
    let picker = s.composer.picker.as_ref()?;
    let thread = s.current_thread()?;
    let mut list = col().key("picker-list").w_full().gap(1.0);
    let (anchor, header) = match picker {
        Picker::Model { search, selected } => {
            let models = s.picker_models();
            if s.current_project()
                .is_some_and(|p| !s.composer.models.contains_key(&p))
            {
                list = list.child(
                    text::line(th, "Loading models…", text::UI)
                        .color(th.ink3)
                        .padding(space::X2),
                );
            }
            let mut provider = None;
            for (at, model) in models.iter().enumerate() {
                if provider != Some(&model.provider_name) {
                    provider = Some(&model.provider_name);
                    list = list.child(row().px(space::X3).pt(space::X2).child(parts::label(
                        th,
                        model.provider_name.clone(),
                        th.ink3,
                    )));
                }
                let detail = (Some(&model.id) == thread.model.as_ref()).then(|| "current".to_owned());
                list = list.child(option_row(
                    th,
                    format!("model-{}", model.id),
                    at == *selected,
                    model.name.clone(),
                    detail,
                    at,
                ));
            }
            let field = text_input(search, th.text(text::UI))
                .key("model-search")
                .label("Search models")
                .placeholder("Search models", th.ink3)
                .color(th.ink)
                .single_line()
                .w_full()
                .px(space::X2)
                .py(space::X2)
                .on_edit_opt(|s: &mut State| match &mut s.composer.picker {
                    Some(Picker::Model { search, .. }) => Some(search.as_mut()),
                    _ => None,
                })
                .on_input_change(|s: &mut State, _| {
                    if let Some(Picker::Model { selected, .. }) = &mut s.composer.picker {
                        *selected = 0;
                    }
                })
                .on_input_key(picker_key);
            ("model-chip", Some(glass::well(th, field, radius::CONTROL)))
        }
        Picker::Effort { selected } => {
            let model = s.current_model()?;
            let options = std::iter::once(("Default".to_owned(), None))
                .chain(model.variants.iter().map(|v| (v.clone(), Some(v.clone()))));
            for (at, (label, value)) in options.enumerate() {
                let detail = (value == thread.variant).then(|| "current".to_owned());
                list = list.child(option_row(
                    th,
                    format!("effort-{label}"),
                    at == *selected,
                    label,
                    detail,
                    at,
                ));
            }
            ("effort-chip", None)
        }
    };
    Some(
        glass::submenu(th, col())
            .key("picker")
            .w(340.0)
            .max_h(420.0)
            .padding(space::X2)
            .gap(space::X2)
            .focusable(true)
            .on_key(picker_key)
            .anchored_fit(anchor, Side::Top, Align::Start, 6.0)
            .children(header)
            .child(
                col()
                    .w_full()
                    .shrink()
                    .min_h(0.0)
                    .scroll(rune::ScrollSpec { stick_bottom: false })
                    .child(list),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, name: &str) -> ModelInfo {
        ModelInfo {
            id: id.into(),
            name: name.into(),
            provider: "opencode".into(),
            provider_name: "OpenCode".into(),
            variants: Vec::new(),
            context: None,
            images: false,
        }
    }

    #[test]
    fn search_matches_every_word_anywhere() {
        let models = [
            model("opencode/big-pickle", "Big Pickle"),
            model("opencode/flash", "DeepSeek Flash"),
        ];
        let found: Vec<&str> = filter(&models, "deep fla")
            .iter()
            .map(|m| m.id.as_str())
            .collect();
        assert_eq!(found, ["opencode/flash"]);
        assert_eq!(filter(&models, "opencode").len(), 2);
    }

    #[test]
    fn usage_reads_short() {
        assert_eq!(usage_label(12_345, Some(200_000)), "12k / 200k");
        assert_eq!(usage_label(1_500_000, Some(4_000_000)), "1.5M / 4.0M");
        assert_eq!(usage_label(900, None), "900 tokens");
    }
}
