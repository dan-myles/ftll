//! Settings: the rail’s gear (or ⌘,) opens a group of related pages. Settings rows
//! use the schema in `ftll_protocol::settings`, so search
//! and where a value comes from work the same for every setting.
//!
//! - **Device** settings change here at once, and are kept beside the app's data through
//!   `ftll_client::userdata` (the UI never writes a file). Light or dark is the window's colour
//!   scheme, which the keys module keeps; Settings changes it the same way the palette does.
//! - **Commander** settings are the commander's: a change is sent as `settings.set` and shows
//!   only once the commander answers with its values (a row says "Saving" meanwhile). A change
//!   made against values someone else changed first is refused; the screen reads them again.
//!   Each commander page shows them for one place ([`Settings::context`]): everywhere, one
//!   machine or one project, with where each value comes from and a way back to the level below.
//! - [`accounts`]: the keys, logins and endpoints the commander gives every machine, and
//!   [`accounts_view`] their page and sheets (`Page::Accounts`, before Providers).
//! - [`providers`]: providers and models on one machine, and the sign-in flow. [`tools`]: MCP
//!   servers.
//! - [`view`]: the screen. [`scenes`]: its named states.

use crate::i18n::Translate;
pub mod accounts;
pub mod accounts_view;
// Export, import, backup (P3)
pub mod backups;
// Portable secrets (K2)
pub mod secrets;
// Auto-updates (U7)
pub mod updates;
// Diagnostics (N3/S5)
pub mod diagnostics;
// Roles (O2)
pub mod this_mac;
pub mod usage;
// Dogfood follow-ups (F3)
pub mod first_model;
mod navigation;
pub mod providers;
mod repositories;
pub mod scenes;
mod slack;
pub mod tools;
pub mod view;
// Worker tools (B1.6)
pub mod worker_tools;

#[cfg(test)]
mod tests;

use std::collections::HashMap;

use ftll_client::Update;
use ftll_design::theme::backdrop::{Backdrop, Picture};
use ftll_protocol::settings::{self, Def, Level, Page, Resolved, Scope, Values};
use ftll_protocol::{Command, ErrorCode, Reply, RequestId};
use rune::{KeyEvent, TextEdit, Tx};
use serde_json::Value;

use crate::app::State;
use crate::sidebar::layout::Grouping;
use crate::theme::Texture;

pub use view::view;

/// What the Settings screen holds.
#[derive(Default)]
pub struct Settings {
    /// The next minute when visible Settings needs fresh timestamps.
    next_minute: Option<f64>,
    clock: Option<i64>,
    pub page: Page,
    /// An empty field keeps Search open until Escape or navigation.
    pub(crate) query: Option<TextEdit>,
    /// A shortcut may open a specific control before its page has mounted.
    reveal: Option<&'static str>,
    /// All settings has its own field so Escape returns to the previous search.
    directory: Option<TextEdit>,
    pub(crate) preference: Option<&'static str>,
    /// The commander's values, as it last confirmed them; `None` until it answered.
    pub commander: Option<Values>,
    /// This device's values.
    pub device: Values,
    /// Light, dark or the system's, chosen here, for the next frame to put into effect.
    scheme: Option<crate::keys::Scheme>,
    /// Where commander pages show and change values.
    pub context: Level,
    /// Text being typed into a setting, by key, until it is saved.
    pub fields: HashMap<String, TextEdit>,
    scoped_drafts: HashMap<(Level, String), TextEdit>,
    /// Requests in flight, and what each was for.
    asked: HashMap<RequestId, Asked>,
    /// The last thing that went wrong, said at the top of the page.
    pub error: Option<String>,
    pub providers: providers::Providers,
    pub tools: tools::Tools,
    pub accounts: accounts::Accounts,
    // Dogfood follow-ups (F3)
    pub first_model: first_model::FirstModel,
    // Export, import, backup (P3)
    pub backups: backups::Backups,
    // Portable secrets (K2)
    pub secrets: secrets::Secrets,
    // Auto-updates (U7)
    pub updates: updates::Updates,
    // Diagnostics (N3/S5)
    pub diagnostics: diagnostics::Diagnostics,
    pub usage: usage::Dashboard,
    // Roles (O2)
    pub this_mac: this_mac::ThisMac,
    slack: Option<slack::Picker>,
    repositories: Option<repositories::Draft>,
    adding_repository: bool,
    github_request: Option<RequestId>,
    github_budget: Option<ftll_protocol::repos::GitHubBudget>,
}

