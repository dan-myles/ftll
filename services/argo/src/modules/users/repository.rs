//! The database repository for `users`.
//!
//! Reads exclude soft-deleted users. Soft deletion keeps the id Polar knows
//! the customer by, and a returning sign-up with the same email restores that
//! row.
//!
//! Every query is checked at compile time against the schema the migrations
//! build plus any change `db/schema.sql` has not committed to one; the checked
//! metadata lives in `.sqlx/`, which `task db:prepare` refreshes. Queries name
//! their columns, because sqlx decodes a row by position and a table's column
//! order depends on the migrations that built it.

use anyhow::{Result, bail};
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use uuid::Uuid;

use crate::services::database::statement;
use crate::services::workos::User as WorkosUser;

/// A row of `users`.
#[derive(Debug, Clone)]
pub struct User {
    pub id: Uuid,
    pub workos_user_id: String,
    pub username: Option<String>,
    pub primary_email_address: String,
    pub primary_email_address_verified: bool,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub full_name: Option<String>,
    pub initials: String,
    pub profile_picture_url: Option<String>,
    pub locale: Option<String>,
    pub last_sign_in_at: Option<DateTime<Utc>>,
    pub deleted_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A user an upsert stored, and whether it created their row.
#[derive(Debug)]
pub struct Stored {
    pub user: User,
    /// No row had this WorkOS id or a deleted row's email before.
    pub created: bool,
}

#[derive(Clone)]
pub(super) struct Repository {
    pool: PgPool,
}

/// The identity fields a WorkOS profile writes.
struct Identity {
    email: String,
    email_verified: bool,
    first_name: Option<String>,
    last_name: Option<String>,
    full_name: Option<String>,
    initials: String,
    profile_picture_url: Option<String>,
    locale: Option<String>,
    last_sign_in_at: Option<DateTime<Utc>>,
}

impl Repository {
    pub(super) fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    #[tracing::instrument(name = "users.findByWorkosUserId", skip_all)]
    pub(super) async fn find_by_workos_user_id(
        &self,
        workos_user_id: &str,
    ) -> Result<Option<User>> {
        Ok(statement(
            "SELECT users",
            sqlx::query_as!(
                User,
                "SELECT id, workos_user_id, username, primary_email_address,
                    primary_email_address_verified, first_name, last_name, full_name,
                    initials, profile_picture_url, locale, last_sign_in_at, deleted_at,
                    created_at, updated_at
                 FROM users WHERE workos_user_id = $1 AND deleted_at IS NULL",
                workos_user_id,
            )
            .fetch_optional(&self.pool),
        )
        .await?)
    }

