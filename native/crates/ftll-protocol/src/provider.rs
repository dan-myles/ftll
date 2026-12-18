//! Providers and accounts on one machine: the model providers its agent harness knows, which
//! are signed in and with which accounts, their models, and signing in and out.
//!
//! Accounts the commander keeps for every machine are [`crate::credential`]'s (`docs/BYOK.md`);
//! these commands ask one machine's harness directly. A client asks its commander, which forwards
//! each command to the machine it names (the home machine when it names none). Switching accounts
//! is the user's choice: nothing here rotates them.
//!
//! Signing in drives the harness's own flow on that machine. A browser flow answers with a URL
//! and, for a device flow, a code to enter there; the app shows both, and opens the browser
//! itself only when that machine is the one the app runs on.
//!
//! Wire names are dotted under `provider.`.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::MachineId;

/// The most providers one catalog lists (OpenCode 2.4.6 knows 332).
pub const MAX_PROVIDERS: usize = 2048;
/// The most models one provider lists.
pub const MAX_MODELS: usize = 1024;
/// The most accounts one provider lists.
pub const MAX_ACCOUNTS: usize = 64;
/// The longest a `provider.sign_in_wait` waits for the flow to move before answering anyway.
pub const WAIT_MS: u64 = 20_000;
/// The longest code a user may paste back.
pub const MAX_CODE: usize = 4096;

/// How a provider can be signed in to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MethodKind {
    /// A browser or device flow the harness runs.
    Oauth,
    /// A command the harness runs on the machine (a CLI's own login).
    Command,
    /// Credentials already on the machine (a cloud profile, another tool's login).
    External,
    /// An API key typed in.
    Key,
    /// Environment variables the harness reads.
    Env,
}

/// One way to sign in to a provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Method {
    /// The harness's id for it; methods without one (keys, environment) can't be started here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub kind: MethodKind,
    pub label: String,
    /// Whether FTLL can run it from the app: browser and device flows without questions to
    /// answer first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub startable: bool,
    /// For [`MethodKind::Env`]: the variables it reads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<String>,
    // BYOK (K1)
    /// What the method asks before it starts (GitHub Copilot's deployment type). The app asks
    /// them and sends the answers with `account.sign_in`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<MethodQuestion>,
}

// BYOK (K1)
/// One question a sign-in method asks first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodQuestion {
    pub key: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    /// The answers to pick from; free text when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<MethodOption>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub placeholder: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// Asked only when the question `key` was answered `value`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MethodOption {
    pub value: String,
    pub label: String,
}

/// One account signed in to a provider. Never its secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// The harness's id for the credential.
    pub id: String,
    pub label: String,
    pub kind: MethodKind,
    /// The account agents use now. One per provider.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active: bool,
    /// Why it needs signing in again, when it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// One model a provider serves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Model {
    /// The model's own id; `provider/id` names it.
    pub id: String,
    pub name: String,
    /// Context window in tokens, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
    /// `alpha`, `beta` or `deprecated`; nothing when active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// Free to use.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub free: bool,
}

/// A provider the harness knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provider {
    pub id: String,
    pub name: String,
    /// Agents can use it now: an account, a key in the environment, or a free tier.
    pub ready: bool,
    /// Turned off in FTLL's settings on this machine.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accounts: Vec<Account>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub methods: Vec<Method>,
    /// The models agents can pick, when it is ready.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<Model>,
}

impl Provider {
    /// `provider/model` for its model `model`.
    pub fn model_ref(&self, model: &Model) -> String {
        format!("{}/{}", self.id, model.id)
    }
}

/// Where a machine's harness runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "server", rename_all = "snake_case")]
pub enum Server {
    /// `opencode serve`, started and stopped by FTLL.
    Managed,
    /// A server the user runs, at `url`.
    External { url: String },
}

/// What a machine's harness knows about providers, asked of it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    pub machine: MachineId,
    /// `OpenCode 2.4.6`.
    pub harness: String,
    pub server: Server,
    /// `provider/model` new threads use when they name none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    /// Ready providers first, then by name.
    pub providers: Vec<Provider>,
}

/// A sign-in under way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignIn {
    pub machine: MachineId,
    pub provider: String,
    /// The harness's id for this attempt.
    pub attempt: String,
    /// The page to open.
    pub url: String,
    /// What the harness says to do there, such as "Enter code: RSMB-XVJF".
    pub instructions: String,
    /// The code to enter on that page, when the flow has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// The page shows a code to paste back here, rather than finishing by itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paste: bool,
    pub expires_at: Millis,
}

/// Where a sign-in stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum SignInState {
    /// Waiting for the user to finish in the browser.
    Pending,
    Complete,
    Failed {
        message: String,
    },
    /// It took too long, or was cancelled.
    Expired,
}

