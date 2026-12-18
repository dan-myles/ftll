//! The toolbar under the field: attach, the thread's model, its effort (the model's variants), a
//! slot for the approvals unit's permission mode, the context window, and send. The model
//! picker is Cmd/Ctrl+Shift+M; the effort picker Cmd/Ctrl+Shift+E.

use std::borrow::Cow;

use crate::i18n::Translate;
use ftll_design::theme::brand;
use ftll_protocol::composer::MAX_PROMPT_CHARS;
use ftll_protocol::{Command, ModelInfo};
use rune::{Align, El, Key, KeyEvent, Side, TextEdit, Tx, col, row, text_input};

use super::input::{self, mod_key};
use super::prefs::FollowUp;
use crate::app::State;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Theme, glass, icon, motion, radius, size, space, text};

#[derive(Debug, Clone, PartialEq)]
pub enum Picker {
    Model { search: Box<TextEdit>, selected: usize },
    Effort { selected: usize },
    Login { selected: usize },
}

/// Match every word anywhere in the name, id or provider, preserving list order.
fn model_filter(search: &str) -> impl Fn(&ModelInfo) -> bool {
    let words: Vec<String> = search.split_whitespace().map(str::to_lowercase).collect();
    move |m| {
        if words.is_empty() {
            return true;
        }
        let hay = format!("{} {} {}", m.name, m.id, m.provider_name).to_lowercase();
        words.iter().all(|w| hay.contains(w.as_str()))
    }
}

/// `12.3k of 200k`, or just the tokens when the window is unknown.
pub(crate) fn usage_label(th: &Theme, tokens: u64, window: Option<u64>) -> String {
    use crate::hub::overview::tokens as short;
    match window.filter(|n| *n > 0) {
        Some(window) => localized!(th, "{} of {}", "{} de {}", short(tokens), short(window)),
        None => format!("{} tokens", short(tokens)),
    }
}

impl State {
    /// The models the picker offers: what the project's machine lists, less providers turned off
    /// in Settings, plus models added there by hand (Settings and providers).
    pub(super) fn picker_models(&self) -> Cow<'_, [ModelInfo]> {
        let Some(project) = self.current_project() else {
            return Cow::Borrowed(&[]);
        };
        let Some(models) = self.composer.models.get(&project) else {
            return Cow::Borrowed(&[]);
        };
        let off = crate::settings::providers::disabled(self);
        let custom_models = crate::settings::providers::custom(self);
        let search = match &self.composer.picker {
            Some(Picker::Model { search, .. }) => search.text.trim(),
            _ => "",
        };
        // Mentions and arrow keys can read the catalog without copying every model and variant.
        if off.is_empty() && custom_models.is_empty() && search.is_empty() {
            return Cow::Borrowed(&models.models);
        }
        let mut all: Vec<ModelInfo> = models
            .models
            .iter()
            .filter(|m| !off.contains(&m.provider))
            .cloned()
            .collect();
        for custom in custom_models {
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
        if !search.is_empty() {
            all.retain(model_filter(search));
        }
        Cow::Owned(all)
    }

    pub fn open_model_picker(&mut self) {
        self.composer.compare = None;
        if self.selected.is_none() {
            return;
        }
        self.load_catalog();
        // BYOK (K1): which account each provider uses, for providers with more than one.
        if self.settings.accounts.loading.is_none() {
            self.list_accounts();
        }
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
        self.composer.compare = None;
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

    fn configure(&mut self, model: Option<String>, variant: Option<String>) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        self.send(Command::ThreadConfigure {
            thread,
            model: model.clone(),
            variant: variant.clone(),
        });
        let prefs = &mut self.composer.prefs;
        prefs.default_model = model;
        prefs.default_variant = variant;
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
        // Hub finish (H11): an orchestrator's model is its swarm's too, so a fresh session keeps it.
        self.swarm_model_chosen(&thread.id, &id);
        self.configure(Some(id), variant);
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
        self.configure(model, variant);
    }

    fn picker_rows(&self) -> usize {
        match &self.composer.picker {
            Some(Picker::Model { .. }) => self.picker_models().len(),
            Some(Picker::Effort { .. }) => self.current_model().map_or(0, |m| m.variants.len() + 1),
            Some(Picker::Login { .. }) => self.composer.logins.choices.len() + 1,
            None => 0,
        }
    }

