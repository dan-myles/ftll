//! Providers and models on one machine: what its OpenCode knows, turning providers off, models
//! added by hand, and the sign-in flow the Accounts page starts ([`super::accounts`]).
//!
//! Everything is asked of the machine through the commander (`provider.*`). A sign-in starts with
//! `account.sign_in`, which answers with the machine running OpenCode's own flow: the app shows
//! the page and the code, opens the browser itself only when that machine is the one the app runs
//! on, and waits on that machine for OpenCode to say the sign-in finished. That machine hands the
//! login to the commander, which gives it to every machine. Answers are bound to the request that
//! asked, so a closed or restarted flow ignores late ones.

use crate::i18n::Translate;
use std::collections::HashMap;

use ftll_client::Update;
use ftll_protocol::credential;
use ftll_protocol::provider::{self, Catalog, SignIn, SignInState};
use ftll_protocol::settings::{CustomModel, Level};
use ftll_protocol::{Command, MachineId, Reply, RequestId};
use rune::{TextEdit, Tx};
use serde_json::Value;

use crate::app::State;

/// What the Providers page holds.
#[derive(Default)]
pub struct Providers {
    /// The machine's catalog, as it last answered.
    pub catalog: Option<Catalog>,
    /// The list request out now, if one is.
    pub loading: Option<RequestId>,
    pub error: Option<String>,
    /// Filters the providers that aren't set up yet.
    pub filter: TextEdit,
    /// The provider whose models show.
    pub open: Option<String>,
    pub sign_in: Option<Flow>,
    /// Consumed once by the Settings host on the reply to Open browser.
    pub(super) open_browser: bool,
    asked: HashMap<RequestId, Asked>,
}

/// A sign-in on screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Flow {
    pub provider: String,
    pub name: String,
    pub machine: Option<MachineId>,
    pub step: Step,
    /// The request whose answer moves the flow; any other is stale.
    pub request: Option<RequestId>,
    /// The code pasted back, for a flow that wants one.
    pub code: TextEdit,
    /// The browser couldn't be opened; the page's address shows to copy.
    pub open_failed: bool,
    /// The `account.sign_in` that started it, sent again by Try again.
    pub start: Option<credential::Command>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Starting,
    Waiting(SignIn),
    Done,
    Failed(String),
    Expired,
}

#[derive(Debug, Clone, PartialEq)]
enum Asked {
    List,
    Flow,
    Cancel,
}

/// The machine the page shows: the screen's machine, else the home machine (`None` lets the
/// commander pick it).
pub fn machine(s: &State) -> Option<MachineId> {
    match &s.settings.context {
        Level::Machine { machine } => Some(machine.clone()),
        _ => crate::machines::home(s).cloned(),
    }
}

/// Whether the page's machine is the one this app runs on: the home machine of a commander on
/// this machine. Only then does the app open a browser for a sign-in.
pub fn is_local(s: &State, flow: &Flow) -> bool {
    let remote = s.machines.connector.as_ref().and_then(|c| c.remote());
    let home = crate::machines::home(s);
    remote.is_none() && (flow.machine.is_none() || flow.machine.as_ref() == home)
}

/// Providers turned off where the screen shows settings.
pub fn disabled(s: &State) -> Vec<String> {
    super::resolved(s, "providers.disabled")
        .and_then(|r| serde_json::from_value(r.value).ok())
        .unwrap_or_default()
}

/// Models added by hand, where the screen shows settings.
pub fn custom(s: &State) -> Vec<CustomModel> {
    super::resolved(s, "models.custom")
        .and_then(|r| serde_json::from_value(r.value).ok())
        .unwrap_or_default()
}

impl Providers {
    /// Motion (A1): whether `request` is a sign-in started or cancelled, not the list read.
    pub(crate) fn waits_on(&self, request: &RequestId) -> bool {
        matches!(self.asked.get(request), Some(Asked::Flow | Asked::Cancel))
    }
}

impl State {
    fn ask_provider(&mut self, command: provider::Command, asked: Asked) -> Option<RequestId> {
        let id = self.send(Command::Provider(command))?;
        self.settings.providers.asked.insert(id.clone(), asked);
        Some(id)
    }

    /// Asks the page's machine for its providers again.
    pub fn list_providers(&mut self) {
        if self.outbox.is_none() {
            return;
        }
        let machine = machine(self);
        if self
            .settings
            .providers
            .catalog
            .as_ref()
            .is_some_and(|c| machine.as_ref().is_some_and(|m| m != &c.machine))
        {
            self.settings.providers.catalog = None;
        }
        self.settings.providers.loading = self.ask_provider(provider::Command::List { machine }, Asked::List);
    }