const SCOPED_FIELDS: [&str; 8] = [
    "models.text",
    "opencode.url",
    "opencode.password",
    "custom-name",
    "custom-model",
    "models.default",
    "git.branch_prefix",
    ftll_protocol::fleet::LABELS,
];

impl Settings {
    pub(crate) fn toggle_preference(&mut self, key: &'static str) {
        self.preference = (self.preference != Some(key)).then_some(key);
    }

    pub(crate) fn shows_machines(&self) -> bool {
        self.page == Page::Machines && !self.searching() && self.directory.is_none()
    }

    fn searching(&self) -> bool {
        self.query.is_some()
    }

    /// Motion (A1): whether `request` is a setting saved, not one read.
    pub(crate) fn waits_on(&self, request: &RequestId) -> bool {
        matches!(self.asked.get(request), Some(Asked::Set { .. }))
            || (self.page == Page::Usage && !self.searching() && self.usage.pending.as_ref() == Some(request))
    }

    /// Whether the Accounts page is the page Settings shows.
    pub fn accounts_page(&self) -> bool {
        self.page == Page::Accounts && !self.searching()
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Asked {
    Get,
    Set { key: String, level: Level },
}

/// A device setting's value, or its default. Settings other parts of the app also change
/// (the palette sets the theme and texture, the diff panel its layout) read from where they
/// live.
pub fn device(s: &State, key: &str) -> Value {
    let live = match key {
        "appearance.theme" => Some(match s.keys.remembered.scheme {
            crate::keys::Scheme::System => "system",
            crate::keys::Scheme::Dark => "dark",
            crate::keys::Scheme::Light => "light",
        }),
        "appearance.texture" => Some(match s.appearance.texture {
            Texture::Full => "full",
            Texture::Quiet => "quiet",
            Texture::Off => "off",
        }),
        "appearance.backdrop" => Some(backdrop_name(s.appearance.look.backdrop)),
        "threads.group" => Some(match s.sidebar.grouping {
            Grouping::Project => "project",
            Grouping::Time => "time",
        }),
        "diffs.layout" => Some(if s.git.split() { "split" } else { "unified" }),
        _ => None,
    };
    match live {
        Some(value) => Value::from(value),
        None => s.settings.device.resolve(key, None, None).value,
    }
}

// Spellcheck (U6)
/// Whether prose fields mark misspelled words.
pub fn spellcheck(s: &State) -> bool {
    device(s, "appearance.spellcheck").as_bool().unwrap_or(true)
}

/// A device setting's value as a string.
pub fn device_str(s: &State, key: &str) -> String {
    device(s, key).as_str().unwrap_or_default().to_owned()
}

/// A commander setting where the screen shows it now, if the commander answered.
pub fn resolved(s: &State, key: &str) -> Option<Resolved> {
    let values = s.settings.commander.as_ref()?;
    Some(match &s.settings.context {
        Level::Global => values.resolve(key, None, None),
        Level::Machine { machine } => values.resolve(key, Some(machine), None),
        Level::Project { project } => values.resolve(key, None, Some(project)),
    })
}

/// The level a change on the screen lands at for `def`: the screen's place when the setting
/// may be overridden there, else everywhere.
pub fn level_for(s: &State, def: &Def) -> Level {
    if def.levels.allows(&s.settings.context) {
        s.settings.context.clone()
    } else {
        Level::Global
    }
}

/// Whether a change to `key` at `level` waits on the commander.
pub fn saving(s: &State, key: &str, level: &Level) -> bool {
    s.settings
        .asked
        .values()
        .any(|asked| matches!(asked, Asked::Set { key: k, level: l } if k == key && l == level))
}

/// The backdrop a device value names.
pub fn backdrop_of(name: &str) -> Option<Backdrop> {
    Some(match name {
        "none" => return None,
        "nebula" => Backdrop::Nebula,
        "horizon" => Backdrop::Horizon,
        "streaks" => Backdrop::Streaks,
        "rise" => Backdrop::Rise,
        "lookout" => Backdrop::Lookout,
        "pillars" => Backdrop::Photo(Picture::Pillars),
        "sounion" => Backdrop::Photo(Picture::SounionSunset),
        _ => Backdrop::Default,
    })
}

/// The name a device value gives `backdrop`.
pub fn backdrop_name(backdrop: Option<Backdrop>) -> &'static str {
    match backdrop {
        None => "none",
        Some(Backdrop::Nebula) => "nebula",
        Some(Backdrop::Horizon) => "horizon",
        Some(Backdrop::Streaks) => "streaks",
        Some(Backdrop::Rise) => "rise",
        Some(Backdrop::Lookout) => "lookout",
        Some(Backdrop::Photo(Picture::Pillars)) => "pillars",
        Some(Backdrop::Photo(Picture::SounionSunset)) => "sounion",
        Some(_) => "default",
    }
}

impl State {
    // The screen

