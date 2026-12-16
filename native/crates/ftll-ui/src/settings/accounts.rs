//! Accounts (`docs/BYOK.md` §4.4): the keys, subscription logins and endpoints the commander keeps
//! and gives every machine. Everything is asked of the commander (`account.*`); the app never
//! holds a value it got back, because the commander never sends one.
//!
//! - The list is read when the page opens, after every answer to a change made here, and every
//!   [`POLL`] seconds while a sign-in or a machine's copy is still on its way. Only the newest list
//!   request's answer is taken.
//! - The add sheet's key field is a secure [`TextEdit`]: drawn as dots, never in `Debug`, hashed by
//!   its length only, and wiped when the key is sent and when the sheet closes.
//! - A sign-in runs as the Providers page's does ([`super::providers::Flow`]): `account.sign_in`
//!   answers like `provider.sign_in`, and the wait, code and cancel go to the machine it names.
//!
//! Every answer is bound to the request that asked; a late one for a closed sheet is dropped.

use crate::i18n::Translate;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use ftll_client::Update;
use ftll_protocol::credential::{
    self, Account, AccountId, Applied, Endpoint, EndpointModel, Kind, Local, Scope, Secret,
    State as Standing, Where,
};
use ftll_protocol::provider::{Method, MethodKind, MethodQuestion, Provider};
use ftll_protocol::{Command, MachineId, Reply, RequestId};
use rune::TextEdit;

use crate::app::State;
use ftll_design::theme::text::sentence;

/// Seconds between list requests while something is on its way.
pub const POLL: f64 = 2.0;
/// Seconds to keep listing after a sign-in finished, while the commander takes the login in.
const AFTER_SIGN_IN: f64 = 20.0;
const ACCOUNT_WAKE: rune::WakeKey = rune::WakeKey::new(u64::from_be_bytes(*b"accounts"));

/// The ways to add an account, in the order the sheet offers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Path {
    #[default]
    SignIn,
    Key,
    Endpoint,
    Import,
}

impl Path {
    pub const ALL: [Path; 4] = [Path::SignIn, Path::Key, Path::Endpoint, Path::Import];

    pub fn label(self) -> &'static str {
        match self {
            Path::SignIn => "Sign in",
            Path::Key => "Paste a key",
            Path::Endpoint => "Custom endpoint",
            Path::Import => "Import",
        }
    }
}

/// The sheet open over the Accounts page.
#[derive(Debug, Clone, PartialEq)]
pub enum Sheet {
    /// Pick the kind of account before asking a machine for any details.
    Choose,
    /// Adding one, by the path chosen.
    Add,
    /// One account's name, machines and where it is active, and removing it.
    Manage {
        id: AccountId,
        removing: bool,
        original_label: String,
        original_machines: BTreeSet<MachineId>,
    },
}

#[derive(Debug, Clone, PartialEq)]
enum Asked {
    List,
    /// An add, an import or a sign-in start: the sheet's one request.
    Sheet,
    /// Both edits were submitted together. Only send the scope after the rename succeeds.
    RenameThenScope {
        id: AccountId,
        label: String,
        scope: Scope,
    },
    Local,
    /// A change to one account from its row or the manage sheet.
    Change,
}

/// What the Accounts page holds.
pub struct Accounts {
    /// Subscriptions shows only browser logins from this same list.
    pub(super) subscriptions: bool,
    /// Every account, as the commander last listed them; `None` until it answered.
    pub list: Option<Vec<Account>>,
    /// The latest allowance per login. A replaced login cannot inherit its old meter.
    pub usage: BTreeMap<AccountId, credential::Usage>,
    pub(super) usage_request: Option<RequestId>,
    usage_due: f64,
    /// The earlier of the next list and usage refreshes, while visible.
    wake: Option<f64>,
    /// The list request out now.
    pub loading: Option<RequestId>,
    /// The app clock now, and when the last list was asked.
    now: f64,
    asked_at: f64,
    /// When the last sign-in finished, to keep listing while the commander takes it in.
    signed_in_at: Option<f64>,
    pub error: Option<String>,
    pub sheet: Option<Sheet>,
    // The add sheet
    pub path: Path,
    /// Narrows the providers to pick from.
    pub filter: TextEdit,
    /// The provider chosen.
    pub provider: Option<String>,
    /// The sign-in method chosen, by its id.
    pub method: Option<String>,
    /// Answers to the method's questions, by key.
    pub answers: BTreeMap<String, TextEdit>,
    pub label: TextEdit,
    /// The key: secure, cleared on submit and on close.
    pub key: TextEdit,
    pub endpoint_name: TextEdit,
    pub endpoint_url: TextEdit,
    pub endpoint_models: TextEdit,
    /// The machine to import from, and what it holds.
    pub import_from: Option<MachineId>,
    pub local: Option<Vec<Local>>,
    pub picked: BTreeSet<String>,
    /// The sheet's request in flight: an add, an import, a sign-in start.
    pub saving: Option<RequestId>,
    pub local_ask: Option<RequestId>,
    pub sheet_error: Option<String>,
    // The manage sheet
    pub rename: TextEdit,
    /// The machines it goes to, as edited; empty is every machine.
    pub machines: BTreeSet<MachineId>,
    asked: HashMap<RequestId, Asked>,
}

