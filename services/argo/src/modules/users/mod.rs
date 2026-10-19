//! Users: local identities and their deletion state. Owns the `users` table.
//!
//! Reads exclude deleted accounts. Entitlements are not stored here: Polar
//! answers them, keyed by the local user id. Users has no HTTP routes.

mod repository;

use chrono::{DateTime, Utc};
use sqlx::PgPool;

use crate::services::workos::User as WorkosUser;

pub use repository::{Stored, User};

/// Local identities, backed by the `users` table.
#[derive(Clone)]
pub struct Users {
    repository: repository::Repository,
}

impl Users {
    pub fn new(pool: PgPool) -> Self {
        Self {
            repository: repository::Repository::new(pool),
        }
    }

    /// The active user with this WorkOS identity, if any.
    pub async fn find_by_workos_user_id(
        &self,
        workos_user_id: &str,
    ) -> anyhow::Result<Option<User>> {
        self.repository.find_by_workos_user_id(workos_user_id).await
    }

    /// Store a WorkOS identity, restoring a deleted user with the same verified
    /// email, and report whether it created the user. `signed_in` is when the
    /// user just signed in, if they did; the snapshot WorkOS returns at sign-in
    /// does not carry it yet.
    pub async fn upsert(
        &self,
        user: &WorkosUser,
        signed_in: Option<DateTime<Utc>>,
    ) -> anyhow::Result<Stored> {
        self.repository.upsert(user, signed_in).await
    }

    /// Soft-delete a user, keeping the id Polar knows them by.
    pub async fn delete(&self, workos_user_id: &str) -> anyhow::Result<()> {
        self.repository.delete(workos_user_id).await
    }
}
