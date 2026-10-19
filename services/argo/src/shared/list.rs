//! The envelope every list endpoint returns.

use schemars::JsonSchema;
use serde::Serialize;

/// A page of a collection.
///
/// `has_more` exists from the start so a collection can gain cursor pagination
/// without changing its shape.
#[derive(Debug, Clone, Serialize, JsonSchema)]
#[schemars(rename = "{T}List")]
pub struct List<T> {
    pub data: Vec<T>,
    pub has_more: bool,
}
