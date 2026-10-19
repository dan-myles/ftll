//! Account: the signed-in customer and the features they can see. Owns no table.
//!
//! Serves only signed-in customers, whom the authentication middleware
//! resolves before its routes run.

mod handlers;
pub mod models;
mod routes;

use crate::modules::users::User;
use crate::services::flags::Flags;

pub use routes::routes;

/// The signed-in customer, as the application shows them.
#[derive(Clone)]
pub struct Account {
    flags: Flags,
}

impl Account {
    pub fn new(flags: Flags) -> Self {
        Self { flags }
    }

    /// The customer and the flags that gate what they can see.
    pub async fn get(&self, user: User) -> models::Account {
        handlers::get::get(self, user).await
    }
}