    /// Opens the Settings screen, or closes it.
    pub fn toggle_settings(&mut self) {
        if self.sidebar.settings {
            self.close_settings();
        } else {
            self.open_settings(false);
        }
    }

    /// Opens Settings, on its keybindings page or the one it showed last.
    pub fn open_settings(&mut self, keybindings: bool) {
        let page = if keybindings {
            Page::Keybindings
        } else {
            self.settings.page
        };
        self.open_settings_page(page);
    }

    /// Enter just the requested page. Opening the previous page first would
    /// start a second read or a check for a page that isn't visible.
    pub fn open_settings_page(&mut self, page: Page) {
        self.sidebar.settings = true;
        self.sidebar.menu = None;
        // Fleet UI: one screen in the main column at a time.
        self.machines.open = false;
        // Pull requests (N3)
        self.close_pulls();
        // Issues agents file (I1)
        self.feedback.open = false;
        // Swarms on the rail (B1): one screen in the main column at a time.
        self.swarms.open = false;
        self.settings.error = None;
        self.read_settings();
        self.settings_page(page);
    }

    pub(crate) fn add_repository_for_new_threads(&mut self, project: ftll_protocol::ProjectId) {
        self.open_settings_page(Page::Worktrees);
        self.settings_context(Level::Project { project });
        self.settings.adding_repository = true;
        self.edit_repository_layout();
    }

    fn edit_repository_layout(&mut self) {
        if self.settings.adding_repository
            && self.settings.commander.is_some()
            && self.sidebar.settings
            && self.settings.page == Page::Worktrees
        {
            self.settings.adding_repository = false;
            repositories::add(self);
        }
    }

    pub fn close_settings(&mut self) {
        self.settings.updates.review = None;
        self.leave_boat_settings();
        self.close_sign_in();
        self.settings.directory = None;
        self.settings.secrets.dismiss();
        self.sidebar.settings = false;
        self.close_account_sheet();
        self.close_price();
        self.settings.slack = None;
        self.settings.repositories = None;
        self.settings.adding_repository = false;
        self.settings.fields.clear();
        self.settings.scoped_drafts.clear();
        // Palette, keys and notifications: a row recording keys stops.
        self.keys.page = false;
        self.keys.recording = None;
        self.keys.filter = TextEdit::default();
    }

