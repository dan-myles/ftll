//! Providers and accounts through OpenCode 2.4.6's own API: integrations (each a provider, with
//! its sign-in methods and connections), models, and credentials. Signing in runs OpenCode's own
//! flow (`/api/integration/{id}/connect/oauth`, or `/connect/command` for a CLI's login), so
//! credentials land in the store of the `opencode serve` FTLL runs, never in FTLL.
//!
//! `GET /api/credential` carries each credential's secret: only its id, provider and whether it
//! is active are read from it, and the rest is dropped at once.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use ftll_backend::{BackendError, Providers, Result, SignInOutcome, SignInStep};
use ftll_protocol::provider::{
    Account, AccountAction, MAX_ACCOUNTS, MAX_MODELS, MAX_PROVIDERS, Method, MethodKind, Model, Provider,
    SignInState,
};
use reqwest::Method as Http;
use serde_json::{Value, json};

use crate::http::Client;

/// How often a wait asks OpenCode whether a sign-in moved.
const POLL: Duration = Duration::from_millis(750);
/// How long a listing waits for a just-started server's provider catalog.
const WARMING: Duration = Duration::from_secs(10);

fn segment(what: &str, id: &str) -> Result<String> {
    let fine = !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-:@".contains(&b));
    if fine {
        Ok(id.to_owned())
    } else {
        Err(BackendError::Other(format!(
            "{what} {id:?} is not an OpenCode id"
        )))
    }
}

/// Every provider OpenCode knows, built from its integrations, models and credentials.
pub async fn list(client: &Client) -> Result<Providers> {
    let version = client.version().await?;
    // A server that just started answers with no integrations until it has read its provider
    // catalog (measured on 2.4.6, cold): wait for it, a little.
    let until = Instant::now() + WARMING;
    let integrations = loop {
        let listed = client
            .json("integration.list", client.request(Http::GET, "/api/integration"))
            .await?;
        let empty = listed
            .get("data")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty);
        if !empty || Instant::now() >= until {
            break listed;
        }
        tokio::time::sleep(POLL).await;
    };
    let models = client
        .json("model.list", client.request(Http::GET, "/api/model"))
        .await?;
    let default = client
        .json("model.default", client.request(Http::GET, "/api/model/default"))
        .await?;
    let active = {
        let credentials = client
            .json("credential.list", client.request(Http::GET, "/api/credential"))
            .await?;
        active_credentials(&credentials)
    };
    Ok(Providers {
        harness: format!("OpenCode {version}"),
        default_model: default.get("data").and_then(model_ref),
        providers: providers(&integrations, &models, &active),
    })
}

/// `provider/model` for a `Model.Info`.
fn model_ref(model: &Value) -> Option<String> {
    let provider = model.get("providerID")?.as_str()?;
    let id = model.get("id")?.as_str()?;
    Some(format!("{provider}/{id}"))
}

/// Which credentials are active, by id. Nothing else of a credential is kept.
fn active_credentials(credentials: &Value) -> HashMap<String, bool> {
    credentials
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|credential| {
            let id = credential.get("id")?.as_str()?.to_owned();
            let active = credential.get("active").and_then(Value::as_bool).unwrap_or(false);
            Some((id, active))
        })
        .collect()
}

fn kind(name: &str) -> Option<MethodKind> {
    Some(match name {
        "oauth" => MethodKind::Oauth,
        "command" => MethodKind::Command,
        "external" => MethodKind::External,
        "key" => MethodKind::Key,
        "env" => MethodKind::Env,
        _ => return None,
    })
}

/// Whether a method's form asks nothing the user must answer first: every field hidden, given
/// a default, or optional.
fn no_questions(method: &Value) -> bool {
    method
        .get("form")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .all(|field| {
            field.get("hidden").and_then(Value::as_bool) == Some(true)
                || field.get("default").is_some()
                || field.get("required").and_then(Value::as_bool) != Some(true)
        })
}

