//! Billing: Polar customers, products, checkout, the portal, purchases, and
//! access. Owns no table: Polar is the record, keyed by the local user id.
//!
//! Every user becomes a Polar customer when WorkOS reports the sign-up or
//! when they first sign in to this stage, whichever comes first. Checkout
//! creates one that both missed.

mod customer;
mod errors;
mod handlers;
pub mod models;
mod routes;
mod state;

use crate::error::Error;
use crate::modules::users::User;
use crate::services::polar::Polar;
use crate::shared::list::List;

pub use customer::Customer;
pub use errors::BillingFailure;
pub use routes::routes;

use models::{BillingPortalSession, CheckoutSession, Product, Tier};

/// Polar, as the application's billing.
#[derive(Clone)]
pub struct Billing {
    polar: Polar,
}

impl Billing {
    pub fn new(polar: Polar) -> Self {
        Self { polar }
    }

    /// Each tier's current price from Polar.
    pub async fn products(&self) -> Result<List<Product>, Error<BillingFailure>> {
        handlers::products::products(self).await
    }

    /// Purchases and repository access for a customer, read from Polar.
    pub async fn get(&self, user: &User) -> Result<models::Billing, Error<BillingFailure>> {
        handlers::get::get(self, user).await
    }

    /// A hosted checkout for a tier the customer does not own, returning to
    /// `origin` once paid.
    pub async fn checkout_session(
        &self,
        user: &User,
        origin: &str,
        tier: Tier,
    ) -> Result<CheckoutSession, Error<BillingFailure>> {
        handlers::checkout_session::checkout_session(self, user, origin, tier).await
    }

    /// The customer portal for the signed-in customer, returning to `origin`.
    pub async fn portal_session(
        &self,
        user: &User,
        origin: &str,
    ) -> Result<BillingPortalSession, Error<BillingFailure>> {
        handlers::portal_session::portal_session(self, user, origin).await
    }

    /// Create the Polar customer for a new user; safe to repeat.
    pub async fn create_customer(&self, customer: &Customer<'_>) -> anyhow::Result<()> {
        customer::create(self, customer).await
    }

    /// Copy a user's email and name to their Polar customer.
    pub async fn update_customer(&self, customer: &Customer<'_>) -> anyhow::Result<()> {
        customer::update(self, customer).await
    }

    /// This environment's Polar product for `tier`.
    fn product_id(&self, tier: Tier) -> &str {
        match tier {
            Tier::Starter => self.polar.starter_product(),
            Tier::Pro => self.polar.pro_product(),
        }
    }
}