    /// Drafts and manual titles belong to the thread's machine, even when the title
    /// came from a context menu on a different thread.
    pub(crate) fn open_text_model(&mut self, thread: &ftll_protocol::ThreadId) {
        let level = self
            .sidebar_thread(thread)
            .and_then(|t| t.machine.clone())
            .map_or(Level::Global, |machine| Level::Machine { machine });
        self.change_settings_context(level);
        self.open_settings_page(Page::Providers);
        self.settings.preference = Some("models.text");
        self.settings.reveal = Some("setting-models.text");
    }

    /// Older satellites sent OpenCode's response body in place of the explanation.
    pub(crate) fn draft_problem(&self, thread: &ftll_protocol::ThreadId, why: &str) -> String {
        if !why.contains("ModelNotFoundError") && !why.contains("HTTP 404") {
            return why.to_owned();
        }
        let thread = self.sidebar_thread(thread);
        let selected = self
            .settings
            .commander
            .as_ref()
            .map(|values| values.resolve("models.text", thread.and_then(|t| t.machine.as_ref()), None));
        let model = selected
            .as_ref()
            .and_then(|r| r.value.as_str())
            .or_else(|| thread.and_then(|t| t.model.as_deref()))
            .unwrap_or(self.tr("This model"));
        localized!(
            self,
            "{model} can't write drafts. Pick a text model, or finish this one by hand.",
            "{model} no puede redactar borradores. Elige un modelo de texto o termina este a mano."
        )
    }

    /// Opens Settings on the Accounts page.
    pub fn open_accounts_page(&mut self) {
        self.open_settings_page(Page::Accounts);
    }

    /// Shows the Accounts page, leaving any search.
    pub fn show_accounts_page(&mut self) {
        self.settings_page(Page::Accounts);
    }

    /// Shows `page`, leaving any search.
    pub fn settings_page(&mut self, page: Page) {
        self.settings.updates.review = None;
        self.leave_boat_settings();
        if self.settings.page == Page::Secrets {
            self.settings.secrets.dismiss();
            self.settings.secrets.recovery = false;
        }
        self.settings.slack = None;
        self.settings.repositories = None;
        self.settings.preference = None;
        self.settings.accounts.subscriptions = false;
        self.settings.adding_repository = false;
        self.settings.tools.managing = None;
        self.settings.page = page;
        self.settings.reveal = None;
        self.settings.directory = None;
        self.settings.github_request = None;
        self.settings.github_budget = None;
        self.settings.query = None;
        self.settings.error = None;
        self.keys.page = page == Page::Keybindings;
        self.keys.recording = None;
        self.keys.filter = TextEdit::default();
        match page {
            Page::SourceControl if self.outbox.is_some() => {
                self.settings.github_request = self.send(Command::Placement(
                    ftll_protocol::placement::Command::GitHubBudget,
                ));
            }
            Page::Providers => self.list_providers(),
            Page::Tools => self.list_tools(),
            // BYOK (K1)
            Page::Accounts => self.open_accounts(),
            // Dogfood follow-ups (F3): who can reach the commander.
            Page::Machines => self.read_reach(),
            // Export, import, backup (P3)
            Page::Backups => self.read_backups(),
            // Portable secrets (K2)
            Page::Secrets => self.read_secrets(),
            // Auto-updates (U7)
            Page::Updates => self.read_updates(),
            // Diagnostics (N3/S5)
            Page::Diagnostics => self.diagnose_fleet(),
            // Roles (O2)
            Page::ThisMac => self.survey_mac(),
            Page::Usage => self.open_usage(),
            _ => {}
        }
    }

    /// Commander pages show and change values for `context` from now on.
    pub fn settings_context(&mut self, context: Level) {
        self.change_settings_context(context);
        if self.settings.page == Page::Providers {
            self.list_providers();
        }
    }

