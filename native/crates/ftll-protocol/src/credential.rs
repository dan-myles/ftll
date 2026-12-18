//! Accounts: provider credentials the commander keeps and gives every machine (`docs/BYOK.md`).
//!
//! The commander's vault is the source of truth. Each satellite's OpenCode holds a copy FTLL owns,
//! under ids that start with [`MANAGED`], and FTLL leaves every other credential there alone.
//!
//! - Apps ask the commander (`account.*`, [`Command`]). Listing needs `read`; every change needs
//!   `admin`. Apps never get a value back.
//! - The commander pushes to its satellites over the link they dialed ([`Push`]); satellites send
//!   new and refreshed values up the same link (`credential.*` uplinks in
//!   [`crate::machine::Uplink`]).
//! - A message that carries a value is sent on a live link only, never queued, and its value's
//!   `Debug` prints its length ([`Secret`]).
//!
//! Wire names are dotted under `account.` (apps) and `credentials.` (the commander's pushes).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{MachineId, id};

/// Credentials FTLL manages on a machine have ids that start with this.
pub const MANAGED: &str = "ftll-";
/// The most accounts one commander keeps.
pub const MAX_ACCOUNTS: usize = 256;
/// The most bytes in one credential's value (a key, or OpenCode's whole OAuth token set).
pub const MAX_VALUE: usize = 32 * 1024;
/// The longest label.
pub const MAX_LABEL: usize = 128;
/// The most models a custom endpoint lists.
pub const MAX_MODELS: usize = 256;
/// The most machines an account may be limited to.
pub const MAX_MACHINES: usize = 256;
/// The most answers to a sign-in method's questions.
pub const MAX_ANSWERS: usize = 16;

id!(
    /// One account in the commander's vault.
    AccountId
);

impl AccountId {
    /// The id of its copy in a machine's OpenCode at `version`: `ftll-<id>.<version>`.
    pub fn local(&self, version: u64) -> String {
        format!("{MANAGED}{}.{version}", self.0)
    }

    /// The account and version a managed local id names, for an id of the form [`Self::local`].
    pub fn parse_local(local: &str) -> Option<(AccountId, u64)> {
        let rest = local.strip_prefix(MANAGED)?;
        let (id, version) = rest.rsplit_once('.')?;
        let version = version.split('-').next()?.parse().ok()?;
        is_account_id(id).then(|| (AccountId(id.to_owned()), version))
    }
}

/// Whether `id` can name an account: `acc_` and 1 to 64 lowercase letters or digits.
pub fn is_account_id(id: &str) -> bool {
    id.strip_prefix("acc_").is_some_and(|rest| {
        !rest.is_empty()
            && rest.len() <= 64
            && rest.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

/// A secret: a key, or a credential's whole value as OpenCode keeps it. Its `Debug` shows only
/// its length, and its bytes are overwritten when it is dropped.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Secret({} bytes)", self.0.len())
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        // Overwrite the bytes before the allocation goes back, so a value doesn't linger in freed
        // memory.
        zeroize::Zeroize::zeroize(&mut self.0);
    }
}

/// A credential's value as OpenCode 2.4.6 takes and gives it (`Credential.Value`), as JSON text:
/// `{"type":"key","key":…}`, `{"type":"oauth","methodID":…,"refresh":…,"access":…,"expires":…}`.
/// FTLL carries it whole, so fields it doesn't know (OAuth metadata) survive.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Value(pub Secret);

impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Value({} bytes)", self.0.len())
    }
}

impl Value {
    /// The value of an API key.
    pub fn key(key: &str) -> Self {
        let json = serde_json::json!({ "type": "key", "key": key });
        Self(Secret::new(json.to_string()))
    }

    pub fn expose(&self) -> &str {
        self.0.expose()
    }

    /// What kind it is and when it expires, read without keeping any of the secret.
    pub fn info(&self) -> Result<Info, String> {
        let json: serde_json::Value =
            serde_json::from_str(self.expose()).map_err(|_| "a credential's value isn't JSON".to_owned())?;
        let kind = match json.get("type").and_then(serde_json::Value::as_str) {
            Some("key") => Kind::Key,
            Some("oauth") => Kind::Oauth,
            Some("external") => {
                return Err("a login kept outside OpenCode (another tool's) stays on its machine".into());
            }
            _ => return Err("a credential's value has no type OpenCode knows".into()),
        };
        let expires = json
            .get("expires")
            .and_then(serde_json::Value::as_i64)
            .filter(|at| *at > 0);
        let method = json
            .get("methodID")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        Ok(Info {
            kind,
            expires,
            method,
        })
    }

