//! Reading a customer's billing from Polar.

use super::Billing;
use super::BillingFailure;
use super::models::{self, Access, Purchase, Repository, Tier};
use crate::services::polar;

/// Read the customer's billing from Polar; changes nothing.
///
/// Polar is the only record. Paid orders are the purchases, and a granted
/// `github_repository` benefit is the invitation Polar delivered to the
/// customer's connected GitHub account, naming its repository. A customer
/// Polar has not created yet reads as having no purchases.
///
/// `id` is the local user id, which is the Polar external customer id.
#[tracing::instrument(name = "billing.state", skip_all)]
pub(super) async fn state(billing: &Billing, id: &str) -> Result<models::Billing, BillingFailure> {
    read(billing, id).await.map_err(|error| {
        tracing::error!(error = %error, "Polar read failed");
        BillingFailure::BillingUnavailable
    })
}

async fn read(billing: &Billing, id: &str) -> Result<models::Billing, polar::Error> {
    let polar = &billing.polar;

    let customer = match polar.customer_state_by_external_id(id).await {
        Ok(state) => Some(state),
        Err(polar::Error::NotFound) => None,
        Err(error) => return Err(error),
    };
    let orders = polar.paid_orders(id).await?;

    let purchases: Vec<Purchase> = orders
        .iter()
        .filter_map(|order| {
            let tier = Tier::ALL
                .into_iter()
                .find(|tier| order.product_id.as_deref() == Some(billing.product_id(*tier)))?;
            Some(Purchase {
                tier,
                purchased_at: order.created_at,
            })
        })
        .collect();

    // Tiers are ordered lowest first, so the highest purchase includes every tier below it.
    let rank = |tier: Tier| {
        Tier::ALL
            .iter()
            .position(|candidate| *candidate == tier)
            .unwrap_or(0)
    };
    let highest = purchases.iter().map(|purchase| rank(purchase.tier)).max();
    let purchase = highest.and_then(|highest| {
        purchases
            .iter()
            .find(|purchase| rank(purchase.tier) == highest)
    });

    let repository = customer
        .and_then(|state| {
            state
                .granted_benefits
                .into_iter()
                .find(|benefit| benefit.benefit_type == "github_repository")
        })
        .and_then(|benefit| {
            let owner = benefit.properties["repository_owner"]
                .as_str()
                .filter(|owner| !owner.is_empty())?;
            let name = benefit.properties["repository_name"]
                .as_str()
                .filter(|name| !name.is_empty())?;
            Some(Repository {
                owner: owner.to_owned(),
                name: name.to_owned(),
            })
        });

    let owned = highest
        .map(|highest| Tier::ALL[..=highest].to_vec())
        .unwrap_or_default();
    let access = purchase.map(|purchase| Access {
        tier: purchase.tier,
        repository,
        purchased_at: purchase.purchased_at,
    });

    Ok(models::Billing {
        purchases,
        owned,
        access,
    })
}
