//! Recognize the same installed launch agents and systemd units in the app and the updater.
//! The service file stays in place while the manager stops and restarts its process.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// Set by FTLL's service files for the lifetime of a managed process.
pub const LOG_VAR: &str = "FTLL_SERVICE_LOG";

/// What an installed service file says, as far as `status`, `logs` and `doctor` care.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Installed {
    /// The binary and its arguments.
    pub argv: Vec<String>,
    pub data_dir: Option<PathBuf>,
    pub log: Option<PathBuf>,
    /// The `PATH` the service runs with.
    pub path: Option<String>,
}

impl Installed {
    fn from_parts(argv: Vec<String>, env: &BTreeMap<String, String>, log: Option<String>) -> Self {
        Installed {
            argv,
            data_dir: env.get("FTLL_DATA_DIR").map(PathBuf::from),
            log: log.map(PathBuf::from),
            path: env.get("PATH").cloned(),
        }
    }

    /// The `ftll` binary it runs.
    pub fn binary(&self) -> Option<&Path> {
        self.argv.first().map(Path::new)
    }
}

fn xml_unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The tags and texts of a property list, in order: `("key", "Label")`, `("array", "")`,
/// `("/array", "")` and so on. Enough to read back what FTLL writes.
fn plist_tokens(text: &str) -> Vec<(String, String)> {
    let mut tokens = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        let Some(close) = rest.find('>') else { break };
        let tag = rest[..close].trim().to_owned();
        rest = &rest[close + 1..];
        if tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        if tag == "key" || tag == "string" {
            let end = format!("</{tag}>");
            let Some(stop) = rest.find(&end) else { break };
            tokens.push((tag, xml_unescape(&rest[..stop])));
            rest = &rest[stop + end.len()..];
        } else {
            tokens.push((tag.trim_end_matches('/').trim().to_owned(), String::new()));
        }
    }
    tokens
}

/// Reads a property list FTLL wrote (or one edited by hand in the same shape).
pub fn parse_plist(text: &str) -> Option<Installed> {
    let tokens = plist_tokens(text);
    let mut argv = Vec::new();
    let mut env = BTreeMap::new();
    let mut log = None;
    // Only the top dict's keys: depth 1 is inside `<plist><dict>`.
    let mut depth = 0usize;
    let mut i = 0;
    while i < tokens.len() {
        let (tag, value) = &tokens[i];
        match tag.as_str() {
            "dict" | "array" => depth += 1,
            "/dict" | "/array" => depth = depth.saturating_sub(1),
            "key" if depth == 1 => match value.as_str() {
                // Each reads its whole `<array>` or `<dict>` here, closing tag included, so the
                // depth count never sees it.
                "ProgramArguments" if tokens.get(i + 1).is_some_and(|(tag, _)| tag == "array") => {
                    i += 2;
                    while let Some((tag, value)) = tokens.get(i)
                        && tag == "string"
                    {
                        argv.push(value.clone());
                        i += 1;
                    }
                    i += 1; // `</array>`
                    continue;
                }
                "EnvironmentVariables" if tokens.get(i + 1).is_some_and(|(tag, _)| tag == "dict") => {
                    i += 2;
                    while let (Some((key, name)), Some((string, value))) = (tokens.get(i), tokens.get(i + 1))
                        && key == "key"
                        && string == "string"
                    {
                        env.insert(name.clone(), value.clone());
                        i += 2;
                    }
                    i += 1; // `</dict>`
                    continue;
                }
                "StandardOutPath" => {
                    if let Some((tag, value)) = tokens.get(i + 1)
                        && tag == "string"
                    {
                        log = Some(value.clone());
                    }
                }
                _ => {}
            },
            _ => {}
        }
        i += 1;
    }
    if argv.is_empty() && log.is_none() {
        return None;
    }
    Some(Installed::from_parts(argv, &env, log))
}

/// Splits a line of double-quoted words back into words, undoing systemd argument quoting. `dollars`
/// says whether `$$` means `$` (in `ExecStart=`) or stays as it is (in `Environment=`).
pub fn unit_words(text: &str, dollars: bool) -> Vec<String> {
    let mut words = Vec::new();
    let mut chars = text.chars().peekable();
    loop {
        while chars.next_if(|c| c.is_whitespace()).is_some() {}
        let Some(&first) = chars.peek() else { break };
        let mut word = String::new();
        let quoted = first == '"';
        if quoted {
            chars.next();
        }
        while let Some(c) = chars.next() {
            match c {
                '"' if quoted => break,
                c if c.is_whitespace() && !quoted => break,
                '\\' => match chars.next() {
                    Some('n') => word.push('\n'),
                    Some('t') => word.push('\t'),
                    Some('x') => {
                        let hex: String = [chars.next(), chars.next()].into_iter().flatten().collect();
                        if let Some(c) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                            word.push(c);
                        }
                    }
                    Some(other) => word.push(other),
                    None => {}
                },
                '%' if chars.peek() == Some(&'%') => {
                    chars.next();
                    word.push('%');
                }
                '$' if dollars && chars.peek() == Some(&'$') => {
                    chars.next();
                    word.push('$');
                }
                c => word.push(c),
            }
        }
        words.push(word);
    }
    words
}

/// Reads a unit FTLL wrote.
pub fn parse_unit(text: &str) -> Option<Installed> {
    let mut argv = Vec::new();
    let mut env = BTreeMap::new();
    let mut log = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(command) = line.strip_prefix("ExecStart=") {
            argv = unit_words(command, true);
        } else if let Some(assignments) = line.strip_prefix("Environment=") {
            for assignment in unit_words(assignments, false) {
                if let Some((name, value)) = assignment.split_once('=') {
                    env.insert(name.to_owned(), value.to_owned());
                }
            }
        } else if let Some(path) = line.strip_prefix("StandardOutput=append:") {
            log = Some(path.replace("%%", "%"));
        }
    }
    if argv.is_empty() {
        return None;
    }
    Some(Installed::from_parts(argv, &env, log))
}

/// The login service that owns this data root, even between bootout and bootstrap.
/// The role matters since a standalone satellite can share the same parent folder.
pub fn owner(root: &Path) -> io::Result<Option<String>> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Ok(None);
    };
    let (dir, extension) = if cfg!(target_os = "macos") {
        (home.join("Library/LaunchAgents"), "plist")
    } else if cfg!(target_os = "linux") {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        (config.join("systemd/user"), "service")
    } else {
        return Ok(None);
    };
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_none_or(|ext| ext != extension)
            || !path.metadata().is_ok_and(|m| m.is_file() && m.len() <= 64 * 1024)
        {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let spec = if cfg!(target_os = "macos") {
            parse_plist(&text)
        } else {
            parse_unit(&text)
        };
        if let Some(spec) = spec
            && matches!(
                spec.argv.get(1).map(String::as_str),
                Some("up" | "commander" | "construct")
            )
            && let Some(data) = spec.data_dir
            && (data == root
                || data
                    .canonicalize()
                    .is_ok_and(|d| root.canonicalize().is_ok_and(|r| d == r)))
        {
            return Ok(path.file_stem().map(|name| name.to_string_lossy().into_owned()));
        }
    }
    Ok(None)
}
