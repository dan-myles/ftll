//! Argo: the FTLL HTTP API.
//!
//! Wiring only. Each module's `routes.rs` registers its endpoints with aide,
//! which documents them from their Rust types; this file joins them to their
//! services and serves them. `openapi.rs` turns the same routes into the
//! OpenAPI document the TypeScript client is generated from. `app` takes the
//! environment `.env.schema` declares; `main.rs` reads it, installs
//! telemetry, and serves the router on Lambda.
//!
//! Routes, the operation each serves, and the module that owns it. The first
//! block is the application API; the second is browser redirects and provider
//! deliveries, which no client calls. `webhooks` belongs to no module: it is
//! the provider edge, and lives in `webhooks/`.
//!
//!   GET  /api/v1/account                  accountGet                    account
//!   GET  /api/v1/products                 productsList                  billing
//!   GET  /api/v1/billing                  billingGet                    billing
//!   POST /api/v1/checkout/sessions        checkoutSessionsCreate        billing
//!   POST /`api/v1/billing_portal/sessions`  billingPortalSessionsCreate   billing
//!
//!   GET  /`api/v1/auth/{sign_in,callback,sign_out`}      auth*          auth
//!   POST /api/v1/webhooks/workos                       webhooksWorkos webhooks
//!
//! The browser's telemetry relay speaks OTLP and Sentry's envelope protocol,
//! not the API's, so it stays out of the OpenAPI document:
//!
//!   POST /`api/v1/signals/{spans,records,envelope`}                   signals
//!
//! Every contract failure answers `{ error: { code, message } }`; see
//! `error.rs`. A body or query axum cannot decode answers axum's own 4xx, a
//! path no route matches answers an empty 404, and a defect answers an empty
//! 500; the client shows its own fallback for those, and defects are logged.

pub mod config;
#[rustfmt::skip]
#[expect(
    clippy::pedantic,
    clippy::disallowed_methods,
    reason = "varlock generates this module"
)]
pub mod env;
pub mod error;
pub mod middleware;
pub mod modules;
pub mod openapi;
pub mod services;
pub mod shared;
pub mod webhooks;

use std::time::Duration;

use aide::axum::ApiRouter;
use axum::Router;
use http::{HeaderValue, StatusCode, header};
use sentry::integrations::tower::NewSentryLayer;
use tower::ServiceBuilder;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::sensitive_headers::{
    SetSensitiveRequestHeadersLayer, SetSensitiveResponseHeadersLayer,
};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

use crate::config::Env;
use crate::modules::signals::{self, Signals};
use crate::modules::users::Users;
use crate::modules::{account, account::Account, auth, auth::Auth, billing, billing::Billing};
use crate::services::{
    database, flags::Flags, hookdeck::Hookdeck, outbound::Http, polar::Polar, telemetry,
    workos::Workos,
};

/// How long a request may run. CloudFront gives up on the origin after its
/// default 30 seconds, so answer a clean 503 before that.
const TIMEOUT: Duration = Duration::from_secs(25);

/// Everything a request can reach: each module's public service.
///
/// Built once per Lambda sandbox, never per request, so the database pool,
/// HTTP clients, and cached signing keys live for the sandbox's lifetime.
/// Cloning is cheap: every service shares its clients.
#[derive(Clone)]
pub struct App {
    pub users: Users,
    pub auth: Auth,
    pub account: Account,
    pub billing: Billing,
    pub signals: Signals,
    /// Webhooks verify Hookdeck's relay signature; they are not a module.
    pub hookdeck: Hookdeck,
}

/// Endpoints and their documentation, split by who may call them.
pub struct Routes {
    /// Anyone may call these.
    pub open: ApiRouter<App>,
    /// These need a signed-in customer. The authentication middleware guards
    /// them, and their handlers extract the `Caller` it resolves.
    pub customer: ApiRouter<App>,
}

impl Default for Routes {
    fn default() -> Self {
        Self {
            open: ApiRouter::new(),
            customer: ApiRouter::new(),
        }
    }
}

impl Routes {
    /// Group every operation under a module's tag.
    #[must_use]
    pub fn tag(self, tag: &str) -> Self {
        Self {
            open: self.open.with_path_items(|item| item.tag(tag)),
            customer: self.customer.with_path_items(|item| item.tag(tag)),
        }
    }

    fn merge(self, other: Self) -> Self {
        Self {
            open: self.open.merge(other.open),
            customer: self.customer.merge(other.customer),
        }
    }
}

/// Every endpoint Argo serves.
pub fn routes() -> Routes {
    [
        account::routes(),
        auth::routes(),
        billing::routes(),
        webhooks::routes(),
    ]
    .into_iter()
    .fold(Routes::default(), Routes::merge)
}

/// Build the router from the environment, calling out through `http`. The
/// host installs telemetry first.
pub fn app(env: &Env, http: &Http) -> anyhow::Result<Router> {
    let database = database::connect(env)?;
    let workos = Workos::new(env, http);
    let polar = Polar::new(env, http)?;
    let flags = Flags::new(env, http);
    let hookdeck = Hookdeck::new(env);

    // Modules in dependency order, following docs/MODULES.md.
    let users = Users::new(database);
    let billing = Billing::new(polar);
    let auth = Auth::new(users.clone(), billing.clone(), workos);
    let account = Account::new(flags);
    let signals = Signals::new(
        telemetry::destinations(env)?,
        telemetry::deployment(env)?,
        env.sentry_dsn.as_deref(),
        http,
    )?;

    let app = App {
        users,
        auth,
        account,
        billing,
        signals,
        hookdeck,
    };

    // Customer routes answer privately, whether the handler or the
    // authentication middleware answers. Every matched route, refused or not,
    // names the request's trace and records its visitor, before
    // authentication records the customer.
    let Routes { open, customer } = routes();
    let authentication =
        axum::middleware::from_fn_with_state(app.clone(), middleware::authenticate);
    let private = SetResponseHeaderLayer::overriding(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    let api: Router<App> = open
        .merge(customer.route_layer(authentication).route_layer(private))
        .into();
    let api = api
        .merge(signals::router())
        .route_layer(axum::middleware::from_fn(telemetry::identify))
        .route_layer(axum::middleware::from_fn(telemetry::route));

    // Outermost first: give the request its own Sentry scope, hide
    // credentials from anything that records the request, give it an id,
    // trace it, and turn a panic or an overrun into a logged 5xx. Defects log
    // themselves, so the trace does not repeat them.
    let layers = ServiceBuilder::new()
        .layer(NewSentryLayer::<axum::extract::Request>::new_from_top())
        .layer(SetSensitiveRequestHeadersLayer::new([
            header::AUTHORIZATION,
            header::COOKIE,
        ]))
        .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(telemetry::span)
                .on_response(telemetry::record)
                .on_failure(()),
        )
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(SetSensitiveResponseHeadersLayer::new([header::SET_COOKIE]))
        .layer(CatchPanicLayer::custom(error::panic))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::SERVICE_UNAVAILABLE,
            TIMEOUT,
        ));

    Ok(api.with_state(app).layer(layers))
}