    fn accept_model(&mut self, id: String) {
        if self.composer.compare.is_some() {
            self.toggle_comparison_model(id);
        } else {
            self.choose_model(id);
        }
    }

    fn accept_picker(&mut self, at: usize) {
        match &self.composer.picker {
            Some(Picker::Model { .. }) => {
                if let Some(id) = self.picker_models().get(at).map(|m| m.id.clone()) {
                    self.accept_model(id);
                }
            }
            Some(Picker::Effort { .. }) => {
                let variant = match at {
                    0 => None,
                    at => self.current_model().and_then(|m| m.variants.get(at - 1).cloned()),
                };
                self.choose_effort(variant);
            }
            Some(Picker::Login { .. }) => self.choose_thread_login(at),
            None => {}
        }
    }
}

/// Up, Down, Return and Escape in an open picker.
fn picker_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    let count = match key.key {
        Key::Up | Key::Down => s.picker_rows(),
        Key::Enter | Key::Escape => 0,
        _ => return false,
    };
    let selected = match &mut s.composer.picker {
        Some(Picker::Model { selected, .. } | Picker::Effort { selected } | Picker::Login { selected }) => {
            selected
        }
        None => return false,
    };
    match key.key {
        Key::Down if count > 0 => *selected = (*selected + 1) % count,
        Key::Up if count > 0 => *selected = (*selected + count - 1) % count,
        Key::Enter => {
            let at = *selected;
            s.accept_picker(at);
            if s.composer.picker.is_none() {
                tx.focus("composer-input", false);
            }
        }
        Key::Escape => {
            s.composer.picker = None;
            s.composer.compare = None;
            tx.focus("composer-input", false);
        }
        _ => return false,
    }
    true
}

/// A chip that opens a picker: its words, then a chevron; the words end in an ellipsis before the
/// chip pushes anything out.
pub(super) fn picker_chip(th: &Theme, key: &str, words: String, ink: rune::Color, open: bool) -> El {
    let chip = motion::hover(
        row()
            .key(key.to_owned())
            .role("button")
            .hit()
            .focusable(true)
            .min_h(size::PILL)
            .shrink()
            .min_w(0.0)
            .px(space::X2)
            .gap(space::X1)
            .center_y(),
        th.hover,
    );
    if open { chip.fill(th.select) } else { chip }
        .press_fill(th.select)
        .child(motion::words(
            th,
            text::clipped(th, &words, text::UI)
                .key(format!("choice-{words}"))
                .color(ink)
                .shrink(),
        ))
        .child(parts::glyph_sized(parts::Glyph::Down, th.ink3, size::MARK))
}

/// A model id read as a name, until the catalog says the real one.
fn name_of(id: &str) -> String {
    let base = id.rsplit('/').next().unwrap_or(id);
    effort_label(base)
}

/// An effort as people say it: "high" reads "High".
pub fn effort_label(variant: &str) -> String {
    let mut chars = variant.chars();
    chars.next().map_or_else(String::new, |first| {
        first
            .to_uppercase()
            .chain(chars)
            .collect::<String>()
            .replace(['-', '_'], " ")
    })
}

