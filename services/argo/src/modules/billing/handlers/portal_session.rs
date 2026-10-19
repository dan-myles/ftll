use crate::error::Error;
use crate::modules::billing::models::BillingPortalSession;
use crate::modules::billing::{Billing, BillingFailure};
use crate::modules::users::User;

/// Open the hosted portal for the signed-in customer: receipts, payment
/// details, and the GitHub connection.
#[tracing::instrument(name = "billing.portalSession", skip_all)]
pub(crate) async fn portal_session(
    billing: &Billing,
    user: &User,
    origin: &str,
) -> Result<BillingPortalSession, Error<BillingFailure>> {
    let url = billing
        .polar
        .create_portal_session(&user.id.to_string(), &format!("{origin}/dashboard"))
        .await
        .map_err(|error| {
            tracing::error!(error = %error, "Polar portal failed");
            BillingFailure::PortalUnavailable
        })?;

    Ok(BillingPortalSession { url })
}