impl Default for Accounts {
    fn default() -> Self {
        Self {
            subscriptions: false,
            list: None,
            usage: BTreeMap::new(),
            usage_request: None,
            usage_due: 0.0,
            wake: None,
            loading: None,
            now: 0.0,
            asked_at: f64::NEG_INFINITY,
            signed_in_at: None,
            error: None,
            sheet: None,
            path: Path::default(),
            filter: TextEdit::default(),
            provider: None,
            method: None,
            answers: BTreeMap::new(),
            label: TextEdit::default(),
            key: secure_field(),
            endpoint_name: TextEdit::default(),
            endpoint_url: TextEdit::default(),
            endpoint_models: TextEdit::default(),
            import_from: None,
            local: None,
            picked: BTreeSet::new(),
            saving: None,
            local_ask: None,
            sheet_error: None,
            rename: TextEdit::default(),
            machines: BTreeSet::new(),
            asked: HashMap::new(),
        }
    }
}

fn secure_field() -> TextEdit {
    TextEdit::default().secure()
}

impl Accounts {
    pub fn account(&self, id: &AccountId) -> Option<&Account> {
        self.list.as_ref()?.iter().find(|a| &a.id == id)
    }

    /// Whether something the page shows is still on its way: a machine's copy, or a login the
    /// commander is taking in.
    fn settling(&self, now: f64, signing_in: bool) -> bool {
        signing_in
            || self.signed_in_at.is_some_and(|at| now - at < AFTER_SIGN_IN)
            || self.list.as_ref().is_some_and(|list| {
                list.iter()
                    .any(|a| a.machines.iter().any(|m| m.applied == Applied::Pending))
            })
    }

    /// Wipes the key and the sheet's fields, and forgets its request.
    fn reset_sheet(&mut self) {
        self.key.clear();
        self.key = secure_field();
        self.filter = TextEdit::default();
        self.provider = None;
        self.method = None;
        self.answers.clear();
        self.label = TextEdit::default();
        self.endpoint_name = TextEdit::default();
        self.endpoint_url = TextEdit::default();
        self.endpoint_models = TextEdit::default();
        self.import_from = None;
        self.local = None;
        self.picked.clear();
        self.saving = None;
        self.local_ask = None;
        self.sheet_error = None;
        self.rename = TextEdit::default();
        self.machines.clear();
    }
}

// What the page shows

/// A provider's name, from the catalog, an endpoint's own, or its id.
pub fn provider_name(s: &State, integration: &str) -> String {
    if let Some(p) = catalog_provider(s, integration) {
        return p.name.clone();
    }
    let endpoint = s
        .settings
        .accounts
        .list
        .iter()
        .flatten()
        .find_map(|a| a.endpoint.as_ref().filter(|e| e.id == integration));
    match endpoint {
        Some(e) => e.name.clone(),
        None => integration.to_owned(),
    }
}

pub(crate) fn subscription_name(id: &str, fallback: String) -> String {
    match id {
        "openai" | "codex" => "Codex".into(),
        "anthropic" => "Claude".into(),
        "google-antigravity" => "Antigravity".into(),
        _ => fallback,
    }
}

pub(crate) fn login_label(s: &State, a: &Account) -> String {
    if let Some(endpoint) = &a.endpoint {
        return endpoint.name.clone();
    }
    let provider = provider_name(s, &a.integration);
    let title = if a.kind == Kind::Oauth {
        subscription_name(&a.integration, provider.clone())
    } else {
        provider.clone()
    };
    if a.label.is_empty() || a.label == title || a.label == provider {
        title
    } else {
        format!("{title} · {}", a.label)
    }
}

pub fn catalog_provider<'a>(s: &'a State, id: &str) -> Option<&'a Provider> {
    s.settings
        .providers
        .catalog
        .as_ref()?
        .providers
        .iter()
        .find(|p| p.id == id)
}

/// The methods FTLL can start a sign-in with: browser and device flows the harness names.
pub fn sign_in_methods(p: &Provider) -> impl Iterator<Item = &Method> {
    p.methods
        .iter()
        .filter(|m| m.kind == MethodKind::Oauth && m.id.is_some())
}

