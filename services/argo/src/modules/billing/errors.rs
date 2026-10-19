//! Billing's contract failures.

use strum::{IntoStaticStr, VariantArray};

use crate::error::Failure;

/// What a billing endpoint can fail with, besides a defect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, IntoStaticStr, VariantArray)]
#[strum(serialize_all = "snake_case")]
pub enum BillingFailure {
    /// Polar could not answer for the plans' prices; retrying is safe.
    #[error("Plans could not be loaded. Please try again.")]
    ProductsUnavailable,
    /// Polar could not answer for the customer's billing; retrying is safe.
    #[error("Billing could not be loaded. Please try again.")]
    BillingUnavailable,
    /// The customer already owns the plan they tried to buy.
    #[error("You already own this plan.")]
    PlanAlreadyOwned,
    /// Polar could not open a checkout; retrying is safe.
    #[error("Checkout could not be opened. Please try again.")]
    CheckoutUnavailable,
    /// Polar could not open the billing portal; retrying is safe.
    #[error("The billing portal could not be opened. Please try again.")]
    PortalUnavailable,
}

impl Failure for BillingFailure {
    fn status(self) -> http::StatusCode {
        match self {
            Self::PlanAlreadyOwned => http::StatusCode::CONFLICT,
            Self::ProductsUnavailable
            | Self::BillingUnavailable
            | Self::CheckoutUnavailable
            | Self::PortalUnavailable => http::StatusCode::SERVICE_UNAVAILABLE,
        }
    }
}