    fn change_settings_context(&mut self, context: Level) {
        if self.settings.context != context {
            let settings = &mut self.settings;
            for key in SCOPED_FIELDS {
                if let Some(edit) = settings.fields.remove(key) {
                    settings
                        .scoped_drafts
                        .insert((settings.context.clone(), key.into()), edit);
                }
                if let Some(edit) = settings.scoped_drafts.remove(&(context.clone(), key.into())) {
                    settings.fields.insert(key.into(), edit);
                }
            }
        }
        self.settings.repositories = None;
        self.settings.adding_repository = false;
        self.settings.context = context;
    }

    /// Asks the commander for its values again.
    pub fn read_settings(&mut self) {
        if self.outbox.is_none() {
            return;
        }
        if let Some(id) = self.send(Command::Settings(settings::Command::Get)) {
            self.settings.asked.insert(id, Asked::Get);
        }
    }

    // Changing

    /// Sets `key` to `value` (`None` takes the value away at that level). A device setting
    /// changes now; a commander one when the commander says it did.
    pub fn set_setting(&mut self, key: &str, value: Option<Value>) {
        let Some(def) = settings::def(key) else {
            return;
        };
        if let Some(value) = &value
            && let Err(error) = def.check(value)
        {
            self.settings.error = Some(error);
            return;
        }
        self.settings.error = None;
        match def.scope {
            Scope::Device if key == "appearance.theme" => {
                self.settings.scheme = Some(match value.as_ref().and_then(Value::as_str) {
                    Some("dark") => crate::keys::Scheme::Dark,
                    Some("light") => crate::keys::Scheme::Light,
                    _ => crate::keys::Scheme::System,
                });
            }
            Scope::Device => {
                let default = def.default_value();
                let value = value.filter(|value| value != &default);
                self.settings.device.put(key, Level::Global, value);
                self.settings.device.rev += 1;
                if let Some(files) = &self.keys.files
                    && let Ok(json) = serde_json::to_string_pretty(&self.settings.device)
                {
                    files.save(ftll_client::userdata::SETTINGS, json);
                }
                self.apply_device();
            }
            Scope::Commander => {
                let level = level_for(self, def);
                let expect = self.settings.commander.as_ref().map(|values| values.rev);
                let command = Command::Settings(settings::Command::Set {
                    key: key.to_owned(),
                    level: level.clone(),
                    value,
                    expect,
                });
                if let Some(id) = self.send(command) {
                    self.settings.asked.insert(
                        id,
                        Asked::Set {
                            key: key.to_owned(),
                            level,
                        },
                    );
                } else {
                    self.settings.error = self.notice.take();
                }
            }
        }
    }

    // Build hosts and device mirrors (F1)
    /// Sets the commander setting `key` for `machine` alone, as a machine's tile does.
    pub fn set_machine_setting(&mut self, machine: ftll_protocol::MachineId, key: &str, value: Value) {
        let Some(def) = settings::def(key) else {
            return;
        };
        if let Err(error) = def.check(&value) {
            self.settings.error = Some(error);
            return;
        }
        let level = Level::Machine { machine };
        let command = Command::Settings(settings::Command::Set {
            key: key.to_owned(),
            level: level.clone(),
            value: Some(value),
            expect: None,
        });
        if let Some(id) = self.send(command) {
            self.settings.asked.insert(
                id,
                Asked::Set {
                    key: key.to_owned(),
                    level,
                },
            );
        } else {
            self.machines.error = self.notice.take();
        }
    }

    /// Takes the value away where the screen shows it, so the next level shows through.
    pub fn reset_setting(&mut self, key: &str) {
        if SCOPED_FIELDS.contains(&key) {
            self.settings.fields.remove(key);
        }
        self.set_setting(key, None);
    }

    /// Saves what was typed into `key`'s field. Empty takes the value away.
    pub fn save_field(&mut self, key: &str) {
        let Some(edit) = self.settings.fields.get(key) else {
            return;
        };
        let text = edit.text.trim().to_owned();
        let Some(def) = settings::def(key) else {
            return;
        };
        let value = match def.control {
            settings::Control::Number { .. } => match text.parse::<i64>() {
                Ok(n) => Some(Value::from(n)),
                Err(_) => {
                    self.settings.error = Some(localized!(
                        self,
                        "{} is a whole number",
                        "{} debe ser un número entero",
                        def.title
                    ));
                    return;
                }
            },
            _ if text.is_empty() => None,
            _ => Some(Value::String(text)),
        };
        self.set_setting(key, value);
        if !SCOPED_FIELDS.contains(&key) {
            self.settings.fields.remove(key);
        }
    }

