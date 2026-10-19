//! The account's wire types.

use schemars::JsonSchema;
use serde::Serialize;
use uuid::Uuid;

/// The signed-in customer and the features they can see.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(transform = crate::openapi::present)]
pub struct Account {
    pub id: Uuid,
    pub email: String,
    pub name: Option<String>,
    pub initials: String,
    pub avatar_url: Option<String>,
    pub features: Features,
}

/// Which gated features the customer can see.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(inline)]
pub struct Features {
    pub dashboard: bool,
}
