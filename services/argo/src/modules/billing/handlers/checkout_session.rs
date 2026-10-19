use crate::error::Error;
use crate::modules::billing::models::{CheckoutSession, Tier};
use crate::modules::billing::{Billing, BillingFailure, Customer, state};
use crate::modules::users::User;
use crate::services::polar;

/// Open a hosted checkout for a tier the customer does not already own.
///
/// The user's Polar customer owns the order, and Polar locks its email. Sign-in
/// and the WorkOS webhook create it, and a customer neither managed to create
/// is created here. One that still cannot be had is logged and answered as
/// unavailable.
#[tracing::instrument(name = "billing.checkoutSession", skip_all)]
pub(crate) async fn checkout_session(
    billing: &Billing,
    user: &User,
    origin: &str,
    tier: Tier,
) -> Result<CheckoutSession, Error<BillingFailure>> {
    let id = user.id.to_string();

    let current = state::state(billing, &id).await?;
    if current.owned.contains(&tier) {
        return Err(BillingFailure::PlanAlreadyOwned.into());
    }

    let polar = &billing.polar;
    let success_url = format!("{origin}/checkout?tier={}", tier.as_str());
    let checkout = async {
        let customer = match polar.customer_by_external_id(&id).await {
            Err(polar::Error::NotFound) => {
                let customer = Customer {
                    id: &id,
                    email: &user.primary_email_address,
                    name: user.full_name.as_deref(),
                };
                billing.create_customer(&customer).await?;
                polar.customer_by_external_id(&id).await?
            }
            found => found?,
        };
        polar
            .create_checkout(billing.product_id(tier), &customer.id, &success_url)
            .await
    };
    let url = checkout.await.map_err(|error| {
        tracing::error!(error = %error, "Polar checkout failed");
        BillingFailure::CheckoutUnavailable
    })?;

    Ok(CheckoutSession { url })
}
