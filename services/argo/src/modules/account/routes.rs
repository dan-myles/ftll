//! The account endpoints.

use aide::axum::ApiRouter;
use aide::axum::routing::get_with;
use axum::Json;
use axum::extract::State;

use crate::middleware::Caller;
use crate::modules::account::models::Account;
use crate::{App, Routes};

pub fn routes() -> Routes {
    Routes {
        customer: ApiRouter::new().api_route(
            "/api/v1/account",
            get_with(get, |op| {
                op.id("accountGet")
                    .summary("The signed-in customer and their features")
            }),
        ),
        ..Routes::default()
    }
    .tag("account")
}

async fn get(State(app): State<App>, caller: Caller) -> Json<Account> {
    Json(app.account.get(caller.user).await)
}
