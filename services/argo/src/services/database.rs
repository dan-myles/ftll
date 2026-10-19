//! The Postgres pool, shared by every repository, and the span each SQL
//! statement runs in.

use std::str::FromStr;
use std::time::{Duration, Instant};

use anyhow::Context;
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

use tracing::Instrument;

use crate::config::Env;
use crate::services::telemetry::tally;

/// Connect lazily: the first query opens a connection, so a cold start that
/// never touches the database never waits for one. A sandbox serves one request
/// at a time, so two connections are plenty.
pub fn connect(env: &Env) -> anyhow::Result<PgPool> {
    let options = PgConnectOptions::from_str(&env.database_url)
        .context("DATABASE_URL is not a Postgres URL")?;

    Ok(PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(10))
        .connect_lazy_with(options))
}

/// Run one SQL statement in its own client span, named after its summary
/// such as `SELECT users`, and count it toward the request's tally.
///
/// OpenTelemetry's database conventions name a statement by its operation and
/// table, so an agent can group every run of the same query; the text itself
/// is not recorded.
pub async fn statement<T, E>(
    summary: &'static str,
    query: impl Future<Output = Result<T, E>>,
) -> Result<T, E> {
    let (operation, collection) = summary.split_once(' ').unwrap_or((summary, ""));
    let span = tracing::info_span!(
        "db.statement",
        otel.name = summary,
        otel.kind = "client",
        otel.status_code = tracing::field::Empty,
        db.system.name = "postgresql",
        db.query.summary = summary,
        db.operation.name = operation,
        db.collection.name = collection,
    );

    let started = Instant::now();
    let result = query.instrument(span.clone()).await;
    tally::statement(started.elapsed());
    if result.is_err() {
        span.record("otel.status_code", "ERROR");
    }
    result
}
