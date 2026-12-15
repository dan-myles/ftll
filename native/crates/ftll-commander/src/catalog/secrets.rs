//! Secret references resolved on the commander, for the servers it starts or reaches itself (the
//! catalog's tests and gateway) and for Executor's credential. Values come from the
//! FTLL Vault (`secret:NAME`); they live only in memory here and in the child's environment or
//! the outgoing request, never in a log.
//!
//! `deadbolt://` references are resolved by each satellite from its own vault (loadouts), so on
//! the commander they are refused, saying so.

use std::collections::BTreeMap;
use std::sync::Arc;

use ftll_protocol::config::{McpServer, Part, SecretRef, Transport, parts};
use ftll_protocol::{ErrorCode, RpcError};

use crate::Commander;

/// A server with every reference replaced by its value. Its debug output names no value.
pub enum Resolved {
    Local {
        command: Vec<String>,
        env: Vec<(String, String)>,
        secrets: Vec<ftll_protocol::credential::Secret>,
        cwd: Option<String>,
    },
    Remote {
        url: String,
        headers: Vec<(String, String)>,
        secrets: Vec<ftll_protocol::credential::Secret>,
    },
}

impl std::fmt::Debug for Resolved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Resolved::Local { command, .. } => write!(f, "Local({:?})", command.first()),
            Resolved::Remote { url, .. } => write!(f, "Remote({url})"),
        }
    }
}

fn missing(name: &str) -> RpcError {
    RpcError::new(
        ErrorCode::NotFound,
        format!("the commander has no secret {name}; set it with `ftll secret set {name}`"),
    )
}

/// The value of the commander secret `name`.
pub async fn reveal(commander: &Arc<Commander>, name: &str) -> Result<String, RpcError> {
    let wanted = name.to_owned();
    commander
        .read(move |core| crate::secrets::delivery::local(core, &wanted, "catalog"))
        .await
}

/// `value` with its references replaced, from `values` (every secret it names, already revealed).
fn substitute(value: &str, values: &BTreeMap<String, String>) -> Result<String, RpcError> {
    let mut out = String::new();
    for part in parts(value) {
        match part {
            Part::Text(text) => out.push_str(text),
            Part::Secret(SecretRef::Ftll(name)) => {
                out.push_str(values.get(&name).ok_or_else(|| missing(&name))?)
            }
            Part::Secret(SecretRef::Deadbolt(reference)) => {
                return Err(RpcError::new(
                    ErrorCode::Unsupported,
                    format!(
                        "{reference} is a deadbolt reference, which each satellite resolves from its own vault; \
                         the commander can't. Store the value with `ftll secret set` and name it as secret:NAME."
                    ),
                ));
            }
        }
    }
    Ok(out)
}

/// `server` with every reference it names resolved.
pub async fn resolve(commander: &Arc<Commander>, server: &McpServer) -> Result<Resolved, RpcError> {
    if !server.broker.is_empty() {
        return Err(RpcError::new(
            ErrorCode::Unsupported,
            format!(
                "{} uses deadbolt's broker, which runs on satellites; the commander can't start it",
                server.name
            ),
        ));
    }
    let mut values = BTreeMap::new();
    for value in server.values() {
        for part in parts(value) {
            if let Part::Secret(SecretRef::Ftll(name)) = part
                && !values.contains_key(&name)
            {
                let revealed = reveal(commander, &name).await?;
                values.insert(name, revealed);
            }
        }
    }
    match &server.transport {
        Transport::Local { command, env, cwd } => Ok(Resolved::Local {
            command: command.clone(),
            env: env
                .iter()
                .map(|(key, value)| Ok((key.clone(), substitute(value, &values)?)))
                .collect::<Result<_, RpcError>>()?,
            cwd: cwd.clone(),
            secrets: values
                .into_values()
                .map(ftll_protocol::credential::Secret::new)
                .collect(),
        }),
        Transport::Remote { url, headers } => Ok(Resolved::Remote {
            url: url.clone(),
            headers: headers
                .iter()
                .map(|(key, value)| Ok((key.to_ascii_lowercase(), substitute(value, &values)?)))
                .collect::<Result<_, RpcError>>()?,
            secrets: values
                .into_values()
                .map(ftll_protocol::credential::Secret::new)
                .collect(),
        }),
        Transport::Executor => Err(RpcError::new(
            ErrorCode::BadRequest,
            format!("{} isn't a server the commander can start or reach", server.name),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_replaced_and_deadbolt_is_refused() {
        let values = BTreeMap::from([("TOKEN".to_owned(), "abc".to_owned())]);
        assert_eq!(substitute("secret:TOKEN", &values).unwrap(), "abc");
        assert_eq!(
            substitute("Bearer {secret:TOKEN}", &values).unwrap(),
            "Bearer abc"
        );
        assert_eq!(substitute("plain", &values).unwrap(), "plain");
        assert_eq!(
            substitute("secret:OTHER", &values).unwrap_err().code,
            ErrorCode::NotFound
        );
        assert_eq!(
            substitute("deadbolt://vault/item/field", &values)
                .unwrap_err()
                .code,
            ErrorCode::Unsupported
        );
    }
}