fn method(value: &Value) -> Option<Method> {
    let kind = kind(value.get("type")?.as_str()?)?;
    let id = value.get("id").and_then(Value::as_str).map(str::to_owned);
    let env: Vec<String> = value
        .get("names")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|name| name.as_str().map(str::to_owned))
        .collect();
    let label = value
        .get("label")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| match kind {
            MethodKind::Key => "API key".into(),
            MethodKind::Env => format!("Environment: {}", env.join(", ")),
            _ => "Sign in".into(),
        });
    // A browser or device flow reads the same in every row: "Sign in with GitHub Copilot", not
    // OpenCode's own mix of "Login with …" and bare names.
    let label = if kind == MethodKind::Oauth {
        sign_in_label(&label)
    } else {
        label
    };
    let startable =
        id.is_some() && matches!(kind, MethodKind::Oauth | MethodKind::Command) && no_questions(value);
    Some(Method {
        id,
        kind,
        label,
        startable,
        env,
        // BYOK (K1)
        questions: questions(value),
    })
}

// BYOK (K1)
/// The questions a method's form asks a person: every field not hidden, as text or a choice.
fn questions(method: &Value) -> Vec<ftll_protocol::provider::MethodQuestion> {
    use ftll_protocol::provider::{MethodOption, MethodQuestion};
    let text = |field: &Value, key: &str| {
        field
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    method
        .get("form")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|field| field.get("hidden").and_then(Value::as_bool) != Some(true))
        .filter_map(|field| {
            let key = field.get("key")?.as_str()?.to_owned();
            let when = field
                .get("when")
                .and_then(Value::as_array)
                .and_then(|when| when.first())
                .and_then(|when| {
                    Some((
                        when.get("key")?.as_str()?.to_owned(),
                        when.get("value")?.as_str()?.to_owned(),
                    ))
                });
            Some(MethodQuestion {
                title: Some(text(field, "title"))
                    .filter(|title| !title.is_empty())
                    .unwrap_or_else(|| key.clone()),
                key,
                required: field.get("required").and_then(Value::as_bool) == Some(true),
                options: field
                    .get("options")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|option| {
                        let value = option.get("value")?.as_str()?.to_owned();
                        Some(MethodOption {
                            label: option
                                .get("label")
                                .and_then(Value::as_str)
                                .unwrap_or(&value)
                                .to_owned(),
                            value,
                        })
                    })
                    .collect(),
                placeholder: text(field, "placeholder"),
                default: field.get("default").and_then(Value::as_str).map(str::to_owned),
                when,
            })
        })
        .collect()
}

/// `label` as "Sign in with …".
fn sign_in_label(label: &str) -> String {
    let lower = label.to_lowercase();
    if lower.starts_with("sign in") {
        return label.to_owned();
    }
    let rest = ["login with ", "log in with ", "login ", "log in "]
        .iter()
        .find(|prefix| lower.starts_with(*prefix))
        .map_or(label, |prefix| &label[prefix.len()..]);
    format!("Sign in with {rest}")
}

