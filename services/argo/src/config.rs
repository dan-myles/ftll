//! Argo's environment, typed by the module Varlock generates from `.env.schema`.
//!
//! In Lambda the deploy passes every value as a plain environment variable,
//! and under `varlock run` Varlock does the same, so both read the process
//! environment. The generated `env::load()` expects Varlock's injected blob
//! instead, which Lambda never has.

use anyhow::Context;

pub use crate::env::Env;

/// Read and validate the environment once, at cold start.
#[expect(
    clippy::disallowed_methods,
    reason = "the one place that reads the process environment"
)]
pub fn load() -> anyhow::Result<Env> {
    let values: serde_json::Map<String, serde_json::Value> = std::env::vars()
        .filter(|(_, value)| !value.is_empty())
        .map(|(key, value)| (key, serde_json::Value::String(value)))
        .collect();

    serde_json::from_value(serde_json::Value::Object(values))
        .context("the environment does not match services/argo/.env.schema")
}