/// As the card narrows, hide the context meter, then the effort and finally
/// the permissions label. The model, machine and send controls stay on one row.
pub fn toolbar(s: &State, th: &Theme) -> El {
    let thread = s.current_thread();
    let model = s.current_model();
    let model_label = match (model, thread.and_then(|t| t.model.as_ref())) {
        (Some(model), _) => model.name.clone(),
        // Before the catalog loads: the id, read as a name ("opencode/big-pickle", "Big pickle").
        (None, Some(id)) => name_of(id),
        (None, None) => th.tr("Default model").into(),
    };
    let login = super::logins::chip(s, th);
    let width = s.composer.width.get();
    // A run adds the stop disc; the meter steps aside sooner.
    let has_login = login.is_some();
    let roomy = |at: f32| {
        width <= 0.0
            || width
                >= at + if s.running() { 40.0 } else { 0.0 } + if has_login { size::PILL * 4. } else { 0. }
    };
    let model_chip = picker_chip(
        th,
        "model-chip",
        model_label.clone(),
        th.ink,
        matches!(s.composer.picker, Some(Picker::Model { .. })),
    )
    .label(localized!(
        th,
        "Model: {model_label} ({}Shift+M)",
        "Modelo: {model_label} ({}Shift+M)",
        mod_key()
    ))
    .help(localized!(th, "Model, {}Shift+M", "Modelo, {}Shift+M", mod_key()))
    // The model's name gives way last: never to less than a short name, nor wider than its own.
    .min_w(
        (rune::text::measure(&model_label, &[], th.text(text::UI), None).0
            + 2.0 * space::X2
            + space::X1
            + size::MARK)
            .min(140.0),
    )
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
        // N2: dictation, through the host's speech.
        .children(crate::speech::dictate_button(s, th))
        .child(model_chip)
        .children(login);
    if model.is_some_and(|m| !m.variants.is_empty()) && roomy(600.0) {
        let effort = thread
            .and_then(|t| t.variant.as_deref())
            .map_or_else(|| th.tr("Default").to_owned(), effort_label);
        chips = chips.child(
            picker_chip(
                th,
                "effort-chip",
                effort.clone(),
                th.ink3,
                matches!(s.composer.picker, Some(Picker::Effort { .. })),
            )
            // An effort is one short word; it never truncates.
            .min_w(
                rune::text::measure(&effort, &[], th.text(text::UI), None).0
                    + 2.0 * space::X2
                    + space::X1
                    + size::MARK
                    + 2.0,
            )
            .label(localized!(
                th,
                "Effort: {effort} ({}Shift+E)",
                "Esfuerzo: {effort} ({}Shift+E)",
                mod_key()
            ))
            .help(localized!(
                th,
                "Effort, {}Shift+E",
                "Esfuerzo, {}Shift+E",
                mod_key()
            ))
            .on_press(|s: &mut State| s.open_effort_picker()),
        );
    }
    chips = chips
        // Fleet UI: the machine it runs on, when that isn't home; Host picker (U6): a picker
        // while a new thread can still move.
        .children(crate::machines::host::chip(s, th).or_else(|| crate::machines::thread::chip(s, th)));
    // Approvals: the thread's runtime mode, the access chip (its keys in its tooltip), its menu.
    let access = crate::approvals::picker(s, th, !roomy(size::MEASURE_MIN));
    let mut bar = row()
        .w_full()
        .gap(space::X1)
        .center_y()
        .child(chips.child(access));
    bar = bar.children(crate::approvals::picker_menu(s, th));
    // Host picker (U6)
    bar = bar.children(crate::machines::host::menu(s, th));
    let length = input::length(s);
    if length > MAX_PROMPT_CHARS * 9 / 10 {
        let color = if input::too_long(s) { th.fail } else { th.ink3 };
        bar = bar.child(
            text::figure(th, format!("{length} / {MAX_PROMPT_CHARS}"))
                .key("composer-length")
                .color(color)
                .px(space::X2),
        );
    }
    if let Some(usage) = s.thread().and_then(|v| v.usage).filter(|u| u.context_tokens > 0)
        && roomy(640.0)
    {
        let window = usage.context_window.or(model.and_then(|m| m.context));
        let full = window.is_some_and(|w| usage.context_tokens * 10 > w * 8);
        let ink = if full { th.fail } else { th.ink3 };
        bar = bar.child(
            row()
                .key("context-usage")
                .label(th.tr("Context window used"))
                .gap(space::X2)
                .center_y()
                .px(space::X2)
                // The meter steps aside before any key gives up a letter; the figure stays.
                .children(
                    window
                        .filter(|_| roomy(680.0))
                        .map(|w| parts::level_meter(th, usage.context_tokens, w, ink)),
                )
                .child(text::figure(th, usage_label(th, usage.context_tokens, window)).color(ink)),
        );
    }
    let bar = bar.child(send_buttons(s, th));
    parts::console_controls(th, bar.key("composer-toolbar"))
}

