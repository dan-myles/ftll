//! The browser-facing origin for redirects and the cookie request policy.
//!
//! The Router, in the cloud and emulated under `alchemy dev`, overwrites the
//! forwarded host and scheme. These headers describe routing, not caller
//! identity. Direct Function URL calls stay supported; browser cookie flows
//! use the frontend proxy and host-only cookies.

use aide::OperationInput;
use aide::generate::GenContext;
use aide::openapi::{Operation, Response, StatusCode};
use axum::extract::FromRequestParts;
use http::request::Parts;
use url::Url;

use crate::error::{self, AuthFailure, Error};

/// The browser-facing origin of a request, such as `https://example.com`.
///
/// Extracting it refuses a request whose forwarded host cannot be trusted with
/// `AuthFailure::RequestOriginInvalid`.
pub struct Origin(pub String);

impl<S: Send + Sync> FromRequestParts<S> for Origin {
    type Rejection = Error<AuthFailure>;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(Self(origin(parts)?))
    }
}

impl OperationInput for Origin {
    fn inferred_early_responses(
        ctx: &mut GenContext,
        _: &mut Operation,
    ) -> Vec<(Option<StatusCode>, Response)> {
        error::responses(ctx, &[AuthFailure::RequestOriginInvalid])
    }
}

/// `https://example.com`, or `RequestOriginInvalid` when the forwarded host
/// cannot be trusted.
pub fn origin(parts: &Parts) -> Result<String, AuthFailure> {
    let header = |name: &str| {
        parts
            .headers
            .get(name)
            .and_then(|value| value.to_str().ok())
    };
    let forwarded = header("x-forwarded-host");
    let scheme = header("x-forwarded-proto");
    let host = forwarded
        .or_else(|| header("host"))
        .or_else(|| parts.uri.host());
    let protocol = scheme.or_else(|| parts.uri.scheme_str()).unwrap_or("http");

    let Some(host) = host else {
        return Err(AuthFailure::RequestOriginInvalid);
    };
    let unsafe_host = host
        .chars()
        .any(|character| character.is_whitespace() || ",/\\?#@".contains(character));
    if unsafe_host
        || (forwarded.is_some() && scheme.is_none())
        || (protocol != "http" && protocol != "https")
    {
        return Err(AuthFailure::RequestOriginInvalid);
    }

    let address = Url::parse(&format!("{protocol}://{host}"))
        .map_err(|_| AuthFailure::RequestOriginInvalid)?;
    if address.host_str().is_none_or(str::is_empty) {
        return Err(AuthFailure::RequestOriginInvalid);
    }
    Ok(address.origin().ascii_serialization())
}
