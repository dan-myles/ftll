use anyhow::Context;
use serde::Deserialize;
use serde_json::Value;

use super::{Accepted, WebhookFailure};
use crate::App;
use crate::error::Error;
use crate::modules::billing::Customer;
use crate::services::workos::User;

/// A WorkOS delivery: the event's name and its object.
#[derive(Debug, Deserialize)]
struct Event {
    event: String,
    data: Value,
}

/// Apply a verified WorkOS user delivery.
///
/// Hookdeck relays every delivery of the account's WorkOS environment to
/// every stage, and they may be repeated or arrive out of order. Creates and
/// updates upsert the local user, restoring a deleted one with the same email
/// once it is verified; a create then makes the user's Polar customer and an
/// update copies the email and name to it. Deletes soft-delete the local user
/// so Polar's external customer id stays valid; the Polar customer is kept. A
/// failure answers 500 so Hookdeck delivers the event again, and every step is
/// safe to repeat. These writes do not check event age, so an older update can
/// overwrite newer identity fields. The sign-in callback also upserts the user
/// to repair missed identity updates, and creates the Polar customer of a user
/// it created, so a laptop that was offline for a delivery still gets one.
#[tracing::instrument(name = "webhooks.workos", skip_all)]
pub(super) async fn workos(app: &App, payload: &[u8]) -> Result<Accepted, Error<WebhookFailure>> {
    let event: Event =
        serde_json::from_slice(payload).context("verified delivery is not a WorkOS event")?;

    match event.event.as_str() {
        "user.created" => {
            // Every user is a Polar customer keyed by our id; sign-in may have made it.
            let profile: User =
                serde_json::from_value(event.data).context("user.created carries no user")?;
            let user = app.users.upsert(&profile, None).await?.user;
            let id = user.id.to_string();
            let customer = Customer {
                id: &id,
                email: &user.primary_email_address,
                name: user.full_name.as_deref(),
            };
            app.billing.create_customer(&customer).await?;
        }
        "user.updated" => {
            // Keep the Polar customer's email and name in step with WorkOS.
            let profile: User =
                serde_json::from_value(event.data).context("user.updated carries no user")?;
            let user = app.users.upsert(&profile, None).await?.user;
            let id = user.id.to_string();
            let customer = Customer {
                id: &id,
                email: &user.primary_email_address,
                name: user.full_name.as_deref(),
            };
            app.billing.update_customer(&customer).await?;
        }
        "user.deleted" => {
            // Soft delete preserves the id Polar references; the customer stays.
            let id = event.data["id"]
                .as_str()
                .context("user.deleted carries no user id")?;
            app.users.delete(id).await?;
        }
        // Acknowledge unrelated events without processing them.
        _ => {}
    }

    Ok(Accepted { ok: true })
}