/// The code `instructions` names: what follows "code:" up to the end of its word.
pub fn code_in(instructions: &str) -> Option<String> {
    let lower = instructions.to_ascii_lowercase();
    let at = lower.find("code:")? + "code:".len();
    let code: String = instructions[at..]
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    (!code.is_empty()).then_some(code)
}

/// What to do with one account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountAction {
    /// Make it the one agents use.
    Activate,
    /// Remove it from the machine.
    SignOut,
}

/// Provider commands a client sends its commander, which forwards each to `machine` (its home
/// machine when `None`). Listing needs `read`; the rest change the machine's logins and need
/// `admin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Ask the machine's harness now. Replies [`Reply::Catalog`].
    #[serde(rename = "provider.list")]
    List {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
    },
    /// Start signing in to `provider` with its method `method`. Replies [`Reply::SignIn`].
    #[serde(rename = "provider.sign_in")]
    SignIn {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
        provider: String,
        method: String,
    },
    /// Wait up to [`WAIT_MS`] for sign-in `attempt` to finish. Replies [`Reply::SignInState`].
    #[serde(rename = "provider.sign_in_wait")]
    SignInWait {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
        provider: String,
        attempt: String,
    },
    /// Finish sign-in `attempt` with the code its page showed. Replies [`Reply::SignInState`].
    #[serde(rename = "provider.sign_in_code")]
    SignInCode {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
        provider: String,
        attempt: String,
        code: String,
    },
    /// Give up on sign-in `attempt`. Replies `Accepted`.
    #[serde(rename = "provider.sign_in_cancel")]
    SignInCancel {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
        provider: String,
        attempt: String,
    },
    /// Use or remove one account. Replies `Accepted`; list again to see it.
    #[serde(rename = "provider.account")]
    Account {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
        provider: String,
        account: String,
        action: AccountAction,
    },
}

impl Command {
    pub fn machine(&self) -> Option<&MachineId> {
        match self {
            Command::List { machine }
            | Command::SignIn { machine, .. }
            | Command::SignInWait { machine, .. }
            | Command::SignInCode { machine, .. }
            | Command::SignInCancel { machine, .. }
            | Command::Account { machine, .. } => machine.as_ref(),
        }
    }

    /// The same command for `machine`, as the commander forwards it.
    pub fn on(mut self, to: MachineId) -> Command {
        match &mut self {
            Command::List { machine }
            | Command::SignIn { machine, .. }
            | Command::SignInWait { machine, .. }
            | Command::SignInCode { machine, .. }
            | Command::SignInCancel { machine, .. }
            | Command::Account { machine, .. } => *machine = Some(to),
        }
        self
    }

    pub fn changes(&self) -> bool {
        !matches!(self, Command::List { .. } | Command::SignInWait { .. })
    }

    pub fn validate(&self) -> Result<(), String> {
        let short = |what: &str, s: &str| {
            if s.trim_start().starts_with("ftll-pin-") {
                return Err("Choose a public provider.".into());
            }
            if s.is_empty() || s.len() > 256 {
                Err(format!("{what} is 1 to 256 characters"))
            } else {
                Ok(())
            }
        };
        match self {
            Command::List { .. } => Ok(()),
            Command::SignIn { provider, method, .. } => {
                short("a provider", provider)?;
                short("a method", method)
            }
            Command::SignInWait {
                provider, attempt, ..
            }
            | Command::SignInCancel {
                provider, attempt, ..
            } => {
                short("a provider", provider)?;
                short("an attempt", attempt)
            }
            Command::SignInCode {
                provider,
                attempt,
                code,
                ..
            } => {
                short("a provider", provider)?;
                short("an attempt", attempt)?;
                if code.trim().is_empty() || code.len() > MAX_CODE {
                    return Err("paste the code the page showed".into());
                }
                Ok(())
            }
            Command::Account {
                provider, account, ..
            } => {
                short("a provider", provider)?;
                short("an account", account)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "provider.catalog")]
    Catalog { catalog: Catalog },
    #[serde(rename = "provider.sign_in")]
    SignIn { sign_in: SignIn },
    #[serde(rename = "provider.sign_in_state")]
    SignInState { state: SignInState },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_flow_names_its_code_and_commands_sit_flat() {
        assert_eq!(code_in("Enter code: RSMB-XVJF").as_deref(), Some("RSMB-XVJF"));
        assert_eq!(code_in("Open the page and sign in"), None);
        let command = crate::Command::Provider(Command::SignIn {
            machine: None,
            provider: "opencode".into(),
            method: "device".into(),
        });
        let json = serde_json::to_string(&command).unwrap();
        assert_eq!(
            json,
            r#"{"command":"provider.sign_in","provider":"opencode","method":"device"}"#
        );
        assert_eq!(serde_json::from_str::<crate::Command>(&json).unwrap(), command);
        let Ok(crate::Command::Provider(forwarded)) = serde_json::from_str(&json) else {
            panic!("a provider command");
        };
        assert_eq!(forwarded.on("studio".into()).machine(), Some(&"studio".into()));
    }
}
