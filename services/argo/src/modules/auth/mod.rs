//! Auth: sign-in, callback, sign-out, and the current customer. Owns no table.
//!
//! Depends on Users, which persists the identity a sign-in proves, and on
//! Billing, which gives a user new to this stage their Polar customer.

mod handlers;
mod redirect;
mod routes;
mod session;

use anyhow::Result;
use chrono::{DateTime, Utc};
use http::HeaderValue;
use http::request::Parts;

use crate::modules::billing::{Billing, Customer};
use crate::modules::users::{User, Users};
use crate::services::workos::{User as WorkosUser, Workos};

pub use redirect::Redirect;
pub use routes::routes;

/// Who a request comes from, and the refreshed session cookie to send back
/// with whatever answers it.
pub struct Session {
    pub user: Option<User>,
    pub cookie: Option<HeaderValue>,
}

/// Sessions and the customer behind them.
#[derive(Clone)]
pub struct Auth {
    users: Users,
    billing: Billing,
    workos: Workos,
}

impl Auth {
    pub fn new(users: Users, billing: Billing, workos: Workos) -> Self {
        Self {
            users,
            billing,
            workos,
        }
    }

    /// The signed-in customer behind a request from `origin`, for browser
    /// cookies and bearer tokens alike.
    ///
    /// A browser session only reads: its row is written at sign-in and by
    /// WorkOS webhooks. A native app signs in with WorkOS directly, never
    /// through Argo's callback, so a bearer token whose user is new to this
    /// stage stores them on first use, as the callback would. Resolving a
    /// browser session may refresh it, and the caller must send
    /// `Session::cookie` back.
    pub async fn session(&self, parts: &Parts, origin: &str) -> Result<Session> {
        session::session(self, parts, origin).await
    }

    /// Start AuthKit sign-in from `origin`.
    pub fn sign_in(&self, origin: &str) -> Result<Redirect> {
        handlers::sign_in::sign_in(self, origin)
    }

    /// Exchange the WorkOS code and persist the local identity, creating the
    /// Polar customer of a user new to this stage.
    pub async fn callback(
        &self,
        parts: &Parts,
        origin: &str,
        code: Option<String>,
        state: Option<String>,
    ) -> Result<Redirect> {
        handlers::callback::callback(self, parts, origin, code, state).await
    }

    /// Store a WorkOS identity a sign-in or a bearer token just proved, and
    /// give a user new to this stage their Polar customer.
    ///
    /// The WorkOS webhook stores the same user and creates the same customer,
    /// but it may arrive later, or never reach this stage; whichever runs
    /// second finds it done. Polar failing only logs: billing reads as no
    /// purchases, and checkout creates the customer.
    async fn store(&self, user: &WorkosUser, signed_in: Option<DateTime<Utc>>) -> Result<User> {
        let stored = self.users.upsert(user, signed_in).await?;
        let user = stored.user;
        if stored.created {
            let id = user.id.to_string();
            let customer = Customer {
                id: &id,
                email: &user.primary_email_address,
                name: user.full_name.as_deref(),
            };
            if let Err(error) = self.billing.create_customer(&customer).await {
                tracing::error!(
                    error = format!("{error:#}"),
                    "Polar customer creation failed for a new user"
                );
            }
        }
        Ok(user)
    }

    /// Clear the local cookie and end the WorkOS session.
    pub async fn sign_out(&self, parts: &Parts, origin: &str) -> Result<Redirect> {
        handlers::sign_out::sign_out(self, parts, origin).await
    }
}