    pub fn check(&self) -> Result<Info, String> {
        if self.0.is_empty() || self.0.len() > MAX_VALUE {
            return Err(format!("a credential's value is 1 to {MAX_VALUE} bytes"));
        }
        let info = self.info()?;
        let json: serde_json::Value = serde_json::from_str(self.expose()).unwrap_or_default();
        let present = |field: &str| {
            json.get(field)
                .and_then(serde_json::Value::as_str)
                .is_some_and(|text| !text.trim().is_empty())
        };
        match info.kind {
            Kind::Key | Kind::Endpoint if !present("key") => Err("the key is empty".into()),
            Kind::Oauth if !present("refresh") && !present("access") => {
                Err("the sign-in left no token".into())
            }
            _ => Ok(info),
        }
    }
}

/// What a value is, without the value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub kind: Kind,
    pub expires: Option<Millis>,
    pub method: Option<String>,
}

/// What kind of account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// An API key.
    Key,
    /// A subscription login (a browser or device sign-in), refreshed by OpenCode.
    Oauth,
    /// An OpenAI-compatible endpoint: a base URL and a key.
    Endpoint,
}

/// Which machines get an account.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum Scope {
    /// Every machine, those that join later included.
    #[default]
    All,
    /// Only these.
    Machines { machines: Vec<MachineId> },
}

impl Scope {
    pub fn includes(&self, machine: &MachineId) -> bool {
        match self {
            Scope::All => true,
            Scope::Machines { machines } => machines.contains(machine),
        }
    }
}

/// How an account stands with its provider.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    #[default]
    Ok,
    /// Its token expires within the day and no machine has refreshed it yet.
    Expiring,
    /// Every machine's refresh was refused: someone must sign in again.
    NeedsSignIn { reason: String },
    /// The provider refused the key.
    Rejected { reason: String },
}

impl State {
    pub fn is_ok(&self) -> bool {
        matches!(self, State::Ok | State::Expiring)
    }
}

/// Where one machine's copy of an account stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Applied {
    /// The machine's OpenCode has the account's latest version.
    Applied,
    /// Not there yet: the machine is offline, or the push is on its way.
    Pending,
    /// The machine couldn't take it, or its OpenCode says the login is broken there.
    Failed { reason: String },
}

/// One machine's copy of an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnMachine {
    pub machine: MachineId,
    #[serde(flatten)]
    pub applied: Applied,
    /// The account is the one agents use on this machine.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active: bool,
}

/// A custom OpenAI-compatible endpoint: written into each machine's OpenCode config as provider
/// `id`, with the account's key as its credential.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    /// The provider id agents name models by (`id/model`).
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub models: Vec<EndpointModel>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointModel {
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

impl Endpoint {
    pub fn validate(&self) -> Result<(), String> {
        if !is_provider_id(&self.id) {
            return Err(format!(
                "{:?} can't name a provider: 1 to 64 lowercase letters, digits and '-'",
                self.id
            ));
        }
        if self.name.trim().is_empty() || self.name.len() > MAX_LABEL {
            return Err(format!("an endpoint's name is 1 to {MAX_LABEL} characters"));
        }
        let url = self.base_url.trim();
        if !(url.starts_with("https://") || url.starts_with("http://"))
            || url.len() > 2048
            || url.contains(char::is_whitespace)
        {
            return Err("the base URL is an http:// or https:// address".into());
        }
        // Empty: the commander asks the endpoint for its models.
        if self.models.len() > MAX_MODELS {
            return Err(format!("an endpoint lists at most {MAX_MODELS} models"));
        }
        for model in &self.models {
            if model.id.trim().is_empty() || model.id.len() > 256 || model.id.contains(char::is_whitespace) {
                return Err(format!("{:?} can't name a model", model.id));
            }
        }
        Ok(())
    }
}

/// Whether `id` can name a provider FTLL adds: 1 to 64 lowercase letters, digits and '-'.
pub fn is_provider_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.starts_with('-')
        && !id.starts_with("ftll-pin-")
}

