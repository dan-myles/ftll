//! Lambda entry: read the environment, install telemetry, and serve Argo.
//!
//! Lambda freezes the sandbox as soon as an invocation answers, so
//! `lambda_runtime`'s `OpenTelemetryLayer` flushes finished spans after each
//! one, once the response is complete.

use argo::services::outbound::Http;
use argo::services::telemetry::Telemetry;
use lambda_http::lambda_runtime::Runtime;
use lambda_http::lambda_runtime::layers::OpenTelemetryLayer;

#[tokio::main]
async fn main() -> Result<(), lambda_http::Error> {
    let env = argo::config::load()?;
    let http = Http::new()?;
    let telemetry = Telemetry::install(&env, &http)?;
    let app = argo::app(&env, &http)?;

    // `lambda_http::runtime` would also require a `Sync` response, which
    // axum's body is not. `lambda_http::run` builds its runtime from this
    // same adapter, without the layer.
    Runtime::new(lambda_http::Adapter::from(app))
        .layer(OpenTelemetryLayer::new(move || telemetry.flush()))
        .run()
        .await
}
