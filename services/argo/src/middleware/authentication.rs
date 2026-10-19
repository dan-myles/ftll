//! Authentication for endpoints that need a signed-in customer.
//!
//! `authenticate` is the middleware that guards them. It refuses a request
//! with `Unauthenticated` or `RequestOriginInvalid` before any handler runs,
//! and otherwise stores the `Caller` for the handler to extract. Cookie
//! mutations must originate from the application itself; bearer requests are
//! explicit, so they skip the origin comparison. A session AuthKit refreshed
//! while resolving it goes back as a `Set-Cookie` on whichever response
//! answers, a refusal included.
//!
//! A handler that takes `Caller` is documented as requiring the session cookie
//! or a bearer token, and as answering both failures.

use aide::OperationInput;
use aide::generate::GenContext;
use aide::openapi::{
    ApiKeyLocation, Operation, Response, SecurityRequirement, SecurityScheme, StatusCode,
};
use aide::transform::TransformOpenApi;
use anyhow::anyhow;
use axum::extract::{FromRequestParts, Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response as HttpResponse};
use http::request::Parts;
use http::{Method, header};
use strum::VariantArray;

use crate::App;
use crate::error::{self, AuthFailure, Error};
use crate::modules::users::User;
use crate::shared::origin::origin;
use crate::shared::visitor::Visitor;

/// The OpenAPI security schemes a customer can authenticate with: the AuthKit
/// session cookie, or a WorkOS access token, which server-side rendering uses.
const SCHEMES: [&str; 2] = ["SessionCookie", "BearerAuth"];

/// The signed-in customer making a request, and the public origin it came
/// through.
#[derive(Debug, Clone)]
pub struct Caller {
    pub user: User,
    pub origin: String,
}

/// Refuse the request with its contract failure, or run it as its `Caller`.
pub async fn authenticate(State(app): State<App>, request: Request, next: Next) -> HttpResponse {
    let (mut parts, body) = request.into_parts();

    let origin = match permitted(&parts) {
        Ok(origin) => origin,
        Err(failure) => return Error::Failure(failure).into_response(),
    };
    let session = match app.auth.session(&parts, &origin).await {
        Ok(session) => session,
        Err(defect) => return error::defect(&defect),
    };

    // Answer as the customer, or refuse; either way the refreshed session
    // cookie reaches the browser.
    let mut response = match session.user {
        Some(user) => {
            tracing::Span::current().record("enduser.id", tracing::field::display(user.id));
            let pseudo = parts
                .extensions
                .get::<Visitor>()
                .map(|visitor| visitor.anonymous.clone());
            sentry::configure_scope(|scope| {
                scope.set_user(Some(sentry::User {
                    id: Some(user.id.to_string()),
                    ..sentry::User::default()
                }));
                if let Some(pseudo) = pseudo {
                    scope.set_tag("enduser.pseudo.id", pseudo);
                }
            });
            parts.extensions.insert(Caller { user, origin });
            next.run(Request::from_parts(parts, body)).await
        }
        None => Error::Failure(AuthFailure::Unauthenticated).into_response(),
    };
    if let Some(cookie) = session.cookie {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    response
}

/// The request's public origin, if the request may act on the session there.
fn permitted(parts: &Parts) -> Result<String, AuthFailure> {
    let address = origin(parts)?;

    let foreign = parts.method != Method::GET
        && !parts.headers.contains_key(header::AUTHORIZATION)
        && parts
            .headers
            .get(header::ORIGIN)
            .and_then(|value| value.to_str().ok())
            != Some(address.as_str());
    (!foreign)
        .then_some(address)
        .ok_or(AuthFailure::RequestOriginInvalid)
}

impl<S: Send + Sync> FromRequestParts<S> for Caller {
    type Rejection = HttpResponse;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        parts.extensions.get::<Self>().cloned().ok_or_else(|| {
            error::defect(&anyhow!(
                "{} {} ran without the authentication middleware",
                parts.method,
                parts.uri.path()
            ))
        })
    }
}

impl OperationInput for Caller {
    fn operation_input(_: &mut GenContext, operation: &mut Operation) {
        for scheme in SCHEMES {
            let requirement = SecurityRequirement::from_iter([(scheme.to_owned(), Vec::new())]);
            if !operation.security.contains(&requirement) {
                operation.security.push(requirement);
            }
        }
    }

    fn inferred_early_responses(
        ctx: &mut GenContext,
        _: &mut Operation,
    ) -> Vec<(Option<StatusCode>, Response)> {
        error::responses(ctx, AuthFailure::VARIANTS)
    }
}

/// Declare the security schemes `Caller` refers to.
pub fn schemes(api: TransformOpenApi<'_>) -> TransformOpenApi<'_> {
    let [session, bearer] = SCHEMES;
    api.security_scheme(
        session,
        SecurityScheme::ApiKey {
            location: ApiKeyLocation::Cookie,
            name: "wos-session".to_owned(),
            description: Some("The customer's AuthKit session cookie.".to_owned()),
            extensions: Default::default(),
        },
    )
    .security_scheme(
        bearer,
        SecurityScheme::Http {
            scheme: "bearer".to_owned(),
            bearer_format: None,
            description: Some("A WorkOS access token, for server-side rendering.".to_owned()),
            extensions: Default::default(),
        },
    )
}