/// A provider id made from a name a person typed: "Company gateway" → `company-gateway`.
pub fn provider_id(name: &str) -> String {
    let mut id = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            id.push(c);
        } else if !id.ends_with('-') && !id.is_empty() {
            id.push('-');
        }
    }
    let mut id: String = id.trim_end_matches('-').chars().take(64).collect();
    if id.is_empty() {
        id = "endpoint".into();
    }
    id
}

/// A provider's reported allowance for one login. Only numeric measurements and
/// known labels cross the link. A missing meter means the provider didn't say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meter {
    pub window: Window,
    pub reading: Reading,
    pub resets_at: Option<Millis>,
}

/// Providers can report spend without a cap. Never infer a percentage from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reading {
    /// Whole percentage used, rounded down.
    Allowance {
        percent: u8,
        limited: bool,
    },
    Spend {
        usd_micros: u64,
    },
}

impl Reading {
    pub fn valid(self) -> bool {
        match self {
            Self::Allowance { percent, .. } => percent <= 100,
            Self::Spend { .. } => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Window {
    Rolling,
    Weekly,
    Monthly,
    Budget,
    Requests,
    Tokens,
}

/// A sample belongs to one version of an account, even when two logins share a provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub id: AccountId,
    pub version: u64,
    pub meters: Vec<Meter>,
}

/// A small bound for providers that return a long list of spending budgets.
pub const MAX_METERS: usize = 16;

/// The exact Vault copy a message can use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub account: AccountId,
    pub version: u64,
}

/// Clearing a pin must be explicit, even when a caller omits a field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Selection {
    Default,
    Pin(Pin),
}

/// A missing pin follows the machine default. Clearing a pin keeps its revision.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadLogin {
    pub revision: u64,
    pub pin: Option<Pin>,
}

impl ThreadLogin {
    pub(crate) fn untouched(&self) -> bool {
        self.revision == 0 && self.pin.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginChoice {
    pub pin: Pin,
    pub label: String,
    pub active: bool,
}

/// One account. Never its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: AccountId,
    /// OpenCode's provider id: `anthropic`, `openai`, or an endpoint's own.
    pub integration: String,
    /// The sign-in method that made it, for a subscription login.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    pub label: String,
    pub kind: Kind,
    #[serde(default)]
    pub scope: Scope,
    #[serde(default)]
    pub state: State,
    /// Bumped by every new value (a new key, a refreshed token).
    pub version: u64,
    pub created_at: Millis,
    pub updated_at: Millis,
    /// When a machine last reported a run on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<Millis>,
    /// When its token expires, for a subscription login.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Millis>,
    /// It is the one agents use everywhere a machine doesn't choose another.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active: bool,
    /// Every machine in its scope, and how its copy stands.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub machines: Vec<OnMachine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<Endpoint>,
    /// The machine it was signed in or imported on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<MachineId>,
}

/// A credential in one machine's OpenCode that FTLL doesn't manage, for importing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Local {
    /// OpenCode's id for it.
    pub id: String,
    pub integration: String,
    pub label: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active: bool,
    /// Why it can't be imported (another tool's login, kept outside OpenCode).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsupported: Option<String>,
}

/// Where to make an account the one agents use.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Where {
    /// Every machine that doesn't choose another.
    #[default]
    Everywhere,
    /// This machine only.
    Machine { machine: MachineId },
}

