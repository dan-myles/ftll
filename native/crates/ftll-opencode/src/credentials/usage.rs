//! Allowances for one login. Only read provider data, never activate a credential
//! to inspect it. A missing or unreadable answer leaves the meter absent.
use std::time::Duration;

use ftll_protocol::credential::{Endpoint, Meter, Reading, Value as Login, Window};
use reqwest::{Method, header::HeaderMap};
use serde_json::Value;

use super::{Auth, Client, models_url};

const WAIT: Duration = Duration::from_secs(4);

pub(super) async fn read(
    client: &Client,
    local: &str,
    integration: &str,
    value: &Login,
    endpoint: Option<&Endpoint>,
) -> Vec<Meter> {
    tokio::time::timeout(WAIT, fetch(client, local, integration, value, endpoint))
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

async fn fetch(
    client: &Client,
    local: &str,
    integration: &str,
    value: &Login,
    endpoint: Option<&Endpoint>,
) -> Option<Vec<Meter>> {
    let login: Value = serde_json::from_str(value.expose()).ok()?;
    let kind = login.get("type")?.as_str()?;
    if integration == "opencode" && endpoint.is_none() && matches!(kind, "oauth" | "key") {
        // OpenCode's local API only reports the active workspace. Never activate
        // a different login to ask about its limits.
        let workspace = login.pointer("/metadata/orgID")?.as_str()?;
        let installed = async || {
            super::list(client)
                .await
                .ok()?
                .into_iter()
                .find(|c| c.integration == integration && c.id == local && c.value == *value)
                .map(|c| c.active)
        };
        if !installed().await? {
            return direct_console(&login, workspace).await;
        }
        let body = client
            .json(
                "usage.limits",
                client.request(Method::GET, "/api/experimental/usage/limits"),
            )
            .await
            .ok()?;
        if !installed().await? {
            return None;
        }
        return console(&body, workspace);
    }
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(WAIT)
        .build()
        .ok()?;
    let request = match (kind, integration, endpoint) {
        ("oauth", "anthropic", None) => http
            .get("https://api.anthropic.com/api/oauth/usage")
            .bearer_auth(login.get("access")?.as_str()?)
            .header("anthropic-beta", "oauth-2025-04-20"),
        // OpenCode's ChatGPT token sharing only grants access to the OpenAI API.
        ("oauth", "openai", None) if login.get("methodID")?.as_str()? == "chatgpt-token-sharing" => http
            .get(models_url("openai")?.0)
            .bearer_auth(login.get("access")?.as_str()?),
        ("oauth", "openai", None)
            if matches!(
                login.get("methodID")?.as_str()?,
                "chatgpt-browser" | "chatgpt-headless"
            ) =>
        {
            let mut request = http
                .get("https://chatgpt.com/backend-api/wham/usage")
                .bearer_auth(login.get("access")?.as_str()?);
            if let Some(id) = login
                .pointer("/metadata/accountId")
                .or_else(|| login.pointer("/metadata/accountID"))
                .and_then(Value::as_str)
            {
                request = request.header("ChatGPT-Account-Id", id);
            }
            request
        }
        ("key", _, endpoint) => {
            let key = login.get("key")?.as_str()?;
            let (url, auth) = match endpoint {
                Some(e) if e.id == integration => (
                    format!("{}/models", e.base_url.trim_end_matches('/')),
                    Auth::Bearer,
                ),
                Some(_) => return None,
                None => {
                    let (url, auth) = models_url(integration)?;
                    (url.to_owned(), auth)
                }
            };
            match auth {
                Auth::Bearer => http.get(url).bearer_auth(key),
                Auth::Anthropic => http
                    .get(url)
                    .header("x-api-key", key)
                    .header("anthropic-version", "2023-06-01"),
            }
        }
        _ => return None,
    };
    let response = request.send().await.ok()?;
    let ok = response.status().is_success();
    if !ok && response.status() != reqwest::StatusCode::TOO_MANY_REQUESTS {
        return None;
    }
    let mut meters = headers(response.headers());
    if ok
        && endpoint.is_none()
        && (kind == "oauth" || integration == "openrouter")
        && let Ok(bytes) = crate::http::bounded_body("account usage", response, 256 * 1024).await
        && let Ok(body) = serde_json::from_slice::<Value>(&bytes)
    {
        if integration == "openai" {
            meters.extend(codex(&body));
        } else if integration == "anthropic" {
            meters.extend(claude(&body));
        } else if let Some(data) = body.get("data") {
            meters.extend(openrouter(data));
        }
    }
    Some(meters)
}

/// OpenCode's ConsoleAccess.server defaults to the public Console and maps
/// the old host to it. A custom Console needs OpenCode's own active lookup.
fn public_console(login: &Value) -> bool {
    match login.pointer("/metadata/server") {
        None => true,
        Some(Value::String(server)) => matches!(
            server.trim_end_matches('/'),
            "https://opencode.ai/console" | "https://console.opencode.ai"
        ),
        Some(_) => false,
    }
}

/// OpenCode 2.4.6's Console requests for an inactive login.
async fn direct_console(login: &Value, workspace: &str) -> Option<Vec<Meter>> {
    if workspace.is_empty() || !public_console(login) {
        return None;
    }
    let token = login.get("access").or_else(|| login.get("key"))?.as_str()?;
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(WAIT)
        .build()
        .ok()?;
    let get = async |url: &str, header: &str| {
        let response = http
            .get(url)
            .bearer_auth(token)
            .header(header, workspace)
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let bytes = crate::http::bounded_body("Console usage", response, 256 * 1024)
            .await
            .ok()?;
        serde_json::from_slice::<Value>(&bytes).ok()
    };
    let (go, budgets) = tokio::join!(
        get("https://opencode.ai/zen/go/v1/usage", "x-opencode-org-id"),
        get(
            "https://opencode.ai/console/api/policies/current-budgets",
            "x-org-id"
        )
    );
    Some(console_meters(
        go.as_ref().and_then(|g| g.get("usage")),
        budgets.as_ref(),
    ))
}

fn percent(window: Window, used: f64, limited: bool, resets_at: Option<i64>) -> Option<Meter> {
    (used.is_finite() && used >= 0.0).then_some(Meter {
        window,
        reading: Reading::Allowance {
            percent: used.min(100.0) as u8,
            limited,
        },
        resets_at: resets_at.filter(|at| *at > 0),
    })
}

fn resets(data: &Value) -> Option<i64> {
    let at = data.get("resetsAt")?;
    at.as_i64().or_else(|| reset(at.as_str()?))
}

fn budget(data: &Value, spent: &str) -> Option<Meter> {
    let limit = data.get("limit").or_else(|| data.get("limitDollars"))?.as_f64()?;
    let used = data.get(spent)?.as_f64()?;
    if limit <= 0.0 {
        return None;
    }
    percent(Window::Budget, 100.0 * used / limit, used >= limit, resets(data))
}

/// A resetting key's all-time spend is not the spend in the current window.
fn openrouter(data: &Value) -> Option<Meter> {
    let field = match data.get("limit_reset").and_then(Value::as_str) {
        Some("daily") => "usage_daily",
        Some("weekly") => "usage_weekly",
        Some("monthly") => "usage_monthly",
        None => "usage",
        Some(_) => return None,
    };
    if let Some(meter) = budget(data, field) {
        return Some(meter);
    }
    let amount = data.get("usage")?.as_f64()?;
    (amount.is_finite() && amount >= 0.0).then_some(Meter {
        window: Window::Budget,
        reading: Reading::Spend {
            usd_micros: (amount * 1_000_000.0).round() as u64,
        },
        resets_at: None,
    })
}

fn claude(body: &Value) -> Vec<Meter> {
    [("five_hour", Window::Rolling), ("seven_day", Window::Weekly)]
        .into_iter()
        .filter_map(|(key, window)| {
            let data = body.get(key)?;
            let used = data.get("utilization")?.as_f64()?;
            let at = data.get("resets_at").and_then(Value::as_str).and_then(reset);
            percent(window, used, used >= 100.0, at)
        })
        .collect()
}

fn console(body: &Value, workspace: &str) -> Option<Vec<Meter>> {
    let data = body.get("data")?;
    if workspace.is_empty() || data.pointer("/workspace/id")?.as_str()? != workspace {
        return None;
    }
    Some(console_meters(data.get("go"), data.get("budgets")))
}

fn console_meters(go: Option<&Value>, budgets: Option<&Value>) -> Vec<Meter> {
    let mut meters = Vec::new();
    for (key, window) in [
        ("rolling", Window::Rolling),
        ("weekly", Window::Weekly),
        ("monthly", Window::Monthly),
    ] {
        if let Some(m) = go.and_then(|go| go.get(key))
            && let Some(used) = m.get("percent").and_then(Value::as_f64)
            && let Some(limited) =
                m.get("limited")
                    .and_then(Value::as_bool)
                    .or_else(|| match m.get("status")?.as_str()? {
                        "rate-limited" => Some(true),
                        "ok" => Some(false),
                        _ => None,
                    })
        {
            meters.extend(percent(window, used, limited, resets(m)));
        }
    }
    meters.extend(
        budgets
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|b| budget(b, "spent").or_else(|| budget(b, "spentDollars"))),
    );
    meters
}