    /// The field for `key`, starting from its value.
    pub(crate) fn settings_field(&mut self, key: &str) -> &mut TextEdit {
        if !self.settings.fields.contains_key(key) {
            let shown = match settings::def(key).map(|def| def.scope) {
                Some(Scope::Device) => device(self, key),
                _ => resolved(self, key).map(|r| r.value).unwrap_or(Value::Null),
            };
            let text = match shown {
                Value::String(s) => s,
                Value::Number(n) => n.to_string(),
                _ => String::new(),
            };
            self.settings.fields.insert(key.to_owned(), TextEdit::new(text));
        }
        self.settings.fields.get_mut(key).expect("just made")
    }

    /// Puts this device's settings into effect: what the app draws and does now.
    pub fn apply_device(&mut self) {
        let text = |s: &Self, key: &str| {
            let value = s.settings.device.resolve(key, None, None).value;
            value.as_str().unwrap_or_default().to_owned()
        };
        self.appearance.texture = match text(self, "appearance.texture").as_str() {
            "quiet" => Texture::Quiet,
            "off" => Texture::Off,
            _ => Texture::Full,
        };
        self.appearance.look.backdrop = backdrop_of(&text(self, "appearance.backdrop"));
        self.sidebar.grouping = match text(self, "threads.group").as_str() {
            "time" => Grouping::Time,
            _ => Grouping::Project,
        };
        // Working section (N1)
        self.sidebar.working = self
            .settings
            .device
            .resolve("threads.working", None, None)
            .value
            .as_bool()
            .unwrap_or(false);
        let split = text(self, "diffs.layout") == "split";
        self.set_split(split);
    }

    /// Takes this device's settings as kept, at start.
    pub fn load_device_settings(&mut self, values: Values) {
        self.settings.device = values;
        self.apply_device();
    }

    // Answers