    /// Store a WorkOS identity, restoring a deleted user with the same verified
    /// email.
    ///
    /// The sign-in callback and webhook share this upsert. Emails are stored
    /// lowercased. An active row with the same email but another WorkOS id is a
    /// defect: WorkOS keeps emails unique, so it means a missed deletion that
    /// someone must resolve. A known WorkOS id updates its row. Otherwise the
    /// most recently deleted row with the same email is restored and re-pointed
    /// at the new WorkOS account, so the person keeps the id Polar knows them
    /// by; deleted rows never hold an email against anyone else.
    ///
    /// Only a verified email may restore: WorkOS reports a password sign-up
    /// before its owner proves the address, and restoring then would hand the
    /// deleted customer's id, Polar customer, and purchases to whoever typed
    /// it. Until then the upsert fails, so the delivery is retried; the
    /// `user.updated` that reports verification, or the sign-in callback that
    /// follows it, restores the row. Repeated snapshots are idempotent, but
    /// deliveries are unordered: the last write wins, except that
    /// `last_sign_in_at` only moves forward. A webhook's snapshot often lacks
    /// it, so the sign-in callback passes its own time as `signed_in`.
    ///
    /// A callback and webhook racing for a new user may both report it
    /// created; the insert itself still runs once.
    #[tracing::instrument(name = "users.upsert", skip_all)]
    pub(super) async fn upsert(
        &self,
        user: &WorkosUser,
        signed_in: Option<DateTime<Utc>>,
    ) -> Result<Stored> {
        let now = Utc::now();
        let mut identity = identity(user);
        identity.last_sign_in_at = identity.last_sign_in_at.max(signed_in);

        let owner = statement(
            "SELECT users",
            sqlx::query_scalar!(
                "SELECT id FROM users WHERE primary_email_address = $1 AND workos_user_id <> $2 AND deleted_at IS NULL",
                identity.email,
                user.id,
            )
            .fetch_optional(&self.pool),
        )
        .await?;
        if let Some(owner) = owner {
            bail!(
                "User {owner} is active under another WorkOS account; {} cannot take its email",
                user.id
            );
        }

        let current = statement(
            "SELECT users",
            sqlx::query_scalar!("SELECT id FROM users WHERE workos_user_id = $1", user.id)
                .fetch_optional(&self.pool),
        )
        .await?;
        let previous = match current {
            Some(_) => None,
            None => {
                statement(
                    "SELECT users",
                    sqlx::query_scalar!(
                        "SELECT id FROM users WHERE primary_email_address = $1 AND deleted_at IS NOT NULL ORDER BY deleted_at DESC LIMIT 1",
                        identity.email,
                    )
                    .fetch_optional(&self.pool),
                )
                .await?
            }
        };

        if let Some(previous) = previous {
            if !identity.email_verified {
                bail!(
                    "{} is unverified and matches deleted user {previous}; waiting for verification before restoring it",
                    user.id
                );
            }

            let restored = statement(
                "UPDATE users",
                sqlx::query_as!(
                    User,
                    "UPDATE users SET
                    primary_email_address = $1, primary_email_address_verified = $2,
                    first_name = $3, last_name = $4, full_name = $5, initials = $6,
                    profile_picture_url = $7, locale = $8, last_sign_in_at = GREATEST(last_sign_in_at, $9),
                    workos_user_id = $10, deleted_at = NULL, updated_at = $11
                 WHERE id = $12
                 RETURNING id, workos_user_id, username, primary_email_address,
                    primary_email_address_verified, first_name, last_name, full_name,
                    initials, profile_picture_url, locale, last_sign_in_at, deleted_at,
                    created_at, updated_at",
                    identity.email,
                    identity.email_verified,
                    identity.first_name,
                    identity.last_name,
                    identity.full_name,
                    identity.initials,
                    identity.profile_picture_url,
                    identity.locale,
                    identity.last_sign_in_at,
                    user.id,
                    now,
                    previous,
                )
                .fetch_one(&self.pool),
            )
            .await?;
            return Ok(Stored {
                user: restored,
                created: false,
            });
        }

        let stored = statement(
            "INSERT users",
            sqlx::query_as!(
            User,
            "INSERT INTO users (
                workos_user_id, primary_email_address, primary_email_address_verified,
                first_name, last_name, full_name, initials, profile_picture_url, locale, last_sign_in_at
             ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
             ON CONFLICT (workos_user_id) DO UPDATE SET
                primary_email_address = EXCLUDED.primary_email_address,
                primary_email_address_verified = EXCLUDED.primary_email_address_verified,
                first_name = EXCLUDED.first_name,
                last_name = EXCLUDED.last_name,
                full_name = EXCLUDED.full_name,
                initials = EXCLUDED.initials,
                profile_picture_url = EXCLUDED.profile_picture_url,
                locale = EXCLUDED.locale,
                last_sign_in_at = GREATEST(users.last_sign_in_at, EXCLUDED.last_sign_in_at),
                updated_at = $11
             RETURNING id, workos_user_id, username, primary_email_address,
                primary_email_address_verified, first_name, last_name, full_name,
                initials, profile_picture_url, locale, last_sign_in_at, deleted_at,
                created_at, updated_at",
            user.id,
            identity.email,
            identity.email_verified,
            identity.first_name,
            identity.last_name,
            identity.full_name,
            identity.initials,
            identity.profile_picture_url,
            identity.locale,
            identity.last_sign_in_at,
            now,
            )
            .fetch_one(&self.pool),
        )
        .await?;
        Ok(Stored {
            user: stored,
            created: current.is_none(),
        })
    }

    /// Soft-delete a user; a missing user is a no-op and repeats replace the timestamp.
    #[tracing::instrument(name = "users.delete", skip_all)]
    pub(super) async fn delete(&self, workos_user_id: &str) -> Result<()> {
        let now = Utc::now();
        statement(
            "UPDATE users",
            sqlx::query!(
                "UPDATE users SET deleted_at = $1, updated_at = $1 WHERE workos_user_id = $2",
                now,
                workos_user_id,
            )
            .execute(&self.pool),
        )
        .await?;
        Ok(())
    }
}

/// Normalize a WorkOS profile into the columns it writes.
fn identity(user: &WorkosUser) -> Identity {
    let full_name = user
        .name
        .clone()
        .filter(|name| !name.is_empty())
        .or_else(|| {
            let joined = [user.first_name.as_deref(), user.last_name.as_deref()]
                .into_iter()
                .flatten()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            (!joined.is_empty()).then_some(joined)
        });

    let initials: String = full_name
        .as_deref()
        .unwrap_or_default()
        .split_whitespace()
        .take(2)
        .filter_map(|part| part.chars().next())
        .collect::<String>()
        .to_uppercase();

    let email = user.email.to_lowercase();
    let fallback = email
        .chars()
        .next()
        .map(|first| first.to_uppercase().collect())
        .unwrap_or_default();

    Identity {
        email_verified: user.email_verified,
        first_name: user.first_name.clone(),
        last_name: user.last_name.clone(),
        initials: if initials.is_empty() {
            fallback
        } else {
            initials
        },
        full_name,
        profile_picture_url: user.profile_picture_url.clone(),
        locale: user.locale.clone(),
        last_sign_in_at: user
            .last_sign_in_at
            .as_deref()
            .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
            .map(|at| at.with_timezone(&Utc)),
        email,
    }
}
