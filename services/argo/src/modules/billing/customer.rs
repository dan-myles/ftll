//! Keeping each user's Polar customer in step with their identity.

use anyhow::{Result, bail};

use super::Billing;
use crate::services::polar::{self, Contact};

/// The local user a Polar customer mirrors; `id` becomes Polar's external id.
pub struct Customer<'a> {
    pub id: &'a str,
    pub email: &'a str,
    pub name: Option<&'a str>,
}

/// Create the Polar customer for a new user, keyed by the local user id.
///
/// Runs on WorkOS `user.created`, which WorkOS may deliver more than once, on
/// a sign-in that created the user, and at checkout when neither did, so an
/// existing customer with this external id means the work is done. A Polar
/// customer with the same email and no external id, created outside this flow,
/// is linked by setting ours; Polar allows that once, and a concurrent
/// delivery may already have created ours. The same email under another
/// external id is logged and left alone: it may hold someone's purchases, and a
/// retry cannot fix it. Any other rejection, such as an undeliverable address,
/// is a defect carrying Polar's reason, and any other failure fails too; from
/// the webhook, both answer 500, so WorkOS delivers the event again.
#[tracing::instrument(name = "billing.createCustomer", skip_all)]
pub(super) async fn create(billing: &Billing, customer: &Customer<'_>) -> Result<()> {
    let polar = &billing.polar;
    let contact = Contact {
        email: customer.email,
        name: customer.name,
    };

    let rejected = match polar.create_customer(customer.id, &contact).await {
        Ok(()) => return Ok(()),
        Err(polar::Error::Rejected(rejections)) => rejections,
        Err(error) => return Err(error.into()),
    };
    let rejects = |field: &str| {
        rejected
            .iter()
            .any(|rejection| rejection.field.as_deref() == Some(field))
    };
    if rejected.is_empty() || rejects("external_id") {
        return Ok(());
    }

    let existing = if rejects("email") {
        polar.customer_by_email(customer.email).await?
    } else {
        None
    };
    let Some(existing) = existing else {
        bail!(
            "Polar rejected customer {}: {}",
            customer.id,
            polar::reasons(&rejected)
        );
    };

    match existing.external_id.as_deref() {
        Some(id) if id == customer.id => Ok(()),
        None => Ok(polar.set_external_id(&existing.id, customer.id).await?),
        Some(_) => {
            tracing::error!(
                user = customer.id,
                customer = existing.id,
                "Polar customer email belongs to another user"
            );
            Ok(())
        }
    }
}

/// Copy a user's email and name to their Polar customer.
///
/// Runs on WorkOS `user.updated`. Creation belongs to `create` alone, so a
/// missing customer is logged rather than created. A rejected email, whether
/// another customer has it or it is undeliverable, is logged with Polar's
/// reason and left as it was, because a retry cannot fix it. Any other
/// failure fails so WorkOS delivers the event again.
#[tracing::instrument(name = "billing.updateCustomer", skip_all)]
pub(super) async fn update(billing: &Billing, customer: &Customer<'_>) -> Result<()> {
    let contact = Contact {
        email: customer.email,
        name: customer.name,
    };

    match billing
        .polar
        .update_customer_by_external_id(customer.id, &contact)
        .await
    {
        Ok(()) => Ok(()),
        Err(polar::Error::NotFound) => {
            tracing::error!(user = customer.id, "Polar customer missing for user");
            Ok(())
        }
        Err(polar::Error::Rejected(rejections))
            if rejections
                .iter()
                .any(|rejection| rejection.field.as_deref() == Some("email")) =>
        {
            tracing::error!(
                user = customer.id,
                reasons = polar::reasons(&rejections),
                "Polar rejected the customer's new email"
            );
            Ok(())
        }
        Err(error) => Err(error.into()),
    }
}
