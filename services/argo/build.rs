//! Generates Argo's feature flag accessors from `flags/manifest.json`.
//!
//! The manifest owns each flag's key, type, description, and fallback value.
//! This writes one `Flags` method per flag into `OUT_DIR/flags.rs`, which
//! `services::flags` includes, so a flag missing from the manifest is a compile
//! error in the code that reads it.

use std::fmt::Write as _;
use std::path::Path;
use std::{env, fs};

use anyhow::{Context, Result, bail};
use serde_json::Value;

fn main() -> Result<()> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../flags/manifest.json");
    println!("cargo::rerun-if-changed={}", manifest.display());

    let text =
        fs::read_to_string(&manifest).with_context(|| format!("reading {}", manifest.display()))?;
    let document: Value = serde_json::from_str(&text).context("parsing flags/manifest.json")?;
    let flags = document["flags"]
        .as_object()
        .context("flags/manifest.json has no flags")?;

    let mut out = String::from("impl Flags {\n");
    for (key, flag) in flags {
        if !key.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        }) {
            bail!("flag {key}: keys are kebab-case");
        }
        let default = match (flag["flagType"].as_str(), &flag["defaultValue"]) {
            (Some("boolean"), Value::Bool(default)) => *default,
            (kind, _) => bail!("flag {key}: only boolean flags are supported yet, found {kind:?}"),
        };
        let description = flag["description"].as_str().unwrap_or("Feature flag.");
        let name = key.replace('-', "_");

        writeln!(
            out,
            "    /// {description}\n    ///\n    /// Flag `{key}`, default `{default}`.\n    pub async fn {name}(&self, targeting_key: &str) -> bool {{\n        self.boolean({key:?}, {default}, targeting_key).await\n    }}\n"
        )?;
    }
    out.push_str("}\n");

    #[expect(
        clippy::disallowed_methods,
        reason = "Cargo hands a build script its output directory through the environment"
    )]
    let output = Path::new(&env::var("OUT_DIR")?).join("flags.rs");
    fs::write(&output, out).with_context(|| format!("writing {}", output.display()))?;
    Ok(())
}
