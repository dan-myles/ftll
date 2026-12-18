//! OpenCode 2.4.6's credential store, for the commander's accounts (`docs/BYOK.md`).
//!
//! Measured on 2.4.6: `POST /api/credential` takes `{id, integrationID, label, value, activate}`
//! and answers 409 for an id it has (a value can't be changed in place: `PATCH` takes only a
//! label), so a new value goes in under a new id and the old one is removed after. Creating the
//! first credential of a provider makes it active whatever `activate` says; removing the active
//! one makes another active. `DELETE` and `activate` answer 204 even for an id that isn't there.
//! A credential whose provider is one FTLL adds in config (`providers.<id>`) is sent to it as its
//! key, with no restart.
//!
//! Values pass through here and nowhere else: errors name the operation and the HTTP status only,
//! never OpenCode's body, which could echo a request.

mod usage;

use std::collections::BTreeMap;
use std::time::Duration;

use ftll_backend::{BackendError, CredentialAnswer, CredentialOp, Result, StoredCredential};
use ftll_protocol::credential::{AccountId, Check, Endpoint, Kind, Value as Secret};
use reqwest::Method as Http;
use serde_json::{Value, json};

use crate::http::Client;

/// How long a provider has to answer a key check.
const CHECK_WAIT: Duration = Duration::from_secs(15);

fn id_segment(id: &str) -> Result<&str> {
    let fine = !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-:@".contains(&b));
    if fine {
        Ok(id)
    } else {
        Err(BackendError::Other(format!("{id:?} is not an OpenCode id")))
    }
}

/// Sends `request`, answering whether it succeeded (false for 404), and an error that quotes
/// nothing of the body.
async fn send(operation: &str, request: reqwest::RequestBuilder) -> Result<bool> {
    let response = request
        .send()
        .await
        .map_err(|error| BackendError::Other(format!("opencode {operation}: {}", error.without_url())))?;
    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Ok(false);
    }
    if status.is_success() {
        return Ok(true);
    }
    let message = format!("opencode {operation} returned HTTP {}", status.as_u16());
    Err(if status.is_client_error() {
        BackendError::Refused(message)
    } else {
        BackendError::Other(message)
    })
}

pub async fn run(client: &Client, op: CredentialOp) -> Result<CredentialAnswer> {
    match op {
        CredentialOp::List => list(client).await.map(CredentialAnswer::List),
        CredentialOp::Create {
            id,
            integration,
            label,
            value,
            activate,
        } => {
            id_segment(&id)?;
            let parsed: Value = serde_json::from_str(value.expose())
                .map_err(|_| BackendError::Other(format!("the value for {id} isn't JSON")))?;
            let body = json!({
                "id": id,
                "integrationID": integration,
                "label": label,
                "value": parsed,
                "activate": activate,
            });
            send(
                "credential.create",
                client.request(Http::POST, "/api/credential").json(&body),
            )
            .await?;
            Ok(CredentialAnswer::Done)
        }
        CredentialOp::Delete { id } => {
            let id = id_segment(&id)?;
            send(
                "credential.remove",
                client.request(Http::DELETE, &format!("/api/credential/{id}")),
            )
            .await?;
            Ok(CredentialAnswer::Done)
        }
        CredentialOp::Activate { id } => {
            let id = id_segment(&id)?;
            send(
                "credential.activate",
                client.request(Http::POST, &format!("/api/credential/{id}/activate")),
            )
            .await?;
            Ok(CredentialAnswer::Done)
        }
        CredentialOp::Relabel { id, label } => {
            let id = id_segment(&id)?;
            send(
                "credential.update",
                client
                    .request(Http::PATCH, &format!("/api/credential/{id}"))
                    .json(&json!({ "label": label })),
            )
            .await?;
            Ok(CredentialAnswer::Done)
        }
        CredentialOp::Problems { integrations } => {
            let mut problems = BTreeMap::new();
            for integration in integrations {
                let integration = id_segment(&integration)?;
                let Some(found) = client
                    .json_or_gone(
                        "integration.get",
                        client.request(Http::GET, &format!("/api/integration/{integration}")),
                    )
                    .await?
                else {
                    continue;
                };
                for connection in found
                    .pointer("/data/connections")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let (Some(id), Some(message)) = (
                        connection.get("id").and_then(Value::as_str),
                        connection.pointer("/status/message").and_then(Value::as_str),
                    ) else {
                        continue;
                    };
                    problems.insert(id.to_owned(), message.to_owned());
                }
            }
            Ok(CredentialAnswer::Problems(problems))
        }
        CredentialOp::Known { integration } => {
            let integration = id_segment(&integration)?;
            let found = client
                .json_or_gone(
                    "integration.get",
                    client.request(Http::GET, &format!("/api/integration/{integration}")),
                )
                .await?;
            Ok(CredentialAnswer::Known(found.is_some()))
        }
        CredentialOp::Usage {
            local,
            integration,
            value,
            endpoint,
        } => {
            let meters = usage::read(client, &local, &integration, &value, endpoint.as_ref()).await;
            Ok(CredentialAnswer::Usage(meters))
        }
        CredentialOp::Check {
            integration,
            value,
            endpoint,
        } => Ok(CredentialAnswer::Check(
            check(&integration, &value, endpoint.as_ref()).await,
        )),
    }
}

fn managed_key(copy: &StoredCredential) -> bool {
    AccountId::parse_local(&copy.id).is_some()
        || copy.integration.strip_prefix("ftll-pin-").is_some_and(|suffix| {
            suffix.len() == 32
                && suffix.bytes().all(|b| b.is_ascii_hexdigit())
                && copy
                    .id
                    .strip_prefix(&copy.integration)
                    .and_then(|rest| rest.strip_prefix('-'))
                    .is_some_and(|id| uuid::Uuid::try_parse(id).is_ok())
        })
}

