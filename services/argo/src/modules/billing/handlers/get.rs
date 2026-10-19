use crate::error::Error;
use crate::modules::billing::{Billing, BillingFailure, models, state};
use crate::modules::users::User;

/// Return billing for the signed-in customer.
#[tracing::instrument(name = "billing.get", skip_all)]
pub(crate) async fn get(
    billing: &Billing,
    user: &User,
) -> Result<models::Billing, Error<BillingFailure>> {
    Ok(state::state(billing, &user.id.to_string()).await?)
}