fn codex(body: &Value) -> Vec<Meter> {
    ["primary_window", "secondary_window"]
        .into_iter()
        .filter_map(|name| {
            let data = body.get("rate_limit")?.get(name)?;
            let used = data.get("used_percent")?.as_f64()?;
            let window = match data.get("limit_window_seconds").and_then(Value::as_u64) {
                Some(604800) => Window::Weekly,
                _ => Window::Rolling,
            };
            let at = data
                .get("reset_at")
                .and_then(Value::as_i64)
                .and_then(|s| s.checked_mul(1000));
            percent(window, used, used >= 100.0, at)
        })
        .collect()
}

/// Rate limits describe the request or token window, not plan credits.
fn headers(headers: &HeaderMap) -> Vec<Meter> {
    let mut meters = Vec::new();
    for (resource, window) in [("requests", Window::Requests), ("tokens", Window::Tokens)] {
        for prefix in ["x-ratelimit", "anthropic-ratelimit"] {
            let field = |part: &str| {
                let header = if prefix == "x-ratelimit" {
                    format!("{prefix}-{part}-{resource}")
                } else {
                    format!("{prefix}-{resource}-{part}")
                };
                headers.get(header)?.to_str().ok()
            };
            let number = |key| field(key)?.parse::<u64>().ok();
            if let (Some(limit), Some(left)) = (number("limit"), number("remaining"))
                && limit > 0
                && left <= limit
            {
                let at = field("reset").and_then(reset);
                meters.extend(percent(
                    window,
                    100.0 * (limit - left) as f64 / limit as f64,
                    left == 0,
                    at,
                ));
                break;
            }
        }
    }
    meters
}

