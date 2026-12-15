//! Dogfood follow-ups (F3): the default model after the first account.
//!
//! A fresh install starts new threads on OpenCode's free fallback (`opencode/big-pickle`). When
//! the first account is connected (in onboarding or Settings) and the default is still that
//! fallback, the default becomes the account's first model, and the step says so in one line.
//!
//! - It starts only when the account list this app read went from empty to not empty, so a
//!   commander that already had accounts never changes.
//! - The default counts as still the fallback when the commander has no `models.default`
//!   anywhere, and the machine's harness names no default of its own other than the fallback. A
//!   model the user picked is never replaced.
//! - The value is set with `expect` at the revision it was read at: a pick made meanwhile (here,
//!   in another app, or by an agent) refuses the change, and the next read sees the pick and
//!   stops. At most [`TRIES`] reads.
//! - The model: an endpoint's first; for a key or a login, its provider's first in the machine's
//!   catalog, asked again once the account reached the machines.

use crate::i18n::Translate;
use ftll_client::Update;
use ftll_protocol::credential::{AccountId, Applied};
use ftll_protocol::hub::project::FALLBACK_MODEL;
use ftll_protocol::settings::{self, Level};
use ftll_protocol::{Command, ErrorCode, Reply, RequestId};
use serde_json::Value;

use crate::app::State;

/// The key the default model is kept under.
const KEY: &str = "models.default";

/// How many times a refused set is read and tried again.
const TRIES: u8 = 3;

/// Where it stands.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum FirstModel {
    /// Nothing to do: no first account seen, or it was settled.
    #[default]
    Idle,
    /// The first account arrived; its model, the commander's values and the machine's catalog
    /// are on their way.
    Waiting {
        account: AccountId,
        /// The catalog was asked again after the account reached the machines.
        catalog_asked: bool,
        tries: u8,
        /// A set at this revision was refused: only newer values count.
        refused_at: Option<u64>,
    },
    /// The set is out.
    Setting {
        account: AccountId,
        model: String,
        request: RequestId,
        tries: u8,
        rev: u64,
    },
    /// New threads use `model` now: the line the account step shows.
    Set { model: String },
}

impl FirstModel {
    /// The model new threads now use, when this set it.
    pub fn set(&self) -> Option<&str> {
        match self {
            FirstModel::Set { model } => Some(model),
            _ => None,
        }
    }
}

/// The line under the accounts: what new threads use now, and where to change it.
pub fn line(s: &State) -> Option<String> {
    let model = s.settings.first_model.set()?;
    let short = model.split_once('/').map_or(model, |(_, m)| m);
    Some(localized!(
        s,
        "New threads use {short}. Change it in Settings, Providers and models.",
        "Los hilos nuevos usan {short}. Puedes cambiarlo en Ajustes, Proveedores y modelos."
    ))
}

impl State {
    /// The account list arrived: the first account starts the change. `before` is the list as it
    /// was.
    pub(crate) fn first_model_listed(&mut self, before_empty: bool) {
        if !before_empty || self.settings.first_model != FirstModel::Idle {
            return;
        }
        let Some(first) = self.settings.accounts.list.as_ref().and_then(|l| l.first()) else {
            return;
        };
        self.settings.first_model = FirstModel::Waiting {
            account: first.id.clone(),
            catalog_asked: false,
            tries: 0,
            refused_at: None,
        };
        self.read_settings();
        if self.settings.providers.loading.is_none() {
            self.list_providers();
        }
    }

    /// Moves it on with what is known now. Called after every answer settings take.
    pub(crate) fn first_model_step(&mut self) {
        let FirstModel::Waiting {
            account,
            catalog_asked,
            tries,
            refused_at,
        } = self.settings.first_model.clone()
        else {
            return;
        };
        let Some(found) = self.settings.accounts.account(&account).cloned() else {
            // Removed before it settled.
            self.settings.first_model = FirstModel::Idle;
            return;
        };
        let (Some(values), Some(catalog)) = (&self.settings.commander, &self.settings.providers.catalog)
        else {
            return;
        };
        if refused_at.is_some_and(|at| values.rev <= at) {
            return;
        }
        // A model someone picked, on the commander or in the harness, stays.
        let picked = values.entries.iter().any(|e| e.key == KEY)
            || catalog
                .default_model
                .as_deref()
                .is_some_and(|m| m != FALLBACK_MODEL);
        if picked {
            self.settings.first_model = FirstModel::Idle;
            return;
        }
        let rev = values.rev;
        let Some(model) = super::accounts::model_of(self, &found) else {
            let reached = !found.machines.iter().any(|m| m.applied == Applied::Pending);
            if found.endpoint.is_some()
                || (reached && catalog_asked && self.settings.providers.loading.is_none())
            {
                // Nothing to name: the fallback stays.
                self.settings.first_model = FirstModel::Idle;
            } else if reached && !catalog_asked && self.settings.providers.loading.is_none() {
                self.settings.first_model = FirstModel::Waiting {
                    account,
                    catalog_asked: true,
                    tries,
                    refused_at,
                };
                self.list_providers();
            }
            return;
        };
        if settings::def(KEY).is_some_and(|def| def.check(&Value::from(model.as_str())).is_err()) {
            self.settings.first_model = FirstModel::Idle;
            return;
        }
        let command = Command::Settings(settings::Command::Set {
            key: KEY.to_owned(),
            level: Level::Global,
            value: Some(Value::from(model.as_str())),
            expect: Some(rev),
        });
        self.settings.first_model = match self.send(command) {
            Some(request) => FirstModel::Setting {
                account,
                model,
                request,
                tries,
                rev,
            },
            None => FirstModel::Idle,
        };
    }

    /// The answer to the set.
    pub(crate) fn first_model_update(&mut self, update: &Update) {
        let FirstModel::Setting {
            account,
            model,
            request,
            tries,
            rev,
        } = self.settings.first_model.clone()
        else {
            return;
        };
        match update {
            Update::Replied { request: r, reply } if *r == request => {
                if let Reply::Settings(settings::Reply::Values { values }) = reply {
                    let newer = self
                        .settings
                        .commander
                        .as_ref()
                        .is_none_or(|known| values.rev >= known.rev);
                    if newer {
                        self.settings.commander = Some(values.clone());
                    }
                }
                self.settings.first_model = FirstModel::Set { model };
            }
            // Refused because the values moved (a pick may have come first): read them again and
            // look again, a few times. Any other failure leaves the fallback as it is.
            Update::Failed {
                request: r, error, ..
            } if *r == request => {
                self.settings.first_model = if error.code == ErrorCode::Conflict && tries + 1 < TRIES {
                    self.read_settings();
                    FirstModel::Waiting {
                        account,
                        catalog_asked: true,
                        tries: tries + 1,
                        refused_at: Some(rev),
                    }
                } else {
                    FirstModel::Idle
                };
            }
            _ => {}
        }
    }
}