fn providers(integrations: &Value, models: &Value, active: &HashMap<String, bool>) -> Vec<Provider> {
    let mut by_provider: BTreeMap<String, Vec<Model>> = BTreeMap::new();
    for model in models.get("data").and_then(Value::as_array).into_iter().flatten() {
        if model.get("enabled").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let (Some(provider), Some(id)) = (
            model.get("providerID").and_then(Value::as_str),
            model.get("id").and_then(Value::as_str),
        ) else {
            continue;
        };
        let free = model.get("cost").and_then(Value::as_array).is_some_and(|costs| {
            !costs.is_empty()
                && costs.iter().all(|cost| {
                    cost.get("input").and_then(Value::as_f64) == Some(0.0)
                        && cost.get("output").and_then(Value::as_f64) == Some(0.0)
                })
        });
        let list = by_provider.entry(provider.to_owned()).or_default();
        if list.len() < MAX_MODELS {
            list.push(Model {
                id: id.to_owned(),
                name: model.get("name").and_then(Value::as_str).unwrap_or(id).to_owned(),
                context: model.pointer("/limit/context").and_then(Value::as_u64),
                status: model
                    .get("status")
                    .and_then(Value::as_str)
                    .filter(|status| *status != "active")
                    .map(str::to_owned),
                free,
            });
        }
    }
    let mut out: Vec<Provider> = integrations
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_PROVIDERS)
        .filter_map(|integration| {
            let id = integration.get("id")?.as_str()?.to_owned();
            let name = integration
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(&id)
                .to_owned();
            let mut env_ready = false;
            let mut accounts = Vec::new();
            for connection in integration
                .get("connections")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let problem = connection
                    .pointer("/status/message")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                match connection.get("type").and_then(Value::as_str) {
                    Some("env") => env_ready |= problem.is_none(),
                    Some("credential") if accounts.len() < MAX_ACCOUNTS => {
                        let Some(account) = connection.get("id").and_then(Value::as_str) else {
                            continue;
                        };
                        accounts.push(Account {
                            id: account.to_owned(),
                            label: connection
                                .get("label")
                                .and_then(Value::as_str)
                                .unwrap_or(account)
                                .to_owned(),
                            kind: connection
                                .get("method")
                                .and_then(Value::as_str)
                                .and_then(kind)
                                .unwrap_or(MethodKind::Key),
                            active: active.get(account).copied().unwrap_or(false),
                            problem,
                        });
                    }
                    _ => {}
                }
            }
            // A provider with one account uses it, whatever the flag says.
            if accounts.len() == 1 {
                accounts[0].active = true;
            }
            let models = by_provider.remove(&id).unwrap_or_default();
            Some(Provider {
                ready: env_ready || accounts.iter().any(|a| a.problem.is_none()) || !models.is_empty(),
                disabled: false,
                accounts,
                methods: integration
                    .get("methods")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(method)
                    .collect(),
                models,
                id,
                name,
            })
        })
        .collect();
    // Models of providers OpenCode lists no integration for (custom ones in config).
    for (id, models) in by_provider {
        out.push(Provider {
            name: id.clone(),
            id,
            ready: true,
            disabled: false,
            accounts: Vec::new(),
            methods: Vec::new(),
            models,
        });
    }
    out.sort_by_cached_key(|p| (!p.ready, p.name.to_lowercase()));
    out
}

/// The state an OAuth or command attempt's status answer says.
fn state(status: &Value) -> SignInState {
    match status.pointer("/data/status").and_then(Value::as_str) {
        Some("complete") => SignInState::Complete,
        Some("failed") => SignInState::Failed {
            message: status
                .pointer("/data/message")
                .and_then(Value::as_str)
                .unwrap_or("OpenCode says the sign-in failed")
                .to_owned(),
        },
        Some("pending") => SignInState::Pending,
        _ => SignInState::Expired,
    }
}

#[allow(clippy::cast_possible_truncation, reason = "milliseconds since 1970 fit")]
fn millis(value: Option<&Value>) -> ftll_protocol::Millis {
    value.and_then(Value::as_f64).unwrap_or_default() as i64
}

/// Which flow an attempt is, from its id's provider's methods: command attempts and OAuth
/// attempts have their own status paths. OpenCode's attempt ids look alike, so FTLL asks for
/// OAuth first and falls back to the command path on 404.
async fn status(client: &Client, provider: &str, attempt: &str) -> Result<SignInState> {
    for flow in ["oauth", "command"] {
        let path = format!("/api/integration/{provider}/connect/{flow}/{attempt}");
        if let Some(status) = client
            .json_or_gone("integration.connect.status", client.request(Http::GET, &path))
            .await?
        {
            return Ok(state(&status));
        }
    }
    Ok(SignInState::Expired)
}

