//! Only app-authored labels belong here. Do not look up rendered strings: a
//! project named "Settings" or a message saying "Send" is still user content.

mod es;
pub(crate) mod native;
pub(crate) use es::lookup as spanish;

use crate::State;
use crate::theme::{Language, Theme};
use rune::AppHandle;
use std::sync::{Arc, Mutex, Weak};

#[derive(Default, Clone)]
pub(crate) struct Windows(Arc<Mutex<Vec<Weak<AppHandle<State>>>>>);

impl State {
    pub(crate) fn register_window(&mut self, app: AppHandle<State>) {
        let app = Arc::new(app);
        let mut windows = self.keys.windows.0.lock().unwrap();
        windows.retain(|handle| handle.strong_count() > 0);
        windows.push(Arc::downgrade(&app));
        self.keys.app = Some(app);
    }

    fn apply_language(&mut self, language: Language) {
        self.keys.remembered.language = language;
        self.a11y.touch();
        self.save_remembered();
        crate::keys::menu::sync(self);
    }

    pub(crate) fn set_language(&mut self, language: Language) {
        if self.language() == language {
            return;
        }
        self.apply_language(language);
        let Some(current) = &self.keys.app else { return };
        let windows = self.keys.windows.0.lock().unwrap().clone();
        for app in windows.iter().filter_map(Weak::upgrade) {
            if !Arc::ptr_eq(current, &app) {
                app.update(move |state, _| state.apply_language(language));
            }
        }
    }
}

pub(crate) trait Translate {
    fn language(&self) -> Language;

    fn tr(&self, en: &'static str) -> &'static str {
        match self.language() {
            Language::English => en,
            Language::Spanish => es::lookup(en).unwrap_or(en),
        }
    }
}

impl Translate for Theme {
    fn language(&self) -> Language {
        self.language
    }
}

impl Translate for State {
    fn language(&self) -> Language {
        self.keys.remembered.language
    }
}

impl Translate for Language {
    fn language(&self) -> Language {
        *self
    }
}

/// Keep the two format strings together. Rust checks both sets of arguments,
/// including implicit captures, and formats only the selected one.
macro_rules! localized {
    ($view:expr, $en:literal, $es:literal $(, $arg:expr)* $(,)?) => {
        match $view.language() {
            $crate::theme::Language::English => format!($en $(, $arg)*),
            $crate::theme::Language::Spanish => format!($es $(, $arg)*),
        }
    };
}