/// The send disc (§11.1): ink with an arrow when there is something to send, quiet while there
/// isn't. While a run goes, the same disc queues or steers (as Return does) and a quiet disc with a
/// square stops it. What Return does is the disc's tooltip.
fn send_buttons(s: &State, th: &Theme) -> El {
    let empty = s.composer.draft.text.trim().is_empty() && s.composer.attachments.is_empty();
    let blocked = empty
        || input::too_long(s)
        || s.composer.reading()
        || s.comparing_draft()
        || s.composer.logins.changing.is_some();
    if s.composer.editing.is_some() {
        return theme::button(th, "send", th.tr("Save"), Tone::Primary)
            .disabled(empty)
            .on_press(|s: &mut State| s.send_message());
    }
    let help = input::send_help(s);
    // While a run goes the disc says which Return does: a list with a plus queues it for after the
    // run, the arrow steers the run now.
    let (glyph, label) = match (s.running(), s.composer.prefs.follow_up) {
        (false, _) => (&icon::ARROW_UP, th.tr("Send")),
        (true, FollowUp::Queue) => (&icon::LIST_PLUS, th.tr("Queue")),
        (true, FollowUp::Steer) => (&icon::ARROW_UP, th.tr("Steer")),
    };
    let (glyph, label) = if s.selected_archived() {
        (&icon::UNDO_2, th.tr("Restore"))
    } else {
        (glyph, label)
    };
    let send = parts::send_disc(th, glyph, label, blocked, false)
        .key("send")
        .help(help)
        .on_press(|s: &mut State| s.send_message());
    if !s.running() {
        return send;
    }
    row().gap(space::X1 + 2.0).center_y().child(send).child(
        // Motion (A1): stop arrives beside send when a run starts, and leaves when it ends.
        motion::enter(parts::stop(th, false))
            .key("stop")
            .help(th.tr("Stop the run"))
            .on_press(|s: &mut State| s.stop()),
    )
}

pub(super) fn option_row(
    th: &Theme,
    key: String,
    selected: bool,
    label: String,
    detail: Option<El>,
    pick: impl Fn(&mut State) + 'static,
) -> El {
    let row = row()
        .key(key)
        .role("option")
        .press_fill(th.select)
        .w_full()
        .h(size::ROW)
        .px(space::X3)
        .gap(space::X3)
        .center_y()
        .radius(radius::CONTROL)
        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
            pick(s);
            if s.composer.picker.is_none() {
                tx.focus("composer-input", false);
            }
        })
        .child(
            text::clipped(th, label, text::UI)
                .color(th.ink)
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .children(detail);
    if selected {
        glass::lit(th, row)
    } else {
        motion::hover(row, th.hover)
    }
}

/// Keep the provider, active account and model in one virtual row so a search
/// or keyboard reveal always shows whose model it is.
fn model_rows(th: &Theme, models: Vec<ModelInfo>, selected: usize, current: Option<String>) -> El {
    let th = *th;
    let models = std::rc::Rc::new(models);
    let keys = models.clone();
    let selected_key = models.get(selected).map(|m| m.id.as_str());
    let rows = models.clone();
    col()
        .key("picker-list")
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            models.len(),
            64.,
            move |_: &State, at| format!("model-{}", keys[at].id).into(),
            move |s: &State, at| {
                let model = &rows[at];
                let id = model.id.clone();
                let chosen = s.composer.compare.as_ref().map(|v| v.contains(&id));
                let label = format!("{} · {}", model.provider_name, model.name);
                let option = row()
                    .press_fill(th.select)
                    .w_full()
                    .gap(10.)
                    .center_y()
                    .role(if chosen.is_some() { "checkbox" } else { "option" })
                    .label(label.clone())
                    .checked(chosen.unwrap_or(current.as_ref() == Some(&id)))
                    .px(space::X3)
                    .py(10.)
                    .radius(brand::RADIUS_CARD)
                    .on_press_tx(move |s: &mut State, tx| {
                        if matches!(s.composer.picker, Some(Picker::Model { .. }))
                            && s.picker_models().iter().any(|m| m.id == id)
                        {
                            s.accept_model(id.clone());
                            if s.composer.picker.is_none() {
                                tx.focus("composer-input", false);
                            }
                        }
                    });
                let option = if let Some(checked) = chosen {
                    let box_ = row()
                        .size(16., 16.)
                        .radius(crate::theme::radius::CHECKBOX)
                        .center()
                        .border(1., brand::palette(&th).input)
                        .children(checked.then(|| {
                            motion::appear(
                                row()
                                    .key(format!("chosen-{}", model.id))
                                    .size(16., 16.)
                                    .radius(crate::theme::radius::CHECKBOX)
                                    .center()
                                    .fill(th.ink)
                                    .child(icon::small(&icon::CHECK, th.base)),
                            )
                        }));
                    option
                        .child(box_)
                        .child(text::clipped(&th, label, text::ACTIVITY).color(th.ink).shrink())
                } else {
                    // The model row owns its provider line. A filter can make
                    // this the first visible row without replacing its label.
                    let owner = text::clipped(&th, model.provider_name.clone(), brand::geist(15., 480., 23.))
                        .key(format!("picker-provider-{}", model.provider))
                        .color(th.ink)
                        .shrink();
                    let account = s.model_login(&model.provider, &th);
                    option
                        .child(
                            col()
                                .grow(1.)
                                .min_w(0.)
                                .shrink()
                                .gap(1.)
                                .child(row().w_full().center_y().gap(space::X2).child(owner).children(
                                    account.map(|a| {
                                        text::clipped(&th, a, text::TURN_DETAIL)
                                            .key(format!("picker-account-{}", model.id))
                                            .color(th.ink3)
                                            .shrink()
                                    }),
                                ))
                                .child(
                                    text::clipped(&th, model.name.clone(), text::TURN_DETAIL).color(th.ink3),
                                ),
                        )
                        .children(
                            (current.as_ref() == Some(&model.id)).then(|| icon::small(&icon::CHECK, th.ink)),
                        )
                };
                if at == selected {
                    option.fill(brand::palette(&th).input)
                } else {
                    motion::hover(option, th.hover)
                }
            },
        )
        .reveal_selected(true)
        .virtual_selected_row(selected_key.map(|id| format!("model-{id}")).as_deref())
}