/// The questions of `method` asked now: those without a condition, and those whose condition
/// the answers so far meet.
pub fn questions<'a>(method: &'a Method, answers: &BTreeMap<String, TextEdit>) -> Vec<&'a MethodQuestion> {
    method
        .questions
        .iter()
        .filter(|q| match &q.when {
            None => true,
            Some((key, value)) => answers.get(key).is_some_and(|a| a.text == *value),
        })
        .collect()
}

/// The method chosen in the sheet, on the provider chosen.
pub fn chosen_method(s: &State) -> Option<&Method> {
    let a = &s.settings.accounts;
    let p = catalog_provider(s, a.provider.as_deref()?)?;
    let mut methods = sign_in_methods(p);
    match &a.method {
        Some(id) => methods.find(|m| m.id.as_ref() == Some(id)),
        None => methods.next(),
    }
}

/// The account agents use for `integration` and its label, when the provider has more than one:
/// what the model picker shows beside the provider.
pub fn active_label(s: &State, integration: &str) -> Option<String> {
    let list = s.settings.accounts.list.as_ref()?;
    let mut of = list.iter().filter(|a| a.integration == integration);
    let first = of.next()?;
    let rest: Vec<&Account> = of.collect();
    if rest.is_empty() {
        return None;
    }
    std::iter::once(first)
        .chain(rest)
        .find(|a| a.active)
        .map(|a| a.label.clone())
}

/// Whether any account waits on the user to sign in again.
pub fn needs_you(s: &State) -> bool {
    s.settings
        .accounts
        .list
        .iter()
        .flatten()
        .any(|a| matches!(a.state, Standing::NeedsSignIn { .. }))
}

/// The machines the sheet can name: the fleet's, else none.
pub fn fleet_machines(s: &State) -> Vec<(MachineId, String)> {
    crate::machines::fleet(s)
        .map(|f| {
            f.machines
                .iter()
                .map(|m| (m.machine.id.clone(), m.machine.display_name().to_owned()))
                .collect()
        })
        .unwrap_or_default()
}

impl State {
    fn ask_account(&mut self, command: credential::Command, asked: Asked) -> Option<RequestId> {
        if let Err(error) = command.validate() {
            self.set_account_error(&asked, sentence(&error));
            return None;
        }
        let Some(id) = self.send(Command::Account(command)) else {
            let notice = self
                .notice
                .take()
                .unwrap_or_else(|| self.tr("Not connected yet.").into());
            self.set_account_error(&asked, notice);
            return None;
        };
        self.settings.accounts.asked.insert(id.clone(), asked);
        Some(id)
    }

    fn set_account_error(&mut self, asked: &Asked, error: String) {
        let a = &mut self.settings.accounts;
        match asked {
            Asked::Sheet | Asked::Local | Asked::RenameThenScope { .. } => a.sheet_error = Some(error),
            Asked::List | Asked::Change if a.sheet.is_some() => a.sheet_error = Some(error),
            Asked::List | Asked::Change => a.error = Some(error),
        }
    }

    pub(crate) fn shows_account_listing(&self, request: &RequestId) -> bool {
        self.sidebar.settings
            && self.settings.accounts_page()
            && self.settings.query.text.trim().is_empty()
            && (self.settings.accounts.loading.as_ref() == Some(request) || self.shows_usage(request))
    }

    pub(crate) fn shows_usage(&self, request: &RequestId) -> bool {
        self.settings.accounts.usage_request.as_ref() == Some(request)
    }

    /// Asks the commander for every account. Without a connection, nothing is asked.
    pub fn list_accounts(&mut self) {
        if self.outbox.is_none() {
            return;
        }
        self.settings.accounts.asked_at = self.settings.accounts.now;
        // A list already out is superseded: only the newest answer is taken.
        let id = self
            .outbox
            .as_ref()
            .map(|o| o.send(Command::Account(credential::Command::List)));
        if let Some(id) = &id {
            self.settings.accounts.asked.insert(id.clone(), Asked::List);
        }
        self.settings.accounts.loading = id;
    }

    fn accounts_visible(&self) -> bool {
        (self.sidebar.settings && self.settings.accounts_page() && self.settings.query.text.trim().is_empty())
            || (self.onboarding.open && self.onboarding.connect())
    }

    fn read_account_usage(&mut self) {
        if !self.accounts_visible() {
            return;
        }
        let a = &mut self.settings.accounts;
        if a.list.as_ref().is_none_or(Vec::is_empty) || a.now < a.usage_due {
            return;
        }
        a.usage_due = a.now + 60.0;
        a.usage_request = self
            .outbox
            .as_ref()
            .map(|o| o.send(Command::Account(credential::Command::Usage)));
    }

    /// Opens the Accounts page: its list, and the providers that name and sign in its accounts.
    pub fn open_accounts(&mut self) {
        self.list_accounts();
        if self.settings.providers.catalog.is_none() {
            self.list_providers();
        }
    }

    // The add sheet