/// OpenCode 2.4.6 stores credentials in the session database. The server that
/// ignores project config has a separate database. Give it only the selected
/// FTLL API key for each provider. Local logins and refresh tokens stay put.
pub(crate) async fn sync_keys(native: &Client, restricted: &Client) -> Result<()> {
    let mut missing = list(native)
        .await?
        .into_iter()
        .filter(|c| c.active && managed_key(c) && c.value.check().is_ok_and(|info| info.kind == Kind::Key))
        .map(|c| (c.id.clone(), c))
        .collect::<BTreeMap<_, _>>();
    for copy in list(restricted).await? {
        if !managed_key(&copy) {
            continue;
        }
        if let Some(key) = missing.get(&copy.id)
            && key.integration == copy.integration
            && key.value == copy.value
        {
            missing.remove(&copy.id);
            if !copy.active {
                run(restricted, CredentialOp::Activate { id: copy.id }).await?;
            }
        } else {
            run(restricted, CredentialOp::Delete { id: copy.id }).await?;
        }
    }
    for key in missing.into_values() {
        run(
            restricted,
            CredentialOp::Create {
                id: key.id,
                integration: key.integration,
                label: key.label,
                value: key.value,
                activate: true,
            },
        )
        .await?;
    }
    Ok(())
}

/// Every credential OpenCode keeps, with its value. Entries it can't read are skipped.
async fn list(client: &Client) -> Result<Vec<StoredCredential>> {
    let listed = client
        .json("credential.list", client.request(Http::GET, "/api/credential"))
        .await?;
    Ok(listed
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            Some(StoredCredential {
                id: entry.get("id")?.as_str()?.to_owned(),
                integration: entry.get("integrationID")?.as_str()?.to_owned(),
                label: entry
                    .get("label")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                active: entry.get("active").and_then(Value::as_bool).unwrap_or(false),
                value: Secret(ftll_protocol::credential::Secret::new(
                    entry.get("value")?.to_string(),
                )),
            })
        })
        .collect())
}

/// Where a provider lists models for a key, and how the key is sent: the providers whose list
/// endpoint refuses a bad key. Others aren't checked.
fn models_url(integration: &str) -> Option<(&'static str, Auth)> {
    Some(match integration {
        "anthropic" => ("https://api.anthropic.com/v1/models", Auth::Anthropic),
        "openai" => ("https://api.openai.com/v1/models", Auth::Bearer),
        "openrouter" => ("https://openrouter.ai/api/v1/key", Auth::Bearer),
        "groq" => ("https://api.groq.com/openai/v1/models", Auth::Bearer),
        "mistral" => ("https://api.mistral.ai/v1/models", Auth::Bearer),
        "deepseek" => ("https://api.deepseek.com/models", Auth::Bearer),
        "xai" => ("https://api.x.ai/v1/models", Auth::Bearer),
        "fireworks-ai" => ("https://api.fireworks.ai/inference/v1/models", Auth::Bearer),
        "togetherai" => ("https://api.together.xyz/v1/models", Auth::Bearer),
        _ => return None,
    })
}

#[derive(Clone, Copy)]
enum Auth {
    Bearer,
    Anthropic,
}

/// Asks the provider whether `value` works: lists its models with it. Only a refusal (401, 403)
/// rejects it; anything else leaves it unchecked.
pub async fn check(integration: &str, value: &Secret, endpoint: Option<&Endpoint>) -> Check {
    let key = serde_json::from_str::<Value>(value.expose())
        .ok()
        .and_then(|value| value.get("key").and_then(Value::as_str).map(str::to_owned));
    let Some(key) = key.map(ftll_protocol::credential::Secret::new) else {
        return Check::Unchecked {
            reason: "only keys are checked".into(),
        };
    };
    let (url, auth) = match endpoint {
        Some(endpoint) => (
            format!("{}/models", endpoint.base_url.trim_end_matches('/')),
            Auth::Bearer,
        ),
        None => match models_url(integration) {
            Some((url, auth)) => (url.to_owned(), auth),
            None => {
                return Check::Unchecked {
                    reason: format!("FTLL can't check a {integration} key before using it"),
                };
            }
        },
    };
    let http = match reqwest::Client::builder().timeout(CHECK_WAIT).build() {
        Ok(http) => http,
        Err(_) => {
            return Check::Unchecked {
                reason: "no HTTP client".into(),
            };
        }
    };
    let request = match auth {
        Auth::Bearer => http.get(&url).bearer_auth(key.expose()),
        Auth::Anthropic => http
            .get(&url)
            .header("x-api-key", key.expose())
            .header("anthropic-version", "2023-06-01"),
    };
    let response = match request.send().await {
        Ok(response) => response,
        Err(error) => {
            return Check::Unchecked {
                reason: format!("the provider didn't answer: {}", error.without_url()),
            };
        }
    };
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Check::Rejected {
            reason: format!("the provider refused the key (HTTP {})", status.as_u16()),
        };
    }
    if !status.is_success() {
        return Check::Unchecked {
            reason: format!("the provider answered HTTP {}", status.as_u16()),
        };
    }
    let body = crate::http::bounded_body("models", response, 4 * 1024 * 1024)
        .await
        .unwrap_or_default();
    let models = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|body| body.get("data").and_then(Value::as_array).cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|model| model.get("id").and_then(Value::as_str).map(str::to_owned))
        .take(ftll_protocol::credential::MAX_MODELS)
        .collect();
    Check::Accepted { models }
}
