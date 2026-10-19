//! Billing's wire types.

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A purchasable plan, ordered from lowest to highest.
///
/// A higher tier includes every lower one, so owning Pro means Starter is owned
/// too. Polar holds each tier's product and price.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Tier {
    Starter,
    Pro,
}

impl Tier {
    /// Every tier, lowest first.
    pub const ALL: [Self; 2] = [Self::Starter, Self::Pro];

    /// The tier as it appears on the wire.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Starter => "starter",
            Self::Pro => "pro",
        }
    }
}

/// A plan's current price, read from its Polar product.
///
/// `amount` is in the currency's minor unit, as Polar charges it: `39999` with
/// `currency` `"usd"` is $399.99.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Product {
    pub tier: Tier,
    pub amount: i32,
    pub currency: String,
}

/// Current one-time purchases and the access they grant. Receipts live in the portal.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(transform = crate::openapi::present)]
pub struct Billing {
    pub purchases: Vec<Purchase>,
    /// Every tier the purchases include, lower tiers too; checkout refuses these.
    pub owned: Vec<Tier>,
    pub access: Option<Access>,
}

/// A paid Polar order for a tier.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Purchase {
    pub tier: Tier,
    pub purchased_at: DateTime<Utc>,
}

/// Repository access from the highest purchase.
///
/// `repository` is `null` until Polar delivers the GitHub invitation, which
/// usually waits on the customer connecting a GitHub account in the portal.
/// Once set, the connected account has been invited to it.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(transform = crate::openapi::present)]
pub struct Access {
    pub tier: Tier,
    pub repository: Option<Repository>,
    pub purchased_at: DateTime<Utc>,
}

/// The GitHub repository Polar invited the customer to.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Repository {
    pub owner: String,
    pub name: String,
}

/// The plan to buy.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct CreateCheckoutSession {
    pub tier: Tier,
}

/// A hosted checkout to redirect to. Creating one does not mean payment succeeded.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct CheckoutSession {
    pub url: String,
}

/// A hosted portal for receipts, payment details, and the GitHub connection to redirect to.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct BillingPortalSession {
    pub url: String,
}