    pub(crate) fn settings_update(&mut self, update: &Update) {
        self.providers_update(update);
        self.accounts_update(update);
        self.tools_update(update);
        // Export, import, backup (P3)
        self.backups_update(update);
        // Portable secrets (K2)
        self.secrets_update(update);
        // Auto-updates (U7)
        self.updates_update(update);
        // Diagnostics (N3/S5)
        self.diagnostics_update(update);
        self.usage_update(update);
        self.slack_update(update);
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        if self.settings.github_request.as_ref() == Some(request) {
            self.settings.github_request = None;
            match outcome {
                Ok(Reply::Repos(ftll_protocol::repos::Reply::Budget { budget })) => {
                    self.settings.github_budget = Some(budget.clone())
                }
                Err(error) => self.settings.error = Some(error.message.clone()),
                _ => {}
            }
            return;
        }
        let Some(asked) = self.settings.asked.remove(request) else {
            return;
        };
        match outcome {
            Ok(Reply::Settings(settings::Reply::Values { values })) => {
                // A newer answer never gives way to an older one.
                let newer = self
                    .settings
                    .commander
                    .as_ref()
                    .is_none_or(|known| values.rev >= known.rev);
                if let Asked::Set { key, level } = &asked
                    && key == settings::REPOSITORIES
                    && level == &self.settings.context
                {
                    self.settings.repositories = None;
                    self.settings.adding_repository = false;
                }
                if newer {
                    self.settings.commander = Some(values.clone());
                    self.edit_repository_layout();
                    if let Asked::Set { key, level } = &asked {
                        if SCOPED_FIELDS.contains(&key.as_str()) {
                            // A reply can arrive after switching projects or editing the field again.
                            let saved = values.get(key, level).and_then(Value::as_str).unwrap_or_default();
                            let matches = |edit: &TextEdit| edit.text.trim() == saved;
                            if level == &self.settings.context {
                                if self.settings.fields.get(key).is_some_and(matches) {
                                    self.settings.fields.remove(key);
                                }
                            } else {
                                let draft = (level.clone(), key.clone());
                                if self.settings.scoped_drafts.get(&draft).is_some_and(matches) {
                                    self.settings.scoped_drafts.remove(&draft);
                                }
                            }
                        } else {
                            self.settings.fields.remove(key);
                        }
                        if key == ftll_protocol::usage::PRICES {
                            self.prices_saved();
                        }
                    }
                }
            }
            Ok(_) => {}
            Err(error) if error.code == ErrorCode::Conflict => {
                self.settings.error =
                    Some(self.tr("Settings changed somewhere else first. They show as they are now; make your change again.").into());
                self.read_settings();
            }
            Err(error) => {
                self.settings.error = Some(match asked {
                    Asked::Get => localized!(
                        self,
                        "Could not read the construct's settings: {}",
                        "No se pudieron leer los ajustes del constructo: {}",
                        error.message
                    ),
                    Asked::Set { key, .. } => localized!(
                        self,
                        "Could not change {}: {}",
                        "No se pudo cambiar {}: {}",
                        settings::def(&key).map_or(key.as_str(), |def| def.title),
                        error.message
                    ),
                });
            }
        }
    }
}

/// Refresh visible timestamps once a minute and apply theme changes.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    const MINUTE: rune::WakeKey = rune::WakeKey::new(u64::from_be_bytes(*b"settings"));
    if let Some(key) = s.settings.reveal.take() {
        tx.scroll_into_view(key);
    }
    let mut moved_search = false;
    if !s.sidebar.settings {
        s.settings.directory = None;
    } else if s
        .settings
        .directory
        .as_ref()
        .is_some_and(|input| !input.text.is_empty())
    {
        s.settings.query = s.settings.directory.take();
        tx.focus("settings-search", false);
        moved_search = true;
    }
    backups::poll(s, now, tx);
    updates::poll(s, now, tx);
    let saved = backups::poll_save(s, now, tx);
    // Only live clients need a timer. Static previews have no outbox and scenes
    // can pin the sidebar clock to a fixed time.
    let visible = s.sidebar.settings
        && s.outbox.is_some()
        && s.sidebar.clock.is_none()
        && !s.settings.searching()
        && matches!(
            s.settings.page,
            Page::Accounts | Page::Backups | Page::Diagnostics | Page::ThisMac | Page::Updates
        );
    let tick = visible && s.settings.next_minute.is_some_and(|due| now >= due);
    if visible {
        let due = s.settings.next_minute.get_or_insert(now + 60.0);
        if tick {
            *due = now + 60.0;
            s.settings.clock = Some(s.sidebar.now());
        }
        tx.wake_at_key(MINUTE, *due);
    } else if s.settings.next_minute.take().is_some() {
        tx.cancel_wake(MINUTE);
        s.settings.clock = None;
    }
    if std::mem::take(&mut s.settings.providers.open_browser) && s.sidebar.settings {
        s.open_sign_in_page(tx);
    }
    // Rail navigation and search can hide the page without calling close_settings.
    if s.settings.preference == Some("boat") && (!s.sidebar.settings || !s.settings.shows_machines()) {
        s.leave_boat_settings();
        return true;
    }
    if s.settings.usage.edit.is_some()
        && (!s.sidebar.settings || s.settings.page != Page::Usage || s.settings.searching())
    {
        s.close_price();
        return true;
    }
    if s.settings.secrets.editing()
        && (!s.sidebar.settings || s.settings.page != Page::Secrets || s.settings.searching())
    {
        s.settings.secrets.dismiss();
        return true;
    }
    if s.settings.slack.as_ref().is_some_and(|picker| !picker.current(s)) {
        s.settings.slack = None;
        return true;
    }
    match s.settings.scheme.take() {
        Some(scheme) => {
            s.set_scheme(scheme, tx);
            true
        }
        None => tick || saved || moved_search,
    }
}

