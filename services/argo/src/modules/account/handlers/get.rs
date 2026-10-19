use crate::modules::account;
use crate::modules::account::models::{Account, Features};
use crate::modules::users::User;

/// The customer, and the flags that gate what they can see.
#[tracing::instrument(name = "account.get", skip_all)]
pub(crate) async fn get(account: &account::Account, user: User) -> Account {
    let dashboard = account.flags.customer_dashboard(&user.id.to_string()).await;

    Account {
        id: user.id,
        email: user.primary_email_address,
        name: user.full_name,
        initials: user.initials,
        avatar_url: user.profile_picture_url,
        features: Features { dashboard },
    }
}
