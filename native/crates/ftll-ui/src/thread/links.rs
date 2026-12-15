//! File references in replies: `src/main.rs:12`, `` `crates/ftll-ui/src/lib.rs` ``, `[the store](apps/daemon/src/store/mod.rs#L40)`.
//! Pure, so the rules are tested without a window. Opening one is an [`Intent`](super::Intent).

/// A file the agent pointed at, and the line if it named one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRef {
    pub path: String,
    pub line: Option<u32>,
}

impl FileRef {
    /// What a link destination encodes it as, so a press can turn it back into a [`FileRef`].
    pub fn url(&self) -> String {
        format!("{FILE_SCHEME}{}", self.label())
    }

    pub fn label(&self) -> String {
        match self.line {
            Some(line) => format!("{}:{line}", self.path),
            None => self.path.clone(),
        }
    }
}

/// Destinations FTLL made from file references, told apart from links the agent wrote.
const FILE_SCHEME: &str = "ftll-file:";

/// What a link's destination opens: a web page, or a file in the workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    Web(String),
    File(FileRef),
}

/// A markdown link's destination. Anything without a web scheme is taken as a workspace path.
pub fn link_target(url: &str) -> Option<LinkTarget> {
    let url = url.trim();
    if url.is_empty() || url.starts_with('#') {
        return None;
    }
    if let Some(rest) = url.strip_prefix(FILE_SCHEME) {
        return file_ref(rest).map(LinkTarget::File);
    }
    if url.starts_with("http://") || url.starts_with("https://") || url.starts_with("mailto:") {
        return Some(LinkTarget::Web(url.to_owned()));
    }
    let path = url.strip_prefix("file://").unwrap_or(url);
    if path.contains("://") {
        return None;
    }
    let (path, anchor) = path.split_once('#').unwrap_or((path, ""));
    let anchored = anchor
        .strip_prefix('L')
        .and_then(|l| l.split('-').next())
        .and_then(|l| l.parse().ok());
    let found = file_ref(path)?;
    Some(LinkTarget::File(FileRef {
        line: found.line.or(anchored),
        ..found
    }))
}

/// `path` as a path inside the project at `root`, relative to it, or `None` when it leaves the
/// project: an absolute path elsewhere, `~`, or `..` past the root. Lexical only, since the UI
/// never reads the disk; whatever opens the file must still resolve it in the satellite, symlinks
/// included, before touching it.
pub fn in_project(path: &str, root: &str) -> Option<String> {
    let root = root.trim_end_matches('/');
    let relative = match path.strip_prefix('/') {
        Some(_) => match path.strip_prefix(root)? {
            "" => return None,
            rest => rest.strip_prefix('/')?,
        },
        None => path,
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part if parts.is_empty() && part.starts_with('~') => return None,
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Inline code that names a file: a path with a directory or an extension, optionally `:line` or
/// `:line:column`. Plain words, flags, commands and URLs are left as code.
pub fn file_ref(code: &str) -> Option<FileRef> {
    let code = code.trim();
    if code.is_empty() || code.len() > 400 || code.contains(char::is_whitespace) || code.contains("://") {
        return None;
    }
    let number = |s: &str| s.parse::<u32>().ok();
    // `path:line` or `path:line:column`; the suffix counts only when what precedes it is a path.
    let (path, line) = match code.rsplit_once(':') {
        Some((rest, last)) if number(last).is_some() => match rest.rsplit_once(':') {
            Some((path, line)) if number(line).is_some() => (path, number(line)),
            _ => (rest, number(last)),
        },
        _ => (code, None),
    };
    looks_like_path(path).then(|| FileRef {
        path: path.to_owned(),
        line,
    })
}

fn looks_like_path(path: &str) -> bool {
    if path.is_empty() || path.starts_with('-') {
        return false;
    }
    let allowed = |c: char| c.is_alphanumeric() || "/._-+@~".contains(c);
    if !path.chars().all(allowed) {
        return false;
    }
    let name = path.trim_end_matches('/').rsplit('/').next().unwrap_or(path);
    if !name.chars().any(char::is_alphabetic) {
        return false;
    }
    let has_dir = path.trim_end_matches('/').contains('/');
    let extension = name.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty() && !ext.is_empty() && ext.len() <= 12 && ext.chars().all(char::is_alphanumeric)
    });
    // `v2.0` is a version, not a file.
    let version = name.starts_with('v')
        && name[1..]
            .split('.')
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    (has_dir || extension) && !version
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, line: Option<u32>) -> Option<FileRef> {
        Some(FileRef {
            path: path.into(),
            line,
        })
    }

    #[test]
    fn inline_code_naming_a_file_is_a_reference() {
        assert_eq!(file_ref("src/main.rs"), file("src/main.rs", None));
        assert_eq!(file_ref("src/main.rs:12"), file("src/main.rs", Some(12)));
        assert_eq!(file_ref("src/main.rs:12:4"), file("src/main.rs", Some(12)));
        assert_eq!(file_ref("Cargo.toml"), file("Cargo.toml", None));
        assert_eq!(
            file_ref("/work/proj/README.md"),
            file("/work/proj/README.md", None)
        );
        assert_eq!(file_ref("crates/ftll-ui/src"), file("crates/ftll-ui/src", None));
    }

    #[test]
    fn numbers_and_bare_suffixes_are_code_not_files() {
        for code in [
            "42",
            "12:34",
            ":12",
            "1:2:3",
            "::",
            ":",
            "a:",
            "-1",
            "0",
            "4294967296",
        ] {
            assert_eq!(file_ref(code), None, "{code}");
        }
    }

    #[test]
    fn other_code_is_left_alone() {
        for code in [
            "cargo test",
            "--release",
            "Vec<String>",
            "1.5",
            "v2.0",
            "https://x.dev/a.rs",
            "foo",
            "a::b",
            "",
        ] {
            assert_eq!(file_ref(code), None, "{code}");
        }
    }

    #[test]
    fn link_destinations_split_into_web_and_files() {
        assert_eq!(
            link_target("https://example.com"),
            Some(LinkTarget::Web("https://example.com".into()))
        );
        assert_eq!(
            link_target("apps/daemon/src/store/mod.rs#L40"),
            Some(LinkTarget::File(FileRef {
                path: "apps/daemon/src/store/mod.rs".into(),
                line: Some(40)
            }))
        );
        assert_eq!(
            link_target("file:///work/a.rs"),
            Some(LinkTarget::File(FileRef {
                path: "/work/a.rs".into(),
                line: None
            }))
        );
        assert_eq!(link_target("#heading"), None);
        let made = FileRef {
            path: "src/x.rs".into(),
            line: Some(3),
        };
        assert_eq!(link_target(&made.url()), Some(LinkTarget::File(made)));
    }

    #[test]
    fn file_references_stay_inside_the_project() {
        let root = "/work/proj";
        assert_eq!(in_project("src/main.rs", root).as_deref(), Some("src/main.rs"));
        assert_eq!(
            in_project("./src/../Cargo.toml", root).as_deref(),
            Some("Cargo.toml")
        );
        assert_eq!(
            in_project("/work/proj/src/a.rs", root).as_deref(),
            Some("src/a.rs")
        );
        assert_eq!(in_project("/work/proj/", root), None);
        for outside in [
            "/etc/passwd",
            "/work/project/a.rs",
            "../secret",
            "src/../../x",
            "~/.ssh/id_rsa",
            "",
        ] {
            assert_eq!(in_project(outside, root), None, "{outside}");
        }
    }
}