    // Turning providers off

    /// Turns provider `id` on or off where the screen shows settings.
    pub fn set_provider_on(&mut self, id: &str, on: bool) {
        let mut off = disabled(self);
        off.retain(|p| p != id);
        if !on {
            off.push(id.to_owned());
            off.sort();
        }
        self.set_setting("providers.disabled", Some(Value::from(off)));
    }

    pub fn toggle_provider_models(&mut self, id: &str) {
        let p = &mut self.settings.providers;
        p.open = if p.open.as_deref() == Some(id) {
            None
        } else {
            Some(id.to_owned())
        };
    }

    // Custom models

    /// Adds the model typed as `provider/model`, with its name.
    pub fn add_custom_model(&mut self) {
        let typed = self
            .settings
            .fields
            .get("custom-model")
            .map(|e| e.text.trim())
            .unwrap_or_default();
        let Some((provider, id)) = typed
            .split_once('/')
            .filter(|(p, m)| !p.is_empty() && !m.is_empty())
        else {
            self.settings.error = Some("Type the model as provider/model, such as opencode/my-model".into());
            return;
        };
        let mut models = custom(self);
        models.retain(|m| !(m.provider == provider && m.id == id));
        models.push(CustomModel {
            provider: provider.to_owned(),
            id: id.to_owned(),
            name: self
                .settings
                .fields
                .get("custom-name")
                .map(|e| e.text.trim().to_owned())
                .unwrap_or_default(),
        });
        let value = serde_json::to_value(models).unwrap_or_default();
        self.set_setting("models.custom", Some(value));
        if self.settings.error.is_none() {
            self.settings.fields.remove("custom-model");
            self.settings.fields.remove("custom-name");
            self.settings.preference = None;
        }
    }

    pub fn remove_custom_model(&mut self, provider: &str, id: &str) {
        let mut models = custom(self);
        models.retain(|m| !(m.provider == provider && m.id == id));
        let value = (!models.is_empty()).then(|| serde_json::to_value(models).unwrap_or_default());
        self.set_setting("models.custom", value);
    }

    // Signing in

    /// Starts the sign-in `command` (an `account.sign_in`) for `provider`, named `name`: the
    /// sheet shows it from here.
    pub(crate) fn start_account_flow(&mut self, command: credential::Command, provider: &str, name: &str) {
        let request = match command.validate() {
            Ok(()) => self.ask_flow(Command::Account(command.clone())),
            Err(error) => {
                self.notice = Some(ftll_design::theme::text::sentence(&error));
                None
            }
        };
        let step = match request {
            Some(_) => Step::Starting,
            None => Step::Failed(
                self.notice
                    .take()
                    .unwrap_or_else(|| self.tr("Not connected yet.").into()),
            ),
        };
        self.close_account_sheet();
        self.settings.providers.open_browser = false;
        self.settings.providers.sign_in = Some(Flow {
            provider: provider.to_owned(),
            name: name.to_owned(),
            machine: None,
            step,
            request,
            code: TextEdit::default().secure(),
            open_failed: false,
            start: Some(command),
        });
    }

    /// Starts the flow again the way it started.
    pub fn retry_sign_in(&mut self) {
        let Some(flow) = self.settings.providers.sign_in.take() else {
            return;
        };
        if let Some(command) = flow.start {
            self.start_account_flow(command, &flow.provider, &flow.name);
        }
    }

    fn ask_flow(&mut self, command: Command) -> Option<RequestId> {
        let id = self.send(command)?;
        self.settings.providers.asked.insert(id.clone(), Asked::Flow);
        Some(id)
    }

    /// Closes the sign-in. One still waiting is cancelled on the machine.
    pub fn close_sign_in(&mut self) {
        self.settings.providers.open_browser = false;
        let Some(flow) = self.settings.providers.sign_in.take() else {
            return;
        };
        if let Step::Waiting(sign_in) = flow.step {
            self.ask_provider(
                provider::Command::SignInCancel {
                    machine: flow.machine,
                    provider: flow.provider,
                    attempt: sign_in.attempt,
                },
                Asked::Cancel,
            );
        }
    }

