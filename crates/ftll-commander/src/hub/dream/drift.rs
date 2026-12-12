//! Code drift (N3/S5, `docs/COMMANDER.md` §3.3): missing paths and identifiers in memory citations.
//!
//! A dream worker's first `dream_inputs` page carries it. The commander reads what the dream may
//! edit (`MEMORY.md`, `facts/`, `topics/`), picks out the repository paths each file cites
//! ([`citations`]), and asks the machine the worker runs on, which holds the project's checkout,
//! which of them are gone (`files.exist`). The worker gets each file with its missing paths, to
//! correct or drop those lines.
//!
//! Only an explicit `src/example.rs::Widget` asks for a name check. A text match anywhere
//! in that file keeps it. Memory paths (`facts/…`), absolute paths and URLs are left out.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ftll_protocol::files::{self, Citation, Scope};
use ftll_protocol::hub::memory::{self as wire, Section};
use ftll_protocol::placement::Delivery;
use ftll_protocol::{Command, MachineId, ProjectId, Reply, RequestId};
use serde_json::{Value, json};

use crate::Commander;

/// File names that count as code with no folder before them, in backticks: `Cargo.toml`.
const ROOT_FILES: &[&str] = &[
    "rs", "ts", "tsx", "js", "jsx", "mjs", "md", "toml", "json", "yaml", "yml", "py", "go", "swift", "kt",
    "java", "rb", "sh", "lock", "txt", "css", "html", "sql", "c", "h", "cpp", "hpp", "zig",
];

/// Paths and explicit `path::name` references, each once in citation order. Backticked spans that
/// look like a path count, as do bare words with a folder and an extension (`src/auth/session.rs`, also
/// `src/auth/session.rs:42`). A trailing `:line`, `#L12` or punctuation is dropped.
pub fn citations(text: &str) -> Vec<Citation> {
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    let mut take = |candidate: &str, quoted: bool| {
        if let Some(citation) = as_citation(candidate, quoted)
            && seen.insert(citation.clone())
        {
            found.push(citation);
        }
    };
    for (i, part) in text.split('`').enumerate() {
        if i % 2 == 1 {
            take(part.trim(), true);
        } else {
            for word in part.split(|c: char| c.is_whitespace() || "()[]{}<>,;\"'|".contains(c)) {
                take(word, false);
            }
        }
    }
    found
}

fn as_citation(word: &str, quoted: bool) -> Option<Citation> {
    if quoted && let Some((file, name)) = word.split_once("::") {
        // Don't infer a relationship from nearby prose, a URL fragment or a Rust module path.
        let path = as_path(file, true)?;
        let (_, extension) = path.rsplit_once('.')?;
        if !ROOT_FILES.contains(&extension)
            || !name.starts_with(|c: char| c == '_' || c.is_ascii_alphabetic())
            || name.len() > 128
            || !name.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
        {
            return None;
        }
        return Some(Citation::Symbol {
            path,
            name: name.to_owned(),
        });
    }
    as_path(word, quoted).map(Citation::Path)
}

/// `word` as a repository path, if it is one.
fn as_path(word: &str, quoted: bool) -> Option<String> {
    let word = word.trim_end_matches(['.', ',', ';', ':', ')', '!', '?']);
    if word.is_empty() || word.len() > 300 || word.contains("://") || word.contains(char::is_whitespace) {
        return None;
    }
    // A line or column on the end: `a.rs:42`, `a.rs:42:7`, `a.rs#L42`.
    let word = word.split_once("#L").map_or(word, |(path, _)| path);
    let mut word = word;
    while let Some((head, tail)) = word.rsplit_once(':') {
        if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) {
            word = head;
        } else {
            break;
        }
    }
    let word = word.strip_prefix("./").unwrap_or(word);
    if word.starts_with(['/', '~', '$', '-', '.']) || word.contains("..") || word.contains(':') {
        return None;
    }
    let segments: Vec<&str> = word.trim_end_matches('/').split('/').collect();
    let fine = |s: &&str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-@+".contains(&b))
    };
    if !segments.iter().all(fine) || segments.contains(&".git") {
        return None;
    }
    let last = segments.last()?;
    let extension = last
        .rsplit_once('.')
        .filter(|(stem, ext)| {
            !stem.is_empty() && (1..=8).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric())
        })
        .map(|(_, ext)| ext);
    // Versions and numbers are never paths: `2.4.6`, `1/2`.
    if word.bytes().all(|b| b.is_ascii_digit() || b"./".contains(&b)) {
        return None;
    }
    let taken = if segments.len() > 1 {
        // A folder: quoted is enough (`crates/ftll-ui/`); bare needs a file with an extension,
        // so `and/or` and `TCP/IP` aren't paths.
        quoted || extension.is_some()
    } else {
        quoted && extension.is_some_and(|ext| ROOT_FILES.contains(&ext))
    };
    if !taken || is_memory(word) {
        return None;
    }
    Some(word.to_owned())
}

/// Memory's own files, which live with the commander, not in the repo.
fn is_memory(path: &str) -> bool {
    wire::check_path(path).is_ok()
        || wire::FOLDERS.iter().any(|folder| {
            path.strip_prefix(folder)
                .is_some_and(|rest| rest.starts_with('/'))
        })
}

/// Bound both the number of paths checked and the fan-out when many files cite one path.
#[derive(Default)]
pub(super) struct Cited {
    by_file: BTreeMap<String, Vec<Citation>>,
    pub truncated: bool,
}