    pub fn choose_account_path(&mut self) {
        self.settings.accounts.reset_sheet();
        self.settings.accounts.path = Path::SignIn;
        self.settings.accounts.sheet = Some(Sheet::Choose);
    }

    /// Opens the add sheet on `path`, with `provider` chosen when one is given.
    pub fn add_account(&mut self, path: Path, provider: Option<&str>) {
        self.settings.accounts.reset_sheet();
        self.settings.accounts.sheet = Some(Sheet::Add);
        self.account_path(path);
        self.settings.accounts.provider = provider.map(str::to_owned);
        if self.settings.providers.catalog.is_none() {
            self.list_providers();
        }
    }

    pub fn account_path(&mut self, path: Path) {
        let a = &mut self.settings.accounts;
        a.path = path;
        a.sheet_error = None;
        if path != Path::Key {
            a.key.clear();
        }
        if path == Path::Import && a.import_from.is_none() {
            let home = crate::machines::home(self).cloned();
            if let Some(home) = home {
                self.import_from(home);
            }
        }
    }

    /// Closes the sheet, wiping the key and whatever else was typed.
    pub fn close_account_sheet(&mut self) {
        self.settings.accounts.sheet = None;
        self.settings.accounts.reset_sheet();
    }

    pub fn pick_account_provider(&mut self, id: Option<&str>) {
        let a = &mut self.settings.accounts;
        if a.provider.as_deref() != id {
            a.key.clear();
        }
        a.provider = id.map(str::to_owned);
        a.method = None;
        a.answers.clear();
        a.sheet_error = None;
        a.filter = TextEdit::default();
        self.default_answers();
    }

    pub fn pick_account_method(&mut self, id: &str) {
        self.settings.accounts.method = Some(id.to_owned());
        self.settings.accounts.answers.clear();
        self.default_answers();
    }

    /// Fills each question of the chosen method with its default.
    fn default_answers(&mut self) {
        let Some(method) = chosen_method(self).cloned() else {
            return;
        };
        let answers = &mut self.settings.accounts.answers;
        for q in &method.questions {
            let default = q
                .default
                .clone()
                .or_else(|| q.options.first().map(|o| o.value.clone()))
                .unwrap_or_default();
            answers
                .entry(q.key.clone())
                .or_insert_with(|| TextEdit::new(default));
        }
    }

    pub fn answer_account_question(&mut self, key: &str, value: &str) {
        self.settings
            .accounts
            .answers
            .insert(key.to_owned(), TextEdit::new(value.to_owned()));
    }

    /// Does what the sheet's filled button says.
    pub fn submit_account_sheet(&mut self) {
        if self.settings.accounts.saving.is_some() {
            return;
        }
        // Onboarding's account step holds the add sheet's body in the page, with no sheet.
        let inline = self.onboarding.open && self.onboarding.connect();
        match &self.settings.accounts.sheet {
            Some(Sheet::Choose) => self.add_account(self.settings.accounts.path, None),
            // Removing an account always requires the explicit confirmation button.
            Some(Sheet::Manage { removing: true, .. }) => {}
            Some(Sheet::Manage { .. }) => self.save_account_edits(),
            None if !inline => {}
            Some(Sheet::Add) | None => match self.settings.accounts.path {
                Path::SignIn => self.start_account_sign_in(None),
                Path::Key => self.add_account_key(),
                Path::Endpoint => self.add_account_endpoint(),
                Path::Import => self.import_accounts(),
            },
        }
    }

    fn need_provider(&mut self) -> Option<String> {
        let provider = self.settings.accounts.provider.clone();
        if provider.is_none() {
            self.settings.accounts.sheet_error = Some(self.tr("Choose a provider first.").into());
        }
        provider
    }

    /// Sends the key typed for the chosen provider, and wipes the field at once: if the commander
    /// refuses it, it is pasted again.
    pub fn add_account_key(&mut self) {
        let language = self.keys.remembered.language;
        let Some(integration) = self.need_provider() else {
            return;
        };
        let a = &mut self.settings.accounts;
        if a.key.text.trim().is_empty() {
            a.sheet_error = Some(language.tr("Paste the key first.").into());
            return;
        }
        let key = Secret::new(a.key.text.trim());
        a.key.clear();
        let label = match a.label.text.trim() {
            "" => format!("{} key", provider_name(self, &integration)),
            typed => typed.to_owned(),
        };
        let command = credential::Command::AddKey {
            integration,
            label,
            key,
            scope: Scope::All,
        };
        self.settings.accounts.saving = self.ask_account(command, Asked::Sheet);
    }