/// One step of a sign-in.
pub async fn sign_in(client: &Client, step: SignInStep) -> Result<SignInOutcome> {
    match step {
        SignInStep::Start {
            provider,
            method,
            answers,
            label,
        } => {
            let provider = segment("provider", &provider)?;
            let integration = client
                .json(
                    "integration.get",
                    client.request(Http::GET, &format!("/api/integration/{provider}")),
                )
                .await?;
            let found = integration
                .pointer("/data/methods")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(method_value)
                .find(|(m, _)| m.id.as_deref() == Some(method.as_str()));
            let Some((found, _)) = found else {
                return Err(BackendError::Other(format!(
                    "{provider} has no sign-in method {method:?}"
                )));
            };
            // BYOK (K1): a method with questions starts once each one it asks is answered.
            let answered = |question: &ftll_protocol::provider::MethodQuestion| {
                !question.required
                    || question.default.is_some()
                    || answers
                        .get(&question.key)
                        .is_some_and(|answer| !answer.trim().is_empty())
                    || question
                        .when
                        .as_ref()
                        .is_some_and(|(key, value)| answers.get(key) != Some(value))
            };
            let startable = found.id.is_some()
                && matches!(found.kind, MethodKind::Oauth | MethodKind::Command)
                && found.questions.iter().all(answered);
            if !startable {
                return Err(BackendError::Unsupported {
                    backend: "opencode",
                    feature: "that sign-in method from the app (run `opencode auth login` on the machine)",
                });
            }
            match found.kind {
                MethodKind::Command => {
                    let path = format!("/api/integration/{provider}/connect/command");
                    let started = client
                        .json(
                            "integration.connect.command",
                            client
                                .request(Http::POST, &path)
                                .json(&json!({ "methodID": method })),
                        )
                        .await?;
                    Ok(SignInOutcome::Started {
                        attempt: str_at(&started, "/data/attemptID")?,
                        url: String::new(),
                        instructions: format!("OpenCode runs {} on this machine.", found.label),
                        paste: false,
                        expires_at: millis(started.pointer("/data/time/expires")),
                    })
                }
                _ => {
                    let path = format!("/api/integration/{provider}/connect/oauth");
                    let started = client
                        .json(
                            "integration.connect.oauth",
                            client.request(Http::POST, &path).json(&oauth_body(
                                &method,
                                &answers,
                                label.as_deref(),
                            )),
                        )
                        .await?;
                    Ok(SignInOutcome::Started {
                        attempt: str_at(&started, "/data/attemptID")?,
                        url: str_at(&started, "/data/url")?,
                        instructions: started
                            .pointer("/data/instructions")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        paste: started.pointer("/data/mode").and_then(Value::as_str) == Some("code"),
                        expires_at: millis(started.pointer("/data/time/expires")),
                    })
                }
            }
        }
        SignInStep::Wait {
            provider,
            attempt,
            wait,
        } => {
            let (provider, attempt) = (segment("provider", &provider)?, segment("attempt", &attempt)?);
            let until = Instant::now() + wait;
            loop {
                let now = status(client, &provider, &attempt).await?;
                if now != SignInState::Pending || Instant::now() + POLL > until {
                    return Ok(SignInOutcome::State(now));
                }
                tokio::time::sleep(POLL).await;
            }
        }
        SignInStep::Code {
            provider,
            attempt,
            code,
        } => {
            let (provider, attempt) = (segment("provider", &provider)?, segment("attempt", &attempt)?);
            let path = format!("/api/integration/{provider}/connect/oauth/{attempt}/complete");
            let found = client
                .no_content(
                    "integration.connect.complete",
                    client
                        .request(Http::POST, &path)
                        .json(&json!({ "code": code.trim() })),
                )
                .await?;
            if !found {
                return Ok(SignInOutcome::State(SignInState::Expired));
            }
            Ok(SignInOutcome::State(status(client, &provider, &attempt).await?))
        }
        SignInStep::Cancel { provider, attempt } => {
            let (provider, attempt) = (segment("provider", &provider)?, segment("attempt", &attempt)?);
            for flow in ["oauth", "command"] {
                let path = format!("/api/integration/{provider}/connect/{flow}/{attempt}");
                if client
                    .no_content("integration.connect.cancel", client.request(Http::DELETE, &path))
                    .await?
                {
                    break;
                }
            }
            Ok(SignInOutcome::State(SignInState::Expired))
        }
    }
}

// BYOK (K1)
/// `connect/oauth`'s body: the method, the answers to its questions, and the login's label.
fn oauth_body(
    method: &str,
    answers: &std::collections::BTreeMap<String, String>,
    label: Option<&str>,
) -> Value {
    let mut body = json!({ "methodID": method });
    if !answers.is_empty() {
        body["answer"] = json!(answers);
    }
    if let Some(label) = label {
        body["label"] = json!(label);
    }
    body
}

fn method_value(value: &Value) -> Option<(Method, &Value)> {
    method(value).map(|m| (m, value))
}

