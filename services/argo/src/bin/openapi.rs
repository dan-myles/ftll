//! Write Argo's OpenAPI document to the path given, for `task generate`.

use anyhow::Context;

fn main() -> anyhow::Result<()> {
    let path = std::env::args()
        .nth(1)
        .context("usage: openapi <output path>")?;
    let document = argo::openapi::document()?;
    std::fs::write(&path, serde_json::to_string_pretty(&document)? + "\n")
        .with_context(|| format!("writing {path}"))
}