/// Account commands an app sends its commander. Listing accounts, local logins or usage needs `read`;
/// the rest need `admin`. Those that carry a key go on a live link only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Every account and how each machine's copy stands. Replies [`Reply::Accounts`].
    #[serde(rename = "account.list")]
    List,
    // Per-login usage (U7)
    /// Read allowances separately so a slow provider cannot hold up the account list.
    #[serde(rename = "account.usage")]
    Usage,
    /// The credentials in `machine`'s OpenCode that FTLL doesn't manage. Replies [`Reply::Local`].
    #[serde(rename = "account.local")]
    Local { machine: MachineId },
    /// Add an API key for `integration`. One online machine checks it with the provider first; a
    /// key the provider refuses is refused. Replies [`Reply::Account`].
    #[serde(rename = "account.add_key")]
    AddKey {
        integration: String,
        label: String,
        key: Secret,
        #[serde(default)]
        scope: Scope,
    },
    /// Add an OpenAI-compatible endpoint with its key. Replies [`Reply::Account`].
    #[serde(rename = "account.add_endpoint")]
    AddEndpoint {
        endpoint: Endpoint,
        key: Secret,
        #[serde(default)]
        scope: Scope,
    },
    /// Start signing in to `integration` with its method `method` on `machine` (the home machine
    /// when `None`), with `answers` to the method's questions. Replies
    /// [`crate::provider::Reply::SignIn`]; follow it with `provider.sign_in_wait` or
    /// `provider.sign_in_code`. When it completes, that machine hands the login to the commander,
    /// which gives it to every machine in `scope`.
    #[serde(rename = "account.sign_in")]
    SignIn {
        integration: String,
        method: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        answers: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default)]
        scope: Scope,
        /// Sign in again to this account: its login is replaced, everywhere, rather than a new
        /// account added.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        account: Option<AccountId>,
    },
    /// Make `id` the one agents use for its provider, everywhere or on one machine. Replies
    /// [`Reply::Account`].
    #[serde(rename = "account.activate")]
    Activate {
        id: AccountId,
        #[serde(default)]
        on: Where,
    },
    #[serde(rename = "account.rename")]
    Rename { id: AccountId, label: String },
    /// Give `id` to these machines only, or to all. Machines it leaves forget it.
    #[serde(rename = "account.set_machines")]
    SetMachines { id: AccountId, scope: Scope },
    /// Forget `id` on the commander and on every machine. Replies `Accepted`.
    #[serde(rename = "account.remove")]
    Remove { id: AccountId },
    /// Take `credentials` (local ids from `account.local`) from `machine`'s OpenCode into the
    /// vault, one account each. Replies [`Reply::Accounts`] with the new ones.
    #[serde(rename = "account.import")]
    Import {
        machine: MachineId,
        credentials: Vec<String>,
        #[serde(default)]
        scope: Scope,
    },
}

impl Command {
    /// Whether it changes anything (and so needs `admin`).
    pub fn changes(&self) -> bool {
        !matches!(self, Command::List | Command::Usage | Command::Local { .. })
    }

    pub fn validate(&self) -> Result<(), String> {
        let label = |label: &str| {
            if label.trim().is_empty() || label.len() > MAX_LABEL {
                Err(format!("a label is 1 to {MAX_LABEL} characters"))
            } else {
                Ok(())
            }
        };
        let integration = |id: &str| {
            let fine = !id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
            if fine {
                Ok(())
            } else {
                Err(format!("{id:?} can't name a provider"))
            }
        };
        let key = |key: &Secret| {
            let trimmed = key.expose().trim();
            if trimmed.is_empty() || key.len() > MAX_VALUE || trimmed.contains(char::is_whitespace) {
                Err("paste the key on its own: no spaces or line breaks inside it".to_owned())
            } else {
                Ok(())
            }
        };
        let scope = |scope: &Scope| match scope {
            Scope::Machines { machines } if machines.is_empty() || machines.len() > MAX_MACHINES => Err(
                format!("an account goes to every machine, or to 1 to {MAX_MACHINES} of them"),
            ),
            _ => Ok(()),
        };
        let account = |id: &AccountId| {
            if is_account_id(id.as_str()) {
                Ok(())
            } else {
                Err(format!("{id} isn't an account"))
            }
        };
        match self {
            Command::List | Command::Usage | Command::Local { .. } => Ok(()),
            Command::AddKey {
                integration: id,
                label: name,
                key: secret,
                scope: to,
            } => {
                integration(id)?;
                label(name)?;
                key(secret)?;
                scope(to)
            }
            Command::AddEndpoint {
                endpoint,
                key: secret,
                scope: to,
            } => {
                endpoint.validate()?;
                key(secret)?;
                scope(to)
            }
            Command::SignIn {
                integration: id,
                method,
                answers,
                label: name,
                scope: to,
                ..
            } => {
                integration(id)?;
                if method.is_empty() || method.len() > 256 {
                    return Err("a method is 1 to 256 characters".into());
                }
                if answers.len() > MAX_ANSWERS
                    || answers
                        .iter()
                        .any(|(k, v)| k.is_empty() || k.len() > 128 || v.len() > 2048)
                {
                    return Err("too many answers, or one too long".into());
                }
                if let Some(name) = name {
                    label(name)?;
                }
                if let Command::SignIn {
                    account: Some(id), ..
                } = self
                {
                    account(id)?;
                }
                scope(to)
            }
            Command::Activate { id, .. } | Command::Remove { id } => account(id),
            Command::Rename { id, label: name } => {
                account(id)?;
                label(name)
            }
            Command::SetMachines { id, scope: to } => {
                account(id)?;
                scope(to)
            }
            Command::Import {
                credentials,
                scope: to,
                ..
            } => {
                if credentials.is_empty() || credentials.len() > MAX_ACCOUNTS {
                    return Err("pick 1 or more credentials to import".into());
                }
                if credentials.iter().any(|id| id.is_empty() || id.len() > 256) {
                    return Err("a credential id is 1 to 256 characters".into());
                }
                scope(to)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "account.accounts")]
    Accounts { accounts: Vec<Account> },
    #[serde(rename = "account.usage")]
    Usage { reports: Vec<Usage> },
    #[serde(rename = "account.account")]
    Account { account: Box<Account> },
    #[serde(rename = "account.local")]
    Local {
        machine: MachineId,
        credentials: Vec<Local>,
    },
    // The commander's pushes
    #[serde(rename = "credentials.applied")]
    Applied {
        hash: String,
        results: Vec<Outcome>,
        /// Local credentials of `release` that are gone now.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        released: Vec<String>,
    },
    #[serde(rename = "credentials.checked")]
    Checked { check: Check },
    #[serde(rename = "credentials.exported")]
    Exported { captured: Vec<Captured> },
    /// The answer to `credential.captured`: the account it is in the vault.
    #[serde(rename = "credential.kept")]
    Kept { id: AccountId, version: u64 },
    /// The answer to `credential.rotated`: whether it was taken, and the version now.
    #[serde(rename = "credential.rotation")]
    Rotation { taken: bool, version: u64 },
}

/// One account as a machine's push should hold it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    pub id: AccountId,
    pub integration: String,
    pub label: String,
    pub kind: Kind,
    pub version: u64,
    pub value: Value,
    /// The one agents use for `integration` on this machine.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active: bool,
}

