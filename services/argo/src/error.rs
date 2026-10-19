//! What an endpoint answers when it does not succeed.
//!
//! A contract failure is something a client can act on. Each module declares
//! its failures as one enum: `thiserror` makes each variant's text its
//! customer-facing message, strum's `IntoStaticStr` makes its `snake_case`
//! name its code, `VariantArray` lets the OpenAPI document list every variant,
//! and `Failure::status` fixes each one's HTTP status. A failure answers
//! `{ error: { code, message } }`, so nothing else writes error copy.
//!
//! Anything else is a defect: an `anyhow::Error`, logged with its whole chain
//! and answered with an empty 500 whose details never reach the client.

use std::fmt;

use aide::OperationOutput;
use aide::generate::GenContext;
use aide::openapi::{MediaType, Operation, Response, SchemaObject, StatusCode};
use axum::Json;
use axum::response::{IntoResponse, Response as HttpResponse};
use schemars::{Schema, json_schema};
use serde_json::json;
use strum::{IntoStaticStr, VariantArray};

/// A module's contract failures, one variant each.
pub trait Failure:
    Copy + fmt::Debug + fmt::Display + Into<&'static str> + VariantArray + 'static
{
    /// The HTTP status this failure answers with.
    fn status(self) -> http::StatusCode;
}

/// An endpoint's error: one of its module's failures, or a defect.
///
/// Only `anyhow::Error` converts into a defect with `?`, so a library error
/// takes `.context("…")` first and its log says what Argo was doing.
#[derive(Debug)]
pub enum Error<F> {
    Failure(F),
    Defect(anyhow::Error),
}

impl<F: Failure> From<F> for Error<F> {
    fn from(failure: F) -> Self {
        Self::Failure(failure)
    }
}

impl<F> From<anyhow::Error> for Error<F> {
    fn from(error: anyhow::Error) -> Self {
        Self::Defect(error)
    }
}

impl<F: Failure> IntoResponse for Error<F> {
    fn into_response(self) -> HttpResponse {
        match self {
            Self::Failure(failure) => {
                let code: &'static str = failure.into();
                let body = json!({ "error": { "code": code, "message": failure.to_string() } });
                (failure.status(), Json(body)).into_response()
            }
            Self::Defect(error) => defect(&error),
        }
    }
}

impl<F: Failure> OperationOutput for Error<F> {
    type Inner = ();

    fn inferred_responses(
        ctx: &mut GenContext,
        _: &mut Operation,
    ) -> Vec<(Option<StatusCode>, Response)> {
        responses(ctx, F::VARIANTS)
    }
}

/// The error of an endpoint that declares no failures.
#[derive(Debug)]
pub struct Defect(anyhow::Error);

impl From<anyhow::Error> for Defect {
    fn from(error: anyhow::Error) -> Self {
        Self(error)
    }
}

impl IntoResponse for Defect {
    fn into_response(self) -> HttpResponse {
        defect(&self.0)
    }
}

impl OperationOutput for Defect {
    type Inner = ();
}

/// Log a defect once and answer with an empty 500.
pub fn defect(error: &anyhow::Error) -> HttpResponse {
    tracing::error!(error = format!("{error:#}"), "Unhandled request failure");
    http::StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

/// Answer a handler that panicked as the defect it is, keeping the panic's
/// message for the log.
#[expect(
    clippy::needless_pass_by_value,
    reason = "CatchPanicLayer hands the handler an owned payload"
)]
pub fn panic(payload: Box<dyn std::any::Any + Send>) -> HttpResponse {
    let message = payload
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a non-string panic payload".to_owned());
    defect(&anyhow::anyhow!("handler panicked: {message}"))
}

/*
 * OpenAPI documentation. Each failure becomes a named schema, such as
 * `PlanAlreadyOwned`, whose code and message are constants, so generated
 * clients type them as literals. An operation gets one response per status;
 * failures sharing a status answer any of their schemas.
 */

/// Document `failures` as an operation's responses.
pub fn responses<F: Failure>(
    ctx: &mut GenContext,
    failures: &[F],
) -> Vec<(Option<StatusCode>, Response)> {
    let mut groups: Vec<(u16, Vec<F>)> = Vec::new();
    for &failure in failures {
        let status = failure.status().as_u16();
        match groups.iter_mut().find(|(existing, _)| *existing == status) {
            Some((_, group)) => group.push(failure),
            None => groups.push((status, vec![failure])),
        }
    }

    groups
        .into_iter()
        .map(|(status, group)| (Some(StatusCode::Code(status)), response(ctx, &group)))
        .collect()
}

/// One status's response: the schema of each failure that answers with it.
fn response<F: Failure>(ctx: &mut GenContext, group: &[F]) -> Response {
    let mut schemas: Vec<Schema> = group.iter().map(|&failure| define(ctx, failure)).collect();
    let schema = match schemas.len() {
        1 => schemas.remove(0),
        _ => json_schema!({ "anyOf": schemas }),
    };
    let description = group
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" / ");

    let body = MediaType {
        schema: Some(SchemaObject {
            json_schema: schema,
            example: None,
            external_docs: None,
        }),
        ..MediaType::default()
    };
    Response {
        description,
        content: [("application/json".to_owned(), body)]
            .into_iter()
            .collect(),
        ..Response::default()
    }
}

/// Register `failure`'s body as a named schema and refer to it.
fn define<F: Failure>(ctx: &mut GenContext, failure: F) -> Schema {
    let name = format!("{failure:?}");
    let code: &'static str = failure.into();
    let body = json_schema!({
        "type": "object",
        "required": ["error"],
        "properties": {
            "error": {
                "type": "object",
                "required": ["code", "message"],
                "properties": {
                    "code": { "type": "string", "const": code },
                    "message": { "type": "string", "const": failure.to_string() },
                },
            },
        },
    });
    ctx.schema
        .definitions_mut()
        .insert(name.clone(), body.to_value());

    let path = ctx
        .schema
        .settings()
        .definitions_path
        .trim_start_matches('#')
        .trim_end_matches('/');
    json_schema!({ "$ref": format!("#{path}/{name}") })
}

/// Why authentication refused a request, before any handler ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, IntoStaticStr, VariantArray)]
#[strum(serialize_all = "snake_case")]
pub enum AuthFailure {
    /// No session accompanied the request, or it has expired.
    #[error("Sign in to continue.")]
    Unauthenticated,
    /// The request did not come from the application's own origin.
    #[error("This request must come from the application.")]
    RequestOriginInvalid,
}

impl Failure for AuthFailure {
    fn status(self) -> http::StatusCode {
        match self {
            Self::Unauthenticated => http::StatusCode::UNAUTHORIZED,
            Self::RequestOriginInvalid => http::StatusCode::FORBIDDEN,
        }
    }
}
