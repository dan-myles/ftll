//! Compile the OpenCode and CLIProxy views of the same pinned logins.
//! A prefix selects exactly one relay credential. Rebuilding a generation
//! keeps session model names stable but invalidates all old ingress tokens.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU16;

use ftll_link::pairing::{is_token, new_token};
use ftll_protocol::credential::{AccountId, Endpoint, Kind, MAX_ACCOUNTS, Secret, Wanted, is_account_id};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// One loopback relay to a fixed upstream. Only the relay holds the Vault key.
#[derive(Clone)]
pub struct Relay {
    pub account: AccountId,
    pub version: u64,
    pub port: NonZeroU16,
    pub token: Secret,
}

#[derive(Clone)]
struct Login {
    provider: String,
    models: BTreeMap<String, String>,
    ingress: Secret,
    prefix: String,
    relay: Relay,
}

/// One immutable set of routes for a managed proxy process.
#[derive(Clone)]
pub struct Routes {
    logins: BTreeMap<String, Login>,
    proxy_key: Secret,
    server_id: uuid::Uuid,
}

/// Hash only identifiers. The prefix must fit OpenCode provider IDs, and
/// nested model names must not introduce another CLIProxy prefix.
fn tag(id: &str) -> String {
    let hash = Sha256::digest(id.as_bytes());
    hash[..16].iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(super) fn alias(id: &AccountId) -> String {
    format!("ftll-pin-{}", tag(id.as_str()))
}

impl Routes {
    /// Only selected, in-scope keys with a known OpenAI-compatible endpoint.
    /// The active flag belongs to default routing and cannot override a pin.
    pub fn compile<'a>(
        accounts: impl IntoIterator<Item = (&'a Wanted, &'a Endpoint, Relay)>,
        existing: &BTreeSet<String>,
    ) -> Result<Self, &'static str> {
        let mut logins = BTreeMap::new();
        let mut tokens = BTreeSet::new();
        for (account, endpoint, relay) in accounts {
            if logins.len() >= MAX_ACCOUNTS
                || !is_account_id(account.id.as_str())
                || account.integration != endpoint.id
                || !matches!(account.kind, Kind::Key | Kind::Endpoint)
                || !account.value.check().is_ok_and(|info| info.kind == Kind::Key)
                || endpoint.validate().is_err()
                || endpoint.models.is_empty()
            {
                return Err("This login can't serve the requested endpoint.");
            }
            let name = alias(&account.id);
            if existing.contains(&name) || logins.contains_key(&name) {
                return Err("The login conflicts with an existing provider.");
            }
            if relay.account != account.id || relay.version != account.version {
                return Err("The relay belongs to another login or version.");
            }
            if !is_token(relay.token.expose()) || !tokens.insert(Sha256::digest(relay.token.expose())) {
                return Err("Each login needs its own relay token.");
            }
            let mut models = BTreeMap::new();
            for model in &endpoint.models {
                // A stale OpenCode session must not be able to use the replacement
                // credential, even after it has reloaded the provider's new key.
                let id = tag(&format!("{}:{}", account.version, model.id));
                if models.insert(model.id.clone(), id).is_some() {
                    return Err("The endpoint lists a model twice.");
                }
            }
            logins.insert(
                name,
                Login {
                    provider: account.integration.clone(),
                    models,
                    ingress: Secret::new(new_token()),
                    prefix: format!("ftll-route-{}", uuid::Uuid::new_v4().simple()),
                    relay,
                },
            );
        }
        if logins.is_empty() {
            return Err("No pinned login is available.");
        }
        Ok(Self {
            logins,
            proxy_key: Secret::new(new_token()),
            server_id: uuid::Uuid::new_v4(),
        })
    }

    /// A proxy restart keeps the relay bindings and replaces both sets of
    /// client credentials. The previous OpenCode copy can no longer enter.
    #[cfg(unix)]
    pub(super) fn reissue(&self) -> Self {
        let mut logins = self.logins.clone();
        for login in logins.values_mut() {
            login.ingress = Secret::new(new_token());
        }
        Self {
            logins,
            proxy_key: Secret::new(new_token()),
            server_id: uuid::Uuid::new_v4(),
        }
    }

    // Each revision has a distinct proxy prefix. A request already on its
    // way to CLIProxy cannot pick up a new key during a hot reload.
    #[cfg(unix)]
    pub(super) fn private(&self) -> Self {
        let mut routes = self.clone();
        routes.logins = routes
            .logins
            .into_values()
            .map(|login| (login.prefix.clone(), login))
            .collect();
        routes
    }

    #[cfg(unix)]
    pub(super) fn dispatch(&self, model: &str, token: &str) -> Option<String> {
        self.authorize(model, token)?;
        let (name, id) = model.split_once('/')?;
        Some(format!("{}/{id}", self.logins.get(name)?.prefix))
    }

    #[cfg(unix)]
    pub(super) fn retain(&mut self, keep: impl Fn(&AccountId) -> bool) {
        self.logins.retain(|_, l| keep(&l.relay.account));
    }

    #[cfg(unix)]
    pub(super) fn extend(&mut self, other: Self) {
        self.logins.extend(other.logins);
    }

    #[cfg(unix)]
    pub(super) fn catalog(&self) -> BTreeSet<String> {
        self.logins
            .iter()
            .flat_map(|(name, login)| login.models.values().map(move |id| format!("{name}/{id}")))
            .collect()
    }

    /// The model for session.create or session.switchModel. A stale version
    /// cannot silently bill a replacement login.
    pub fn model(&self, account: &AccountId, version: u64, selected: &str) -> Option<String> {
        let (provider, model) = selected.split_once('/')?;
        let name = alias(account);
        let login = self.logins.get(&name)?;
        if login.relay.account != *account || login.provider != provider || login.relay.version != version {
            return None;
        }
        Some(format!("{name}/{}", login.models.get(model)?))
    }

    /// The alias credential installed through OpenCode's credential API.
    pub fn credential(&self, provider: &str) -> Option<&Secret> {
        Some(&self.logins.get(provider)?.ingress)
    }

    #[cfg(unix)]
    pub(super) fn accepts(&self, token: &str) -> bool {
        self.logins.values().any(|l| l.ingress.expose() == token)
    }

    /// Check both the model prefix and its bearer before forwarding a call.
    pub fn authorize(&self, model: &str, token: &str) -> Option<(&AccountId, u64)> {
        let (name, id) = model.split_once('/')?;
        let login = self.logins.get(name)?;
        (login.ingress.expose() == token && login.models.values().any(|model| model == id))
            .then_some((&login.relay.account, login.relay.version))
    }

    /// OpenCode talks to the satellite's authenticated ingress, never the
    /// all-account proxy port. Credentials are omitted from the config.
    pub fn providers(&self, ingress: NonZeroU16) -> BTreeMap<String, Value> {
        self.logins
            .iter()
            .map(|(name, login)| {
                let models: BTreeMap<_, _> = login
                    .models
                    .values()
                    .map(|id| (id, json!({"name":id, "modelID":format!("{name}/{id}")})))
                    .collect();
                (
                    name.clone(),
                    json!({
                        "name":name, "package":"@ai-sdk/openai-compatible",
                        "settings":{"baseURL":format!("http://127.0.0.1:{ingress}/v1")},
                        "models":models
                    }),
                )
            })
            .collect()
    }

    /// Only the satellite's ingress and the proxy share this credential.
    pub fn proxy_key(&self) -> &Secret {
        &self.proxy_key
    }

    /// CLIProxyAPI v8, in a private working directory with an empty auth
    /// folder. Commercial mode disables even the error request logger.
    pub fn config(&self, port: NonZeroU16) -> Secret {
        self.launch_config(port, false)
    }

    pub(super) fn launch_config(&self, port: NonZeroU16, tls: bool) -> Secret {
        let groups: Vec<_> = self
            .logins
            .iter()
            .map(|(name, login)| {
                let models: Vec<_> = login
                    .models
                    .iter()
                    .map(|(model, id)| json!({"name":model,"alias":id}))
                    .collect();
                json!({
                    "name":name, "prefix":name, "models":models,
                    "base-url":format!("http://127.0.0.1:{}/v1",login.relay.port),
                    "keys":[{"api-key":login.relay.token.expose()}]
                })
            })
            .collect();
        Secret::new(
            json!({
                "config-version":8,
                "server":{"host":"127.0.0.1", "port":port, "server-id":self.server_id.to_string(),
                    "tls":{"enable":tls, "cert":"cert.pem", "key":"key.pem"},
                    "commercial-mode":true, "discovery":{"enabled":false}, "kv-store":{"disabled":true}},
                "management":{"disable-control-panel":true, "disable-auto-update-panel":true},
                "oauth":{"auth-dir":"./auth"}, "plugins":{"enabled":false},
                "access":{"api-keys":[self.proxy_key.expose()]},
                "routing":{"force-model-prefix":true,
                    "retry":{"request-retry":0,"max-retry-credentials":1,"max-retry-interval":0}},
                "api-keys":{"openai-compatibility":groups}
            })
            .to_string(),
        )
    }
}