/// What a satellite did with one account of a push.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub id: AccountId,
    pub version: u64,
    #[serde(flatten)]
    pub applied: Applied,
}

/// What a provider said of a key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "check", rename_all = "snake_case")]
pub enum Check {
    /// It answered with these models.
    Accepted {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        models: Vec<String>,
    },
    /// It refused the key.
    Rejected { reason: String },
    /// It couldn't be asked (no way to check this provider, or no answer).
    Unchecked { reason: String },
}

/// A credential a satellite hands the commander: signed in there, or imported from there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Captured {
    /// The machine's OpenCode id for it, unique per machine: a repeat is the same capture.
    pub origin: String,
    pub integration: String,
    pub label: String,
    pub value: Value,
}

/// What a commander pushes to a satellite, on the link the satellite dialed. Never queued.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Push {
    /// Make the machine's FTLL credentials exactly these. Replies [`Reply::Applied`].
    #[serde(rename = "credentials.apply")]
    Apply {
        /// Of the accounts' ids, versions, labels, active flags, endpoints and releases: equal
        /// hashes, same credentials.
        hash: String,
        accounts: Vec<Wanted>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        endpoints: Vec<Endpoint>,
        /// Local credentials of this machine the vault now holds: removed once their copies are in.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        release: Vec<String>,
    },
    /// Read only these installed account versions. Never change the active login.
    #[serde(rename = "credentials.usage")]
    Usage { accounts: Vec<(AccountId, u64)> },
    /// Delete every FTLL credential on the machine: it is no longer this commander's.
    #[serde(rename = "credentials.forget_all")]
    ForgetAll,
    /// Ask `integration`'s provider whether `value` works. Replies [`Reply::Checked`].
    #[serde(rename = "credentials.check")]
    Check {
        integration: String,
        value: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        endpoint: Option<Endpoint>,
    },
    /// The machine's local credentials. Replies [`Reply::Local`].
    #[serde(rename = "credentials.local")]
    Local,
    /// Hand over these local credentials. Replies [`Reply::Exported`].
    #[serde(rename = "credentials.export")]
    Export { ids: Vec<String> },
    /// Start a sign-in whose login the machine hands up when it completes. Replies
    /// [`crate::provider::Reply::SignIn`].
    #[serde(rename = "credentials.sign_in")]
    SignIn {
        integration: String,
        method: String,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        answers: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
}

