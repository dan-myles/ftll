//! A browser navigation onward, with the cookies it sets.

use aide::OperationOutput;
use aide::generate::GenContext;
use aide::openapi::{
    Header, HeaderStyle, Operation, ParameterSchemaOrContent, ReferenceOr, Response, SchemaObject,
    StatusCode,
};
use anyhow::Context;
use axum::response::{IntoResponse, Response as HttpResponse};
use http::header::{CACHE_CONTROL, LOCATION, SET_COOKIE};
use http::{HeaderMap, HeaderValue};
use schemars::json_schema;

use crate::error;

/// A `307` to `location` that sets `cookies`.
///
/// Every redirect is private: it carries session cookies or depends on them.
#[derive(Debug)]
pub struct Redirect {
    pub location: String,
    pub cookies: Vec<String>,
}

impl IntoResponse for Redirect {
    fn into_response(self) -> HttpResponse {
        let headers = || -> anyhow::Result<HeaderMap> {
            let mut headers = HeaderMap::new();
            let location = HeaderValue::try_from(self.location)
                .context("the redirect location is not a valid header value")?;
            headers.insert(LOCATION, location);
            for cookie in self.cookies {
                let cookie = HeaderValue::try_from(cookie)
                    .context("a session cookie is not a valid header value")?;
                headers.append(SET_COOKIE, cookie);
            }
            headers.insert(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
            Ok(headers)
        };

        match headers() {
            Ok(headers) => (http::StatusCode::TEMPORARY_REDIRECT, headers).into_response(),
            Err(defect) => error::defect(&defect),
        }
    }
}

impl OperationOutput for Redirect {
    type Inner = ();

    fn operation_response(_: &mut GenContext, _: &mut Operation) -> Option<Response> {
        let header = |description: &str, required: bool| {
            ReferenceOr::Item(Header {
                description: Some(description.to_owned()),
                style: HeaderStyle::Simple,
                required,
                deprecated: None,
                format: ParameterSchemaOrContent::Schema(SchemaObject {
                    json_schema: json_schema!({ "type": "string" }),
                    example: None,
                    external_docs: None,
                }),
                example: None,
                examples: Default::default(),
                extensions: Default::default(),
            })
        };

        Some(Response {
            description: "A browser navigation onward, with the cookies it sets.".to_owned(),
            headers: [
                (
                    "Location".to_owned(),
                    header("Where the browser goes next.", true),
                ),
                (
                    "Set-Cookie".to_owned(),
                    header("Session cookies, one header each.", false),
                ),
                (
                    "Cache-Control".to_owned(),
                    header("Always `private, no-store`.", true),
                ),
            ]
            .into_iter()
            .collect(),
            ..Response::default()
        })
    }

    fn inferred_responses(
        ctx: &mut GenContext,
        operation: &mut Operation,
    ) -> Vec<(Option<StatusCode>, Response)> {
        Self::operation_response(ctx, operation)
            .map(|response| (Some(StatusCode::Code(307)), response))
            .into_iter()
            .collect()
    }
}