    pub fn add_account_endpoint(&mut self) {
        let language = self.keys.remembered.language;
        let a = &mut self.settings.accounts;
        let name = a.endpoint_name.text.trim().to_owned();
        let models = a
            .endpoint_models
            .text
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|m| !m.is_empty())
            .map(|m| EndpointModel {
                id: m.to_owned(),
                name: String::new(),
            })
            .collect();
        let endpoint = Endpoint {
            id: credential::provider_id(&name),
            name,
            base_url: a.endpoint_url.text.trim().to_owned(),
            models,
        };
        if let Err(error) = endpoint.validate() {
            a.sheet_error = Some(sentence(&error));
            return;
        }
        if a.key.text.trim().is_empty() {
            a.sheet_error = Some(language.tr("Paste the endpoint's key first.").into());
            return;
        }
        let key = Secret::new(a.key.text.trim());
        a.key.clear();
        let command = credential::Command::AddEndpoint {
            endpoint,
            key,
            scope: Scope::All,
        };
        self.settings.accounts.saving = self.ask_account(command, Asked::Sheet);
    }

    /// Starts signing in: a new account, or `again` signed in again. The sheet gives way to the
    /// sign-in's own once the machine answers.
    pub fn start_account_sign_in(&mut self, again: Option<AccountId>) {
        let (integration, method, answers, label) = match &again {
            Some(id) => {
                let Some(account) = self.settings.accounts.account(id).cloned() else {
                    return;
                };
                let method = account.method.clone().or_else(|| {
                    catalog_provider(self, &account.integration)
                        .and_then(|p| sign_in_methods(p).next())
                        .and_then(|m| m.id.clone())
                });
                let Some(method) = method else {
                    self.settings.accounts.error = Some(localized!(
                        self,
                        "{} has no sign-in FTLL can start. Add a key instead.",
                        "FTLL no puede iniciar sesión en {}. Añade una clave.",
                        provider_name(self, &account.integration)
                    ));
                    return;
                };
                (account.integration, method, BTreeMap::new(), None)
            }
            None => {
                let Some(integration) = self.need_provider() else {
                    return;
                };
                let Some(method) = chosen_method(self).cloned() else {
                    self.settings.accounts.sheet_error = Some(
                        self.tr("This provider has no sign-in FTLL can start. Paste a key instead.")
                            .into(),
                    );
                    return;
                };
                let a = &self.settings.accounts;
                let asked = questions(&method, &a.answers);
                if let Some(missing) = asked
                    .iter()
                    .find(|q| q.required && a.answers.get(&q.key).is_none_or(|t| t.text.trim().is_empty()))
                {
                    self.settings.accounts.sheet_error = Some(localized!(
                        self,
                        "Answer “{}” first.",
                        "Responde primero a «{}».",
                        missing.title
                    ));
                    return;
                }
                let answers = asked
                    .iter()
                    .filter_map(|q| {
                        let text = a.answers.get(&q.key)?.text.trim().to_owned();
                        (!text.is_empty()).then(|| (q.key.clone(), text))
                    })
                    .collect();
                let label = Some(a.label.text.trim().to_owned()).filter(|l| !l.is_empty());
                (integration, method.id.clone().unwrap_or_default(), answers, label)
            }
        };
        let name = provider_name(self, &integration);
        let command = credential::Command::SignIn {
            integration: integration.clone(),
            method,
            machine: None,
            answers,
            label,
            scope: Scope::All,
            account: again,
        };
        self.start_account_flow(command, &integration, &name);
    }

    // Import

    /// Asks `machine` which credentials its OpenCode holds that FTLL doesn't manage.
    pub fn import_from(&mut self, machine: MachineId) {
        let a = &mut self.settings.accounts;
        a.import_from = Some(machine.clone());
        a.local = None;
        a.picked.clear();
        a.sheet_error = None;
        let ask = self.ask_account(credential::Command::Local { machine }, Asked::Local);
        self.settings.accounts.local_ask = ask;
    }

    pub fn toggle_import(&mut self, id: &str) {
        let picked = &mut self.settings.accounts.picked;
        if !picked.remove(id) {
            picked.insert(id.to_owned());
        }
    }

    pub fn import_accounts(&mut self) {
        let a = &self.settings.accounts;
        let Some(machine) = a.import_from.clone() else {
            self.settings.accounts.sheet_error = Some(self.tr("Choose a machine first.").into());
            return;
        };
        if a.picked.is_empty() {
            self.settings.accounts.sheet_error = Some(self.tr("Choose what to import first.").into());
            return;
        }
        let command = credential::Command::Import {
            machine,
            credentials: a.picked.iter().cloned().collect(),
            scope: Scope::All,
        };
        self.settings.accounts.saving = self.ask_account(command, Asked::Sheet);
    }

    // One account

    pub fn manage_account(&mut self, id: &AccountId) {
        let Some(account) = self.settings.accounts.account(id).cloned() else {
            return;
        };
        self.settings.accounts.reset_sheet();
        let a = &mut self.settings.accounts;
        a.rename = TextEdit::new(account.label.clone());
        a.machines = match &account.scope {
            Scope::All => BTreeSet::new(),
            Scope::Machines { machines } => machines.iter().cloned().collect(),
        };
        a.sheet = Some(Sheet::Manage {
            id: id.clone(),
            removing: false,
            original_label: account.label,
            original_machines: a.machines.clone(),
        });
    }

    fn managed(&self) -> Option<AccountId> {
        match &self.settings.accounts.sheet {
            Some(Sheet::Manage { id, .. }) => Some(id.clone()),
            _ => None,
        }
    }

    /// Makes `id` the one agents use for its provider: everywhere, or on one machine.
    pub fn activate_account(&mut self, id: &AccountId, on: Where) {
        self.ask_account(
            credential::Command::Activate { id: id.clone(), on },
            Asked::Change,
        );
    }

    /// Broader access always needs an explicit press on Every machine.
    pub fn toggle_account_machine(&mut self, machine: Option<&MachineId>) {
        let a = &mut self.settings.accounts;
        if a.saving.is_some() {
            return;
        }
        match machine {
            None => a.machines.clear(),
            Some(m) if !a.machines.contains(m) => {
                a.machines.insert(m.clone());
            }
            Some(m) if a.machines.len() > 1 => {
                a.machines.remove(m);
            }
            Some(_) => {}
        }
    }

    fn save_account_edits(&mut self) {
        let a = &self.settings.accounts;
        let Some(Sheet::Manage {
            id,
            original_label,
            original_machines,
            ..
        }) = &a.sheet
        else {
            return;
        };
        let id = id.clone();
        let label = a.rename.text.trim().to_owned();
        // A refresh may have changed either field while the sheet was open.
        // Send only fields edited here, compared with the draft's starting values.
        let renamed = &label != original_label;
        let changed = &a.machines != original_machines;
        let scope = if a.machines.is_empty() {
            Scope::All
        } else {
            Scope::Machines {
                machines: a.machines.iter().cloned().collect(),
            }
        };
        let (command, asked) = if renamed {
            let next = if changed {
                Asked::RenameThenScope {
                    id: id.clone(),
                    label: label.clone(),
                    scope,
                }
            } else {
                Asked::Sheet
            };
            (credential::Command::Rename { id, label }, next)
        } else if changed {
            (credential::Command::SetMachines { id, scope }, Asked::Sheet)
        } else {
            return self.close_account_sheet();
        };
        self.settings.accounts.sheet_error = None;
        self.settings.accounts.saving = self.ask_account(command, asked);
    }

    /// Asks before removing: the manage sheet turns into the question.
    pub fn ask_remove_account(&mut self, removing: bool) {
        if let Some(Sheet::Manage { removing: r, .. }) = &mut self.settings.accounts.sheet {
            *r = removing;
        }
    }

    pub fn remove_account(&mut self) {
        if self.settings.accounts.saving.is_some() {
            return;
        }
        let Some(id) = self.managed() else { return };
        self.settings.accounts.saving = self.ask_account(credential::Command::Remove { id }, Asked::Sheet);
    }

    // Answers

    pub(crate) fn accounts_update(&mut self, update: &Update) {
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        if self.settings.accounts.usage_request.as_ref() == Some(request) {
            let a = &mut self.settings.accounts;
            a.usage_request = None;
            a.usage.clear();
            if let Ok(Reply::Account(credential::Reply::Usage { reports })) = outcome {
                for report in reports {
                    if a.account(&report.id)
                        .is_some_and(|account| account.version == report.version)
                    {
                        a.usage.insert(report.id.clone(), report.clone());
                    }
                }
            }
            return;
        }
        let Some(asked) = self.settings.accounts.asked.remove(request) else {
            return;
        };
        let a = &mut self.settings.accounts;
        match asked {
            Asked::List => {
                if a.loading.as_ref() != Some(request) {
                    return;
                }
                a.loading = None;
                match outcome {
                    Ok(Reply::Account(credential::Reply::Accounts { accounts })) => {
                        let before_empty = a.list.as_ref().is_some_and(Vec::is_empty);
                        // Repeated lists while signing in should not repeatedly probe providers.
                        let identity = |account: &Account| {
                            (
                                account.id.clone(),
                                account.version,
                                account.machines.iter().any(|m| m.applied == Applied::Applied),
                            )
                        };
                        if a.list
                            .as_deref()
                            .unwrap_or_default()
                            .iter()
                            .map(identity)
                            .ne(accounts.iter().map(identity))
                        {
                            a.usage_due = 0.0;
                            a.usage_request = None;
                            a.usage.retain(|id, report| {
                                accounts
                                    .iter()
                                    .any(|c| c.id == *id && c.version == report.version)
                            });
                        }
                        a.list = Some(accounts.clone());
                        a.error = None;
                        self.read_account_usage();
                        // Dogfood follow-ups (F3): the first account may set the default model.
                        self.first_model_listed(before_empty);
                    }
                    Ok(_) => {}
                    Err(error) => a.error = Some(sentence(&error.message)),
                }
            }
            Asked::Local => {
                if a.local_ask.as_ref() != Some(request) {
                    return;
                }
                a.local_ask = None;
                match outcome {
                    Ok(Reply::Account(credential::Reply::Local { credentials, .. })) => {
                        a.picked = credentials
                            .iter()
                            .filter(|c| c.unsupported.is_none())
                            .map(|c| c.id.clone())
                            .collect();
                        a.local = Some(credentials.clone());
                    }
                    Ok(_) => {}
                    Err(error) => a.sheet_error = Some(sentence(&error.message)),
                }
            }
            Asked::RenameThenScope { id, label, scope } => {
                if a.saving.as_ref() == Some(request) {
                    a.saving = None;
                    match outcome {
                        Ok(_) => {
                            if let Some(Sheet::Manage { original_label, .. }) = &mut a.sheet {
                                *original_label = label;
                            }
                            self.settings.accounts.saving = self
                                .ask_account(credential::Command::SetMachines { id, scope }, Asked::Sheet);
                        }
                        Err(error) => a.sheet_error = Some(sentence(&error.message)),
                    }
                }
                self.list_accounts();
            }
            Asked::Sheet => {
                if a.saving.as_ref() != Some(request) {
                    self.list_accounts();
                    return;
                }
                a.saving = None;
                match outcome {
                    Ok(_) => {
                        self.close_account_sheet();
                        // Return to the list after saving an endpoint or a key.
                        if self.onboarding.open && self.onboarding.connect() {
                            self.settings.accounts.path = Path::SignIn;
                            self.settings.accounts.sheet = Some(Sheet::Add);
                            self.onboarding.more_accounts = false;
                        }
                        self.list_accounts();
                        // Continue added it: now it moves on.
                        if self.onboarding.then_continue {
                            self.leave_connect();
                        }
                    }
                    Err(error) => {
                        a.sheet_error = Some(sentence(&error.message));
                        self.onboarding.then_continue = false;
                    }
                }
            }
            Asked::Change => {
                if let Err(error) = outcome {
                    self.set_account_error(&Asked::Change, sentence(&error.message));
                }
                self.list_accounts();
            }
        }
    }

    /// The sign-in finished on its machine: list until the commander shows the new login.
    pub(crate) fn account_signed_in(&mut self) {
        self.settings.accounts.signed_in_at = Some(self.settings.accounts.now);
        self.list_accounts();
    }

    /// Lists again every [`POLL`] seconds while something is on its way, waking for it rather
    /// than drawing frames. Nothing is asked without a connection, so scenes stay still.
    pub(crate) fn accounts_poll(&mut self, now: f64, tx: &mut rune::Tx) {
        self.settings.accounts.now = now;
        let next = self.next_account_poll(now);
        if self.settings.accounts.wake != next {
            self.settings.accounts.wake = next;
            match next {
                Some(due) => tx.wake_at_key(ACCOUNT_WAKE, due),
                None => tx.cancel_wake(ACCOUNT_WAKE),
            }
        }
    }

    fn next_account_poll(&mut self, now: f64) -> Option<f64> {
        let signing_in = self.settings.providers.sign_in.is_some();
        if self.outbox.is_none() || !self.accounts_visible() {
            return None;
        }
        let usage = self
            .settings
            .accounts
            .list
            .as_ref()
            .is_some_and(|list| !list.is_empty());
        if usage {
            self.read_account_usage();
        }
        let refresh = usage.then_some(self.settings.accounts.usage_due);
        if !self.settings.accounts.settling(now, signing_in) {
            return refresh;
        }
        let due = self.settings.accounts.asked_at + POLL;
        let list = if self.settings.accounts.loading.is_none() && now >= due {
            self.list_accounts();
            now + POLL
        } else {
            due.max(now + 0.05)
        };
        Some(refresh.map_or(list, |usage| usage.min(list)))
    }
}

