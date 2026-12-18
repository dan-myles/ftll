use std::collections::BTreeMap;

use ftll_protocol::credential::{Endpoint, EndpointModel, Kind, Secret, Wanted};
use reqwest::Url;

pub(super) fn target(account: &Wanted, endpoints: &BTreeMap<String, Endpoint>) -> Option<Endpoint> {
    key(account)?;
    let endpoint = match account.kind {
        Kind::Oauth => return None,
        Kind::Endpoint => endpoints.get(&account.integration)?.clone(),
        Kind::Key if !endpoints.contains_key(&account.integration) => chat(&account.integration)?,
        Kind::Key => return None,
    };
    endpoint.validate().ok()?;
    url(&endpoint)?;
    let mut seen = std::collections::BTreeSet::new();
    if endpoint.models.is_empty() || endpoint.models.iter().any(|m| !seen.insert(&m.id)) {
        return None;
    }
    accepts(account, &endpoint).then_some(endpoint)
}

pub(super) fn accepts(account: &Wanted, endpoint: &Endpoint) -> bool {
    !account.integration.starts_with("ftll-pin-")
        && account.integration == endpoint.id
        && match account.kind {
            Kind::Oauth => false,
            Kind::Endpoint => true,
            Kind::Key => chat(&account.integration).as_ref() == Some(endpoint),
        }
}

fn chat(provider: &str) -> Option<Endpoint> {
    let (base, models): (_, &[&str]) = match provider {
        "openai" => (
            "https://api.openai.com/v1",
            &["gpt-4.1", "gpt-4.1-mini", "gpt-4.1-nano", "gpt-4o", "gpt-4o-mini"],
        ),
        "groq" => (
            "https://api.groq.com/openai/v1",
            &["llama-3.1-8b-instant", "llama-3.3-70b-versatile"],
        ),
        "deepseek" => (
            "https://api.deepseek.com",
            &["deepseek-chat", "deepseek-reasoner"],
        ),
        _ => return None,
    };
    Some(Endpoint {
        id: provider.into(),
        name: provider.into(),
        base_url: base.into(),
        models: models
            .iter()
            .map(|id| EndpointModel {
                id: (*id).into(),
                name: String::new(),
            })
            .collect(),
    })
}

pub(super) fn url(endpoint: &Endpoint) -> Option<Url> {
    let base = endpoint.base_url.trim_end_matches('/');
    let url = Url::parse(&format!("{base}/chat/completions")).ok()?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || base.contains('\\')
        || !(url.scheme() == "https"
            || (url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))))
    {
        return None;
    }
    Some(url)
}

pub(super) fn key(account: &Wanted) -> Option<Secret> {
    if account.value.check().ok()?.kind != Kind::Key {
        return None;
    }
    #[derive(serde::Deserialize)]
    struct Key {
        key: Secret,
    }
    let Key { key } = serde_json::from_str(account.value.expose()).ok()?;
    (!key.is_empty() && key.expose().bytes().all(|b| b.is_ascii_graphic())).then_some(key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftll_protocol::credential::{AccountId, Value};

    #[test]
    fn provider_keys_have_fixed_chat_destinations_and_cannot_follow_endpoint_overrides() {
        for (integration, model, expected) in [
            (
                "openai",
                "gpt-4.1-mini",
                "https://api.openai.com/v1/chat/completions",
            ),
            (
                "groq",
                "llama-3.1-8b-instant",
                "https://api.groq.com/openai/v1/chat/completions",
            ),
            (
                "deepseek",
                "deepseek-chat",
                "https://api.deepseek.com/chat/completions",
            ),
        ] {
            let mut account = Wanted {
                id: AccountId("acc_work".into()),
                integration: integration.into(),
                label: "Work".into(),
                kind: Kind::Key,
                version: 1,
                active: false,
                value: Value::key("work-key"),
            };
            let mut endpoint = target(&account, &BTreeMap::new()).unwrap();
            assert_eq!(url(&endpoint).unwrap().as_str(), expected);
            assert!(endpoint.models.iter().any(|m| m.id == model));
            endpoint.base_url = "https://elsewhere.invalid".into();
            assert!(!accepts(&account, &endpoint));
            let custom = BTreeMap::from([(integration.into(), endpoint)]);
            assert!(target(&account, &custom).is_none());
            account.kind = Kind::Endpoint;
            account.value = Value(Secret::new(
                r#"{"type":"oauth","access":"private","expires":1,"key":"decoy"}"#,
            ));
            assert!(target(&account, &custom).is_none());
        }
    }
}
