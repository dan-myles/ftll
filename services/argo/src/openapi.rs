//! The OpenAPI document: every route in `routes()`, documented from its Rust
//! types by aide. `src/bin/openapi.rs` writes it to `openapi.json`, which the
//! TypeScript client is generated from.

use std::cell::RefCell;
use std::rc::Rc;

use aide::openapi::{Info, OpenApi};
use anyhow::bail;
use schemars::Schema;
use serde_json::Value;

use crate::middleware;

/// Document every route, or fail on anything aide could not document.
pub fn document() -> anyhow::Result<OpenApi> {
    let errors = Rc::new(RefCell::new(Vec::new()));
    aide::generate::on_error({
        let errors = Rc::clone(&errors);
        move |error| errors.borrow_mut().push(error.to_string())
    });
    aide::generate::extract_schemas(true);
    aide::generate::infer_responses(true);

    let mut api = OpenApi {
        info: Info {
            title: "FTLL API".to_owned(),
            version: "1".to_owned(),
            ..Info::default()
        },
        ..OpenApi::default()
    };
    let crate::Routes { open, customer } = crate::routes();
    #[expect(
        clippy::let_underscore_must_use,
        reason = "only the document is wanted, not the router"
    )]
    let _ = open
        .merge(customer)
        .finish_api_with(&mut api, middleware::schemes);

    let errors = errors.take();
    if !errors.is_empty() {
        bail!("the OpenAPI document is incomplete:\n{}", errors.join("\n"));
    }
    Ok(api)
}

/// Mark every field of a response type required, as
/// `#[schemars(transform = crate::openapi::present)]`.
///
/// Responses serialize every field, `null` when empty, but schemars documents
/// an `Option` as possibly missing, because that is how it deserializes.
/// Clients should see `name: string | null`, not `name?: string | null`.
pub fn present(schema: &mut Schema) {
    let fields: Vec<Value> = schema
        .get("properties")
        .and_then(Value::as_object)
        .map(|properties| properties.keys().cloned().map(Value::String).collect())
        .unwrap_or_default();
    schema.insert("required".to_owned(), Value::Array(fields));
}