/// What kind of account, in a few words.
/// Whether the add form holds an account to add: a key, or an endpoint with its address and key.
pub fn filled(s: &State) -> bool {
    let a = &s.settings.accounts;
    match a.path {
        Path::Key => !a.key.text.trim().is_empty(),
        Path::Endpoint => !a.endpoint_url.text.trim().is_empty() && !a.key.text.trim().is_empty(),
        Path::SignIn | Path::Import => false,
    }
}

pub fn kind_words(kind: Kind) -> &'static str {
    match kind {
        Kind::Key => "API key",
        Kind::Oauth => "Subscription",
        Kind::Endpoint => "Endpoint",
    }
}

/// Dogfood follow-ups (F3): the model an account gives: an endpoint's first, else its provider's
/// first in the machine's catalog, once listed.
pub fn model_of(s: &State, account: &Account) -> Option<String> {
    if let Some(endpoint) = &account.endpoint {
        return endpoint
            .models
            .first()
            .map(|m| format!("{}/{}", endpoint.id, m.id));
    }
    let provider = catalog_provider(s, &account.integration)?;
    provider.models.first().map(|m| provider.model_ref(m))
}

/// Dogfood follow-ups (F3): an account's state in a few words: ready, still going to the
/// machines, or what it waits on.
pub fn state_words(account: &Account) -> &'static str {
    match &account.state {
        Standing::Ok if account.machines.iter().any(|m| m.applied == Applied::Pending) => {
            "going to the machines"
        }
        Standing::Ok => "ready",
        Standing::Expiring => "login expires soon",
        Standing::NeedsSignIn { .. } => "needs signing in",
        Standing::Rejected { .. } => "refused by the provider",
    }
}