/// The open picker, above the whole card: it never covers the field it chooses for.
pub fn view(s: &State, th: &Theme) -> Option<El> {
    let picker = s.composer.picker.as_ref()?;
    let thread = s.current_thread()?;
    let mut list = col().key("picker-list").w_full().gap(1.0);
    let mut providers = None;
    let (anchor, header) = match picker {
        Picker::Model { search, selected } => {
            let models = s.picker_models();
            if s.current_project()
                .is_some_and(|p| !s.composer.models.contains_key(&p))
            {
                list = list.key("model-search-loading").child(
                    text::line(th, th.tr("Loading models…"), text::UI)
                        .color(th.ink3)
                        .padding(space::X2),
                );
            } else if models.is_empty() {
                let (key, hint) = if !search.text.trim().is_empty() {
                    (
                        "model-search-empty",
                        localized!(
                            th,
                            "Try a shorter name or clear the filter.",
                            "Prueba con un nombre más corto o borra el filtro."
                        ),
                    )
                } else if s
                    .current_project()
                    .and_then(|id| s.composer.models.get(&id))
                    .is_some_and(|list| !list.models.is_empty())
                {
                    (
                        "model-providers-disabled",
                        localized!(
                            th,
                            "Enable a provider in Settings to see its models.",
                            "Activa un proveedor en Ajustes para ver sus modelos."
                        ),
                    )
                } else {
                    (
                        "model-providers-empty",
                        localized!(
                            th,
                            "Connect an account in Settings to see providers.",
                            "Conecta una cuenta en Ajustes para ver los proveedores."
                        ),
                    )
                };
                list = list.key(format!("picker-{key}")).child(
                    text::para(th, hint, ftll_design::theme::brand::geist(12., 540., 18.))
                        .key(key)
                        .role("status")
                        .color(th.ink2)
                        .px(10.)
                        .pt(12.)
                        .pb(6.),
                );
            }
            if !models.is_empty() {
                providers = Some(
                    models
                        .iter()
                        .map(|m| &m.provider)
                        .collect::<std::collections::HashSet<_>>()
                        .len(),
                );
                list = model_rows(th, models.into_owned(), *selected, thread.model.clone());
            }
            let field = text_input(search, th.text(text::REPLY))
                .key("model-search")
                .label(th.tr("Search models"))
                .placeholder(localized!(th, "Find a model", "Buscar un modelo"), th.ink3)
                .color(th.ink)
                .single_line()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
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
            let field = row()
                .w_full()
                .center_y()
                .child(field)
                .children(crate::search::clear_button(th, "model-search", search, |s| {
                    if let Some(Picker::Model { search, selected }) = &mut s.composer.picker {
                        **search = Default::default();
                        *selected = 0;
                    }
                }));
            (
                "composer",
                Some(glass::well(th, field.h(46.).px(6.), brand::RADIUS_FIELD)),
            )
        }
        Picker::Login { selected } => {
            let (options, header) = super::logins::options(s, th, *selected, list)?;
            list = options;
            ("composer", Some(header))
        }
        Picker::Effort { selected } => {
            let model = s.current_model()?;
            let options = std::iter::once((th.tr("Default").to_owned(), None))
                .chain(model.variants.iter().map(|v| (effort_label(v), Some(v.clone()))));
            for (at, (label, value)) in options.enumerate() {
                let detail = (value == thread.variant)
                    .then(|| text::line(th, th.tr("current"), text::UI).color(th.ink3));
                list = list.child(option_row(
                    th,
                    // Keyed by the backend's id, labelled as people say it.
                    format!("effort-{}", value.as_deref().unwrap_or("Default")),
                    at == *selected,
                    label,
                    detail,
                    move |s| s.accept_picker(at),
                ));
            }
            ("composer", None)
        }
    };
    Some(
        crate::widgets::above_composer(th, glass::submenu(th, col()).key("picker"))
            .motion(motion::GLIDE)
            // The bottom edge is anchored. Children remounted after an empty
            // search still travel from the old layout as the menu grows up.
            .clip_soft(0.)
            .w(440.)
            .max_h(420.)
            .padding(space::X3)
            .gap(space::X2)
            .focusable(true)
            .on_key(picker_key)
            .anchored_fit(anchor, Side::Top, Align::Start, 6.0)
            .children(s.composer.compare.as_ref().map(|_| {
                text::line(
                    th,
                    localized!(th, "Compare replies", "Comparar respuestas"),
                    brand::SECTION,
                )
                .color(th.ink)
            }))
            .children(header)
            .child(
                col()
                    .w_full()
                    .shrink()
                    .min_h(0.0)
                    .scroll(rune::ScrollSpec { stick_bottom: false })
                    .child(motion::screen(list)),
            )
            .children(providers.filter(|_| s.composer.compare.is_none()).map(|count| {
                let caption = if count == 1 {
                    localized!(th, "1 provider", "1 proveedor")
                } else {
                    localized!(th, "{count} providers", "{count} proveedores")
                };
                // Clearing a filter grows the menu up from its anchor.
                // Wait until the footer clears the composer before showing it.
                motion::above_controls(
                    th,
                    row()
                        .key("picker-footer")
                        .w_full()
                        .border_sides(glass::TOP, th.line)
                        .pt(space::X3)
                        .px(10.)
                        .child(motion::words(
                            th,
                            text::line(th, caption, text::TURN_META)
                                .key(format!("picker-providers-{count}"))
                                .color(th.ink3),
                        ))
                        .child(row().grow(1.))
                        .child(
                            text::line(th, localized!(th, "↵ Choose", "↵ Elegir"), text::TURN_META)
                                .color(th.ink3),
                        ),
                )
            }))
            .children(s.composer.compare.as_ref().map(|ids| {
                col()
                    .w_full()
                    .gap(space::X2)
                    .pt(space::X3)
                    .border_sides(glass::TOP, th.line)
                    .child(
                        text::line(th, th.tr("Each model gets its own worktree"), text::TURN_DETAIL)
                            .color(th.ink3),
                    )
                    .child(
                        parts::Button::new(if ids.len() < 2 {
                            th.tr("Choose at least two models").to_owned()
                        } else {
                            localized!(th, "Send to {} models", "Enviar a {} modelos", ids.len())
                        })
                        .tone(Tone::Primary)
                        .look(if ids.len() < 2 {
                            parts::Look::Disabled
                        } else {
                            parts::Look::Rest
                        })
                        .build(th)
                        .key("compare-send")
                        .w_full()
                        .on_press(|s: &mut State| s.send_comparison()),
                    )
            })),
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
        let deep = model_filter("deep fla");
        let found: Vec<&str> = models.iter().filter(|m| deep(m)).map(|m| m.id.as_str()).collect();
        assert_eq!(found, ["opencode/flash"]);
        assert!(models.iter().all(model_filter("opencode")));
    }

    #[test]
    fn usage_reads_short() {
        let th = &Theme::new(true);
        assert_eq!(usage_label(th, 12_345, Some(200_000)), "12.3k of 200k");
        assert_eq!(usage_label(th, 1_500_000, Some(4_000_000)), "1.5M of 4M");
        assert_eq!(usage_label(th, 900, None), "900 tokens");
    }
}
