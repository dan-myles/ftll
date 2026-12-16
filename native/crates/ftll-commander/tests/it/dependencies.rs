//! The commander runs no model, so it never links an agent backend: neither directly nor through
//! another of FTLL's crates. Third-party crates can't reach ours, so following the workspace's
//! own `[dependencies]` (not dev-dependencies) from `ftll-commander` covers every path.

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

/// Crates the commander must never build against.
const FORBIDDEN: [&str; 3] = ["ftll-backend", "ftll-opencode", "ftll-satellite"];

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// The `ftll-*` names under a manifest's `[dependencies]` table.
fn ours(manifest: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut inside = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == "[dependencies]";
            continue;
        }
        if inside
            && let Some((name, _)) = line.split_once(['=', '.'])
            && name.trim().starts_with("ftll-")
        {
            found.push(name.trim().to_owned());
        }
    }
    found
}

/// Where a workspace crate's manifest is.
fn manifest(name: &str) -> PathBuf {
    let root = workspace();
    let path = root.join("native/crates").join(name).join("Cargo.toml");
    assert!(path.exists(), "no manifest for {name} at {}", path.display());
    path
}

#[test]
fn the_commander_never_depends_on_a_backend() {
    let mut seen = BTreeSet::new();
    let mut queue = VecDeque::from(["ftll-commander".to_owned()]);
    while let Some(name) = queue.pop_front() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let text = std::fs::read_to_string(manifest(&name)).unwrap();
        for dependency in ours(&text) {
            assert!(
                !FORBIDDEN.contains(&dependency.as_str()),
                "{name} depends on {dependency}, so the construct would too"
            );
            queue.push_back(dependency);
        }
    }
    // The walk really followed something.
    assert!(
        seen.contains("ftll-store") && seen.contains("ftll-protocol"),
        "{seen:?}"
    );
}

#[test]
fn the_check_reads_dependencies_and_not_dev_dependencies() {
    let manifest = "[dependencies]\nftll-store.workspace = true\nftll-link = { path = \"x\" }\nserde = \"1\"\n\n[dev-dependencies]\nftll-satellite.workspace = true\n";
    assert_eq!(ours(manifest), ["ftll-store", "ftll-link"]);
}