/// Dogfood follow-ups (F3): an account on one line, as the other rows of a step read: its label
/// (when it isn't the provider's name), kind, state and the model it gives. "Work, API key,
/// ready, anthropic/claude-haiku-5-5".
pub fn summary(s: &State, account: &Account) -> String {
    let mut parts = Vec::with_capacity(4);
    if account.label != provider_name(s, &account.integration) {
        parts.push(account.label.clone());
    }
    parts.push(s.tr(kind_noun(account.kind)).to_owned());
    parts.push(s.tr(state_words(account)).to_owned());
    parts.extend(model_of(s, account));
    let line = parts.join(", ");
    let mut chars = line.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => line,
    }
}

/// [`kind_words`] inside a sentence: "Work, API key", "OpenAI, subscription".
pub fn kind_noun(kind: Kind) -> &'static str {
    match kind {
        Kind::Key => "API key",
        Kind::Oauth => "subscription",
        Kind::Endpoint => "endpoint",
    }
}

/// A reason that follows a colon: its own case, and a full stop.
pub fn clause(reason: &str) -> String {
    let mut out = reason.trim().to_owned();
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}

/// The closest reported limit, shared by Settings and onboarding. A project total
/// cannot stand in for a login's allowance. Ignore a window after its reset.
pub(crate) fn current_meter<'a>(s: &'a State, a: &Account) -> Option<&'a credential::Meter> {
    use credential::Reading;
    let now = s.sidebar.now();
    s.settings
        .accounts
        .usage
        .get(&a.id)
        .filter(|report| report.version == a.version)
        .into_iter()
        .flat_map(|report| &report.meters)
        .filter(|meter| meter.resets_at.is_none_or(|at| at > now))
        .max_by_key(|meter| match meter.reading {
            Reading::Allowance { percent, limited } => Some((limited, percent)),
            Reading::Spend { .. } => None,
        })
}