    /// Opens the sign-in page in this machine's browser. Only offered when the machine signing
    /// in is this one.
    pub fn open_sign_in_page(&mut self, tx: &mut Tx) {
        let Some(flow) = &self.settings.providers.sign_in else {
            return;
        };
        let Step::Waiting(sign_in) = &flow.step else {
            return;
        };
        if !is_local(self, flow) || sign_in.url.is_empty() {
            return;
        }
        let url = sign_in.url.clone();
        let attempt = sign_in.attempt.clone();
        let opened = tx.open_url_then(&url, move |s: &mut State, result, _| {
            if result.is_err()
                && let Some(flow) = &mut s.settings.providers.sign_in
                && matches!(&flow.step, Step::Waiting(current) if current.attempt == attempt)
            {
                flow.open_failed = true;
            }
        });
        if opened.is_err()
            && let Some(flow) = &mut self.settings.providers.sign_in
        {
            flow.open_failed = true;
        }
    }

    /// Sends the code the provider's page showed, for a flow that asks for it back.
    pub fn submit_sign_in_code(&mut self) {
        let Some(flow) = &self.settings.providers.sign_in else {
            return;
        };
        let Step::Waiting(sign_in) = &flow.step else {
            return;
        };
        if !sign_in.paste || flow.request.is_some() {
            return;
        }
        let code = flow.code.text.trim().to_owned();
        if code.is_empty() {
            return;
        }
        let command = provider::Command::SignInCode {
            machine: flow.machine.clone(),
            provider: flow.provider.clone(),
            attempt: sign_in.attempt.clone(),
            code,
        };
        let request = self.ask_provider(command, Asked::Flow);
        if let Some(flow) = &mut self.settings.providers.sign_in {
            flow.code.clear();
            flow.request = request;
        }
    }

    /// Asks the machine to wait for the flow to move.
    fn wait_sign_in(&mut self) {
        let Some(flow) = &self.settings.providers.sign_in else {
            return;
        };
        let Step::Waiting(sign_in) = &flow.step else {
            return;
        };
        let command = provider::Command::SignInWait {
            machine: flow.machine.clone(),
            provider: flow.provider.clone(),
            attempt: sign_in.attempt.clone(),
        };
        let request = self.ask_provider(command, Asked::Flow);
        if let Some(flow) = &mut self.settings.providers.sign_in {
            flow.request = request;
        }
    }

    // Answers

    pub(crate) fn providers_update(&mut self, update: &Update) {
        let language = self.keys.remembered.language;
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let Some(asked) = self.settings.providers.asked.remove(request) else {
            return;
        };
        match asked {
            Asked::List => {
                if self.settings.providers.loading.as_ref() != Some(request) {
                    return;
                }
                self.settings.providers.loading = None;
                match outcome {
                    Ok(Reply::Provider(provider::Reply::Catalog { catalog })) => {
                        self.settings.providers.catalog = Some(catalog.clone());
                        self.settings.providers.error = None;
                        if self.sidebar.settings
                            && !self.settings.searching()
                            && self.settings.preference == Some("models.default")
                        {
                            self.settings.reveal = Some("chat-model-options");
                        }
                    }
                    Ok(_) => {}
                    Err(error) => self.settings.providers.error = Some(error.message.clone()),
                }
            }
            Asked::Cancel => {}
            Asked::Flow => {
                let Some(flow) = self
                    .settings
                    .providers
                    .sign_in
                    .as_mut()
                    .filter(|f| f.request.as_ref() == Some(request))
                else {
                    return;
                };
                flow.request = None;
                let wait = match outcome {
                    Ok(Reply::Provider(provider::Reply::SignIn { sign_in })) => {
                        // The wait, the code and a cancel go to the machine running the flow.
                        self.settings.providers.open_browser = self.sidebar.settings
                            && !self.onboarding.open
                            && matches!(flow.step, Step::Starting);
                        flow.machine = Some(sign_in.machine.clone());
                        flow.step = Step::Waiting(sign_in.clone());
                        // A flow that wants its code pasted back waits for the user, not here.
                        !sign_in.paste
                    }
                    Ok(Reply::Provider(provider::Reply::SignInState { state })) => match state {
                        SignInState::Pending => true,
                        SignInState::Complete => {
                            flow.step = Step::Done;
                            self.list_providers();
                            self.account_signed_in();
                            false
                        }
                        SignInState::Failed { message } => {
                            flow.step = Step::Failed(message.clone());
                            false
                        }
                        SignInState::Expired => {
                            flow.step = Step::Expired;
                            false
                        }
                    },
                    Ok(_) => {
                        flow.step = Step::Failed(
                            language
                                .tr("The machine answered something FTLL doesn't know.")
                                .into(),
                        );
                        false
                    }
                    Err(error) => {
                        flow.step = Step::Failed(ftll_design::theme::text::sentence(&error.message));
                        false
                    }
                };
                if wait {
                    self.wait_sign_in();
                }
            }
        }
    }
}