/// Escape leaves a sheet, then a search, then the screen. (⌘, is the keys module's.)
pub fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if s.sidebar.settings
        && s.keys.page
        && s.settings.directory.is_none()
        && !s.settings.searching()
        && !s.palette.open
    {
        if s.keys.recording.is_some() {
            return crate::keys::settings::on_key_preview(s, key, tx);
        }
        if rune::Chord::parse("mod+f").expect("find command").matches(key) {
            tx.scroll_into_view("keys-filter");
            tx.focus("keys-filter", false);
            return true;
        }
        if key.key == rune::Key::Escape && !s.keys.filter.text.is_empty() {
            s.keys.filter = TextEdit::default();
            return true;
        }
    }
    if s.settings.updates.review.is_some() {
        if key.key == rune::Key::Escape {
            s.settings.updates.review = None;
        }
        return matches!(key.key, rune::Key::Escape | rune::Key::Enter);
    }
    // ↵ runs the open sheet's primary action.
    if s.sidebar.settings && key.key == rune::Key::Enter && !key.mods.cmd {
        if s.boat_replace_visible() {
            s.connect_boat();
            return true;
        }
        if s.settings.secrets.replacing.is_some() {
            s.save_secret();
            return true;
        }
        if let Some(flow) = &s.settings.providers.sign_in {
            match &flow.step {
                providers::Step::Waiting(login) if login.paste => s.submit_sign_in_code(),
                providers::Step::Waiting(_) => s.open_sign_in_page(tx),
                providers::Step::Expired | providers::Step::Failed(_) if flow.start.is_some() => {
                    s.retry_sign_in()
                }
                _ => s.close_sign_in(),
            }
            return true;
        }
        if s.settings.usage.edit.is_some() {
            s.save_price(false);
            return true;
        }
        if s.settings.tools.form.is_some() {
            s.save_tool();
            return true;
        }
        if s.settings.accounts.sheet.is_some() {
            s.submit_account_sheet();
            return true;
        }
    }
    if !s.sidebar.settings || key.key != rune::Key::Escape {
        return false;
    }
    if s.settings.directory.take().is_some() || s.settings.query.take().is_some() {
        return true;
    }
    if s.boat_replace_visible() {
        s.dismiss_boat_key();
        return true;
    }
    if s.settings.preference == Some("boat") {
        if s.boat.disconnecting {
            s.cancel_boat_disconnect();
        } else {
            s.leave_boat_settings();
        }
        return true;
    }
    if let Some(open) = s.settings.preference.take() {
        if open == "machine" {
            s.settings_context(Level::Global);
        }
        if open == "slack" {
            s.settings.slack = None;
        }
        return true;
    } else if s.settings.secrets.editing() {
        s.settings.secrets.dismiss();
    } else if s.settings.providers.sign_in.is_some() {
        s.close_sign_in();
    } else if s.settings.accounts.sheet.is_some() {
        s.close_account_sheet();
    } else if s.settings.usage.edit.is_some() {
        s.close_price();
    } else if s.settings.tools.form.is_some() {
        s.settings.tools.form = None;
    } else if s.settings.repositories.take().is_some() {
        return true;
    } else if s.settings.slack.is_some() {
        s.settings.slack = None;
    // Roles (O2): Escape is Cancel on Remove's confirm.
    } else if s.settings.this_mac.confirming && s.settings.page == Page::ThisMac {
        s.close_remove_confirm();
    } else if s.settings.this_mac.changing && s.settings.page == Page::ThisMac {
        if !s.settings.this_mac.switching {
            s.settings.this_mac.changing = false;
        }
    } else if s.settings.page == Page::Backups && s.settings.backups.dismiss_retention() {
        return true;
    } else {
        s.close_settings();
    }
    true
}