fn str_at(value: &Value, pointer: &str) -> Result<String> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| BackendError::Other(format!("OpenCode's answer has no {pointer}")))
}

/// Use or remove one account.
pub async fn account(client: &Client, provider: &str, account: &str, action: AccountAction) -> Result<()> {
    segment("provider", provider)?;
    let account = segment("account", account)?;
    let found = match action {
        AccountAction::Activate => {
            client
                .no_content(
                    "credential.activate",
                    client.request(Http::POST, &format!("/api/credential/{account}/activate")),
                )
                .await?
        }
        AccountAction::SignOut => {
            client
                .no_content(
                    "credential.remove",
                    client.request(Http::DELETE, &format!("/api/credential/{account}")),
                )
                .await?
        }
    };
    if found || action == AccountAction::SignOut {
        Ok(())
    } else {
        Err(BackendError::Other(format!("OpenCode has no account {account}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shapes recorded from OpenCode 2.4.6 (values shortened, no secrets).
    #[test]
    fn integrations_models_and_credentials_become_providers() {
        let integrations = json!({"data": [
            {"id": "anthropic", "name": "Anthropic", "methods": [{"type": "key"}, {"type": "env", "names": ["ANTHROPIC_API_KEY"]}],
             "connections": [{"type": "credential", "id": "cred_1", "label": "Work", "method": "key"},
                             {"type": "credential", "id": "cred_2", "label": "Home", "method": "key", "status": {"status": "needs_auth", "message": "expired"}}]},
            {"id": "opencode", "name": "OpenCode", "methods": [{"type": "key", "label": "API key (service account)"},
                {"id": "device", "type": "oauth", "label": "OpenCode account", "form": [{"key": "server", "hidden": true, "type": "string", "default": "https://opencode.ai/console"}]}],
             "connections": []},
            {"id": "github-copilot", "name": "GitHub Copilot", "methods": [{"id": "device", "type": "oauth", "label": "Login",
                "form": [{"key": "deploymentType", "required": true, "type": "string"}]}], "connections": []},
        ]});
        let models = json!({"data": [
            {"id": "big-pickle", "providerID": "opencode", "name": "Big Pickle", "enabled": true, "status": "active",
             "cost": [{"input": 0, "output": 0}], "limit": {"context": 200000, "output": 32000}},
            {"id": "off", "providerID": "opencode", "name": "Off", "enabled": false},
            {"id": "mine", "providerID": "custom", "name": "Mine"},
        ]});
        let active: HashMap<String, bool> = [("cred_2".to_owned(), true)].into();
        let list = providers(&integrations, &models, &active);
        let names: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            names,
            ["anthropic", "custom", "opencode", "github-copilot"],
            "ready first, by name"
        );
        let anthropic = &list[0];
        assert!(anthropic.ready);
        assert_eq!(anthropic.accounts.len(), 2);
        assert!(anthropic.accounts[1].active && anthropic.accounts[1].problem.as_deref() == Some("expired"));
        let opencode = list.iter().find(|p| p.id == "opencode").unwrap();
        assert_eq!(opencode.models.len(), 1, "disabled models are left out");
        assert!(opencode.models[0].free && opencode.models[0].context == Some(200_000));
        assert!(
            opencode
                .methods
                .iter()
                .any(|m| m.startable && m.kind == MethodKind::Oauth)
        );
        let copilot = list.iter().find(|p| p.id == "github-copilot").unwrap();
        assert!(
            !copilot.ready && copilot.methods.iter().all(|m| !m.startable),
            "a question first: not from the app"
        );
        assert_eq!(
            state(&json!({"data": {"status": "failed", "message": "denied"}})),
            SignInState::Failed {
                message: "denied".into()
            }
        );
        assert!(segment("provider", "../credential").is_err());
        assert_eq!(
            sign_in_label("Login with GitHub Copilot"),
            "Sign in with GitHub Copilot"
        );
        assert_eq!(sign_in_label("OpenCode account"), "Sign in with OpenCode account");
        assert_eq!(sign_in_label("Sign in with ChatGPT"), "Sign in with ChatGPT");
        let label = &opencode.methods.iter().find(|m| m.startable).unwrap().label;
        assert_eq!(label, "Sign in with OpenCode account");
    }
}