pub(super) fn cited(conn: &rusqlite::Connection, project: &ProjectId) -> Result<Cited, super::Refused> {
    let mut out = Cited::default();
    let mut remaining = files::MAX_EXIST;
    for file in super::super::memory::files(conn, project)? {
        if !matches!(file.section, Section::Notes | Section::Facts | Section::Topics) {
            continue;
        }
        let (_, text) = super::super::memory::read(conn, project, &file.path, None)?;
        let mut paths = citations(&text);
        if paths.len() > remaining {
            paths.truncate(remaining);
            out.truncated = true;
        }
        remaining -= paths.len();
        if !paths.is_empty() {
            out.by_file.insert(file.path, paths);
        }
        if out.truncated {
            break;
        }
    }
    Ok(out)
}

/// Ask the worker's machine for missing citations, grouped here by memory file.
/// Return inconclusive name checks separately so the worker knows the report is partial.
pub(super) async fn check(
    commander: &Arc<Commander>,
    machine: &MachineId,
    project: &ProjectId,
    request: RequestId,
    cited: Cited,
) -> Result<(Vec<Value>, usize), String> {
    let paths: BTreeSet<_> = cited.by_file.values().flatten().cloned().collect();
    if paths.is_empty() {
        return Ok((Vec::new(), 0));
    }
    let command = Command::Files(files::Command::Exist {
        scope: Scope::Project(project.clone()),
        paths: paths.into_iter().collect(),
    });
    let response = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        crate::server::router::forward(commander, machine, request, command, Delivery::Now),
    )
    .await
    .map_err(|_| format!("{machine} did not answer the file check in time."))?;
    let (missing, unchecked) = match response {
        Ok(Reply::Workspace(files::Reply::Missing { missing, unchecked })) => {
            (missing.into_iter().collect::<BTreeSet<_>>(), unchecked)
        }
        Ok(_) => return Err(format!("{machine} returned an unexpected reply.")),
        Err(error) => return Err(format!("{machine} could not check the paths. {}", error.message)),
    };
    let findings = cited
        .by_file
        .into_iter()
        .filter_map(|(file, paths)| {
            let missing: Vec<_> = paths
                .into_iter()
                .filter(|path| missing.contains(path))
                .map(|citation| match citation {
                    Citation::Path(path) => path,
                    Citation::Symbol { path, name } => format!("{path}::{name}"),
                })
                .collect();
            (!missing.is_empty()).then(|| json!({ "file": file, "missing": missing }))
        })
        .collect();
    Ok((findings, unchecked))
}

/// Fit complete findings into the MCP result. Cutting the serialized string would break JSON.
pub(super) fn include(page: &mut Value, mut drift: Vec<Value>, truncated: bool) {
    if truncated {
        page["drift_truncated"] = json!(true);
    }
    if drift.is_empty() {
        return;
    }
    let note = page["note"].as_str().unwrap_or_default().to_owned();
    page["note"] = json!(format!(
        "Some memory cites missing paths or names (drift). For path::name the file or the identifier is missing. \
         Check the journal and memory. Replace or remove confirmed stale citations. Omit old paths and names \
         even in parentheses. The journal keeps the history. Leave unchecked citations alone. {note}"
    ));
    // Each missing path is ASCII and has no JSON escapes. Leave space for the enclosing array,
    // indentation and the truncation flag.
    let mut room = ftll_protocol::tool::MAX_RESULT
        .saturating_sub(serde_json::to_string_pretty(page).unwrap().len() + 128);
    for entry in &mut drift {
        let overhead = entry["file"].as_str().unwrap_or_default().len() + 96;
        room = room.saturating_sub(overhead);
        if let Some(paths) = entry["missing"].as_array_mut() {
            paths.retain(|path| {
                let size = path.as_str().unwrap_or_default().len() + 16;
                if room < size {
                    page["drift_truncated"] = json!(true);
                    return false;
                }
                room -= size;
                true
            });
        }
    }
    drift.retain(|entry| entry["missing"].as_array().is_some_and(|paths| !paths.is_empty()));
    if !drift.is_empty() {
        page["drift"] = Value::Array(drift);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_drift_report_still_leaves_a_readable_page() {
        let mut page = json!({"journal": "x".repeat(30_000)});
        let paths: Vec<_> = (0..files::MAX_EXIST)
            .map(|i| format!("src/{i}/{}.rs", "x".repeat(180)))
            .collect();
        include(
            &mut page,
            vec![json!({"file": "facts/build.md", "missing": paths})],
            false,
        );
        let result = ftll_protocol::tool::ToolResult::json(&page);
        assert_eq!(serde_json::from_str::<Value>(&result.text).unwrap(), page);
        assert_eq!(page["drift_truncated"], true);
        assert_eq!(page["drift"][0]["missing"][0], paths[0]);
    }

    #[test]
    fn paths_are_what_memory_cites_as_code_and_nothing_else() {
        let text = "\
Sessions live in `crates/ftll-auth/src/session.rs` (see src/auth/login.ts:42 and ./docs/AUTH.md#L10).
The build is in `Cargo.toml`; config in `crates/ftll-ui/`. We use TCP/IP and/or iroh, version 2.4.6.
Links: https://example.com/a/b.html, `~/.ftll/commander/x.json`, `/etc/hosts`, `../outside.rs`.
Memory's own: `facts/auth.md`, MEMORY.md, topics/rust.md. Twice: crates/ftll-auth/src/session.rs.
Words in backticks: `cargo test`, `example.com`, `1/2`.";
        assert_eq!(
            citations(text).iter().map(Citation::path).collect::<Vec<_>>(),
            [
                "crates/ftll-auth/src/session.rs",
                "src/auth/login.ts",
                "docs/AUTH.md",
                "Cargo.toml",
                "crates/ftll-ui/",
            ]
        );
    }
}
