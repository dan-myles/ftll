//! The billing endpoints: the plans on sale, the customer's billing, and the
//! two hosted sessions it opens.

use aide::axum::ApiRouter;
use aide::axum::routing::{get_with, post_with};
use axum::Json;
use axum::extract::State;

use crate::error::Error;
use crate::middleware::Caller;
use crate::modules::billing::BillingFailure;
use crate::modules::billing::models::{
    Billing, BillingPortalSession, CheckoutSession, CreateCheckoutSession, Product,
};
use crate::shared::list::List;
use crate::{App, Routes};

pub fn routes() -> Routes {
    Routes {
        open: ApiRouter::new().api_route(
            "/api/v1/products",
            get_with(products_list, |op| {
                op.id("productsList")
                    .summary("Each plan's current price from Polar")
            }),
        ),
        customer: ApiRouter::new()
            .api_route(
                "/api/v1/billing",
                get_with(billing_get, |op| {
                    op.id("billingGet")
                        .summary("The customer's purchases and repository access, read from Polar")
                }),
            )
            .api_route(
                "/api/v1/checkout/sessions",
                post_with(checkout_sessions_create, |op| {
                    op.id("checkoutSessionsCreate")
                        .summary("Open a hosted checkout for a tier the customer does not already own")
                }),
            )
            .api_route(
                "/api/v1/billing_portal/sessions",
                post_with(billing_portal_sessions_create, |op| {
                    op.id("billingPortalSessionsCreate")
                        .summary("Open the hosted portal: receipts, payment details, and the GitHub connection")
                }),
            ),
    }
    .tag("billing")
}

async fn products_list(
    State(app): State<App>,
) -> Result<Json<List<Product>>, Error<BillingFailure>> {
    app.billing.products().await.map(Json)
}

async fn billing_get(
    State(app): State<App>,
    caller: Caller,
) -> Result<Json<Billing>, Error<BillingFailure>> {
    app.billing.get(&caller.user).await.map(Json)
}

async fn checkout_sessions_create(
    State(app): State<App>,
    caller: Caller,
    Json(body): Json<CreateCheckoutSession>,
) -> Result<Json<CheckoutSession>, Error<BillingFailure>> {
    app.billing
        .checkout_session(&caller.user, &caller.origin, body.tier)
        .await
        .map(Json)
}

async fn billing_portal_sessions_create(
    State(app): State<App>,
    caller: Caller,
) -> Result<Json<BillingPortalSession>, Error<BillingFailure>> {
    app.billing
        .portal_session(&caller.user, &caller.origin)
        .await
        .map(Json)
}