/// Satellite to commander, on the link it dialed. Values only on a live link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "uplink")]
pub enum Uplink {
    /// A sign-in on this machine finished: keep its login. Answered [`Reply::Kept`].
    #[serde(rename = "credential.captured")]
    Captured {
        captured: Captured,
        /// The attempt the app started, so the commander can give the account its scope.
        attempt: String,
    },
    /// This machine's OpenCode refreshed `id`'s token from `base_version`. Answered
    /// [`Reply::Rotation`].
    #[serde(rename = "credential.rotated")]
    Rotated {
        id: AccountId,
        base_version: u64,
        value: Value,
    },
    /// This machine's OpenCode says `id`'s login is broken (its refresh was refused, its key
    /// rejected). Answered `Accepted`.
    #[serde(rename = "credential.broken")]
    Broken {
        id: AccountId,
        version: u64,
        reason: String,
    },
    // S5: machines report use
    /// Runs on this machine used these accounts, each last at the time given, since the last
    /// report. Answered `Accepted`. At most [`MAX_USED`] at once.
    #[serde(rename = "credential.used")]
    Used { used: Vec<(AccountId, Millis)> },
}

/// The most accounts one `credential.used` names.
pub const MAX_USED: usize = 256;

/// A provider's name as a person reads it: `openai` is "OpenAI".
pub fn provider_name(integration: &str) -> String {
    match integration {
        "anthropic" => "Anthropic".into(),
        "openai" => "OpenAI".into(),
        "github-copilot" => "GitHub Copilot".into(),
        "openrouter" => "OpenRouter".into(),
        "opencode" => "OpenCode".into(),
        "xai" => "xAI".into(),
        other => {
            let mut chars = other.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        }
    }
}

/// The hash of a push: everything a machine applies except the values themselves, whose versions
/// stand in for them.
pub fn push_hash(accounts: &[Wanted], endpoints: &[Endpoint], release: &[String]) -> String {
    use std::hash::{Hash, Hasher};
    // Not a security boundary: it only lets a commander skip a push the machine already has.
    let mut state = std::collections::hash_map::DefaultHasher::new();
    for account in accounts {
        (
            &account.id.0,
            &account.integration,
            &account.label,
            account.kind,
            account.version,
            account.active,
        )
            .hash(&mut state);
    }
    "|".hash(&mut state);
    for endpoint in endpoints {
        serde_json::to_string(endpoint)
            .unwrap_or_default()
            .hash(&mut state);
    }
    "|".hash(&mut state);
    release.hash(&mut state);
    format!("{:016x}", state.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_never_print_and_local_ids_round_trip() {
        let value = Value::key("sk-test-NEVERPRINT");
        assert!(!format!("{value:?}").contains("NEVERPRINT"));
        let wanted = Wanted {
            id: AccountId("acc_1".into()),
            integration: "anthropic".into(),
            label: "Work".into(),
            kind: Kind::Key,
            version: 3,
            value: value.clone(),
            active: true,
        };
        let push = Push::Apply {
            hash: push_hash(std::slice::from_ref(&wanted), &[], &[]),
            accounts: vec![wanted],
            endpoints: vec![],
            release: vec![],
        };
        assert!(!format!("{push:?}").contains("NEVERPRINT"));
        // On the wire the value goes whole: the link is the only place it travels in the clear.
        let json = serde_json::to_string(&crate::Command::Credentials(push.clone())).unwrap();
        assert!(json.contains("NEVERPRINT") && json.contains(r#""command":"credentials.apply""#));
        assert_eq!(
            serde_json::from_str::<crate::Command>(&json).unwrap(),
            crate::Command::Credentials(push)
        );
        assert_eq!(value.check().unwrap().kind, Kind::Key);
        let id = AccountId("acc_7f".into());
        assert_eq!(AccountId::parse_local(&id.local(12)), Some((id.clone(), 12)));
        assert_eq!(AccountId::parse_local("ftll-acc_7f.3-x1"), Some((id, 3)));
        assert_eq!(AccountId::parse_local("cred_abc"), None);
        assert_eq!(provider_id(" Company gateway! "), "company-gateway");
        let add = crate::Command::Account(Command::AddKey {
            integration: "openai".into(),
            label: "Work".into(),
            key: Secret::new("sk-test-NEVERPRINT"),
            scope: Scope::All,
        });
        assert!(!format!("{add:?}").contains("NEVERPRINT"));
        let json = serde_json::to_string(&add).unwrap();
        assert_eq!(serde_json::from_str::<crate::Command>(&json).unwrap(), add);
    }
}