fn reset(s: &str) -> Option<i64> {
    if let Ok(at) = s.parse::<jiff::Timestamp>() {
        return Some(at.as_millisecond());
    }
    if let Ok(d) = s.parse::<jiff::SignedDuration>() {
        return jiff::Timestamp::now()
            .checked_add(d)
            .ok()
            .map(|t| t.as_millisecond());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn allowance(percent: u8) -> Reading {
        Reading::Allowance {
            percent,
            limited: percent == 100,
        }
    }

    #[test]
    fn allowances_need_complete_measurements_and_the_right_workspace() {
        assert!(public_console(&json!({"metadata":{"orgID":"work"}})));
        assert!(public_console(
            &json!({"metadata":{"server":"https://console.opencode.ai/"}})
        ));
        assert!(!public_console(
            &json!({"metadata":{"server":"https://example.org/console"}})
        ));
        let data = json!({"data": {
            "workspace":{"id":"work"},
            "go":{"weekly":{"percent":91.8, "limited":false, "resetsAt":77000},
                  "rolling":{"limited":false}},
            "budgets":[{"limit":12,"spent":12}]
        }});
        assert!(console(&data, "personal").is_none());
        let meters = console(&data, "work").unwrap();
        assert_eq!(meters.len(), 2);
        assert_eq!(
            (meters[0].reading, meters[0].resets_at),
            (allowance(91), Some(77000))
        );
        assert_eq!(meters[1].reading, allowance(100));
        let inactive = console_meters(
            Some(
                &json!({"rolling":{"percent":99,"status":"rate-limited","resetsAt":"2026-12-16T03:17:00Z"}}),
            ),
            Some(&json!([{"limitDollars":20,"spentDollars":4}])),
        );
        assert_eq!(
            inactive[0].reading,
            Reading::Allowance {
                percent: 99,
                limited: true
            }
        );
        assert!(inactive[0].resets_at.is_some());
        assert_eq!(inactive[1].reading, allowance(20));
        let codex = codex(&json!({"rate_limit":{
            "primary_window":{"used_percent":17,"limit_window_seconds":18000},
            "secondary_window":{"used_percent":100,"limit_window_seconds":604800,"reset_at":77}
        }}));
        assert_eq!(
            codex[1],
            Meter {
                window: Window::Weekly,
                reading: allowance(100),
                resets_at: Some(77000)
            }
        );
        assert_eq!(
            claude(&json!({"five_hour":{"utilization":87.5}}))[0].reading,
            allowance(87)
        );
        assert_eq!(
            openrouter(&json!({"limit":20,"usage":80,"usage_daily":8,"limit_reset":"daily"}))
                .unwrap()
                .reading,
            allowance(40)
        );
        assert_eq!(
            openrouter(&json!({"limit":null,"usage":8})).unwrap().reading,
            Reading::Spend {
                usd_micros: 8_000_000
            }
        );
        let mut h = HeaderMap::new();
        h.insert("x-ratelimit-limit-tokens", "1000".parse().unwrap());
        assert!(headers(&h).is_empty());
        h.insert("x-ratelimit-remaining-tokens", "0".parse().unwrap());
        h.insert("anthropic-ratelimit-requests-limit", "50".parse().unwrap());
        h.insert("anthropic-ratelimit-requests-remaining", "6".parse().unwrap());
        h.insert(
            "anthropic-ratelimit-requests-reset",
            "2026-12-16T03:17:00Z".parse().unwrap(),
        );
        let h = headers(&h);
        assert_eq!(h[0].reading, allowance(88));
        assert!(h[0].resets_at.is_some());
        assert_eq!(h[1].reading, allowance(100));
    }
}
