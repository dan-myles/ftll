//! Feature flags, evaluated remotely by PostHog for one customer at a time.
//!
//! Evaluation is best effort, as the OpenFeature PostHog provider made it: two
//! seconds, no retries, and the manifest's default on any failure or unknown
//! flag. `build.rs` generates one method per flag in `flags/manifest.json`,
//! such as `customer_dashboard`, and this module includes them.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use serde_json::{Value, json};

use crate::config::Env;
use crate::services::outbound::{self, Http};

#[derive(Clone)]
pub struct Flags(Arc<Inner>);

struct Inner {
    http: outbound::Client,
    url: String,
    token: String,
}

impl Flags {
    pub fn new(env: &Env, http: &Http) -> Self {
        let http = http.client(Duration::from_secs(2));
        Self(Arc::new(Inner {
            http,
            url: format!("{}/flags/?v=2", env.posthog_host.trim_end_matches('/')),
            token: env.posthog_project_token.clone(),
        }))
    }

    async fn evaluate(&self, key: &str, targeting_key: &str) -> Result<Option<bool>> {
        let body = json!({
            "api_key": self.0.token,
            "distinct_id": targeting_key,
            "flag_keys_to_evaluate": [key],
        });
        let response: Value = self
            .0
            .http
            .post(&self.0.url)
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(response["flags"][key]["enabled"].as_bool())
    }
}

include!(concat!(env!("OUT_DIR"), "/flags.rs"));

impl Flags {
    /// The flag's value for `targeting_key`, or `default` when it cannot be
    /// evaluated. Each evaluation is a `feature_flag.evaluation` event, so a
    /// trace shows which flags shaped the request.
    async fn boolean(&self, key: &'static str, default: bool, targeting_key: &str) -> bool {
        let (value, reason) = match self.evaluate(key, targeting_key).await {
            Ok(Some(value)) => (value, "targeting_match"),
            Ok(None) => (default, "default"),
            Err(error) => {
                tracing::warn!(
                    flag = key,
                    error = format!("{error:#}"),
                    "Flag evaluation failed; using its default"
                );
                (default, "error")
            }
        };

        tracing::info!(
            event.name = "feature_flag.evaluation",
            feature_flag.key = key,
            feature_flag.provider.name = "posthog",
            feature_flag.result.value = value,
            feature_flag.result.reason = reason,
            "Flag evaluated"
        );
        value
    }
}