/// The full reading remains available from the compact subscription row.
pub fn usage_line(s: &State, account: &Account) -> String {
    use credential::{Reading, Window};
    let now = s.sidebar.now();
    let meter = current_meter(s, account);
    let Some(meter) = meter else {
        if s.settings.accounts.usage_request.is_some() {
            return localized!(s, "Checking usage…", "Consultando uso…");
        }
        return localized!(s, "Usage not reported", "Uso no informado");
    };
    let (percent, limited) = match meter.reading {
        Reading::Allowance { percent, limited } => (percent, limited),
        Reading::Spend { usd_micros } => {
            let amount = usd_micros as f64 / 1_000_000.0;
            return localized!(s, "${amount:.2} spent", "${amount:.2} gastados");
        }
    };
    let label = match meter.window {
        Window::Rolling => localized!(s, "Rolling", "Período móvil"),
        Window::Weekly => localized!(s, "Weekly", "Semanal"),
        Window::Monthly => localized!(s, "Monthly", "Mensual"),
        Window::Budget => localized!(s, "Budget", "Presupuesto"),
        Window::Requests => localized!(s, "Request rate", "Frecuencia de solicitudes"),
        Window::Tokens => localized!(s, "Token rate", "Frecuencia de tokens"),
    };
    let mut words = localized!(s, "{label} · {percent}% used", "{label} · {percent}% usado");
    if limited {
        words.push_str(&localized!(s, " · Limit reached", " · Límite alcanzado"));
    } else if f32::from(percent) >= crate::composer::limits::SHOWN_FROM {
        words.push_str(&localized!(s, " · Near limit", " · Cerca del límite"));
    }
    if let Some(at) = meter.resets_at {
        let delay = crate::machines::ago(s.language(), at, now);
        words.push_str(&localized!(
            s,
            " · Resets in {delay}",
            " · Se restablece en {delay}"
        ));
    }
    words
}
