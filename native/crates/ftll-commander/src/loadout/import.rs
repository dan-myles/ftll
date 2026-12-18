//! `ftll loadout import`: finding the agent setups already on this machine.
//!
//! | From | Reads |
//! | --- | --- |
//! | Claude Code | `~/.claude/skills/*/SKILL.md`, `~/.claude/agents/*.md`, `mcpServers` in `~/.claude.json` (and its entry for the project folder), the project's `.mcp.json`, `~/.claude/CLAUDE.md` |
//! | OpenCode | `~/.config/opencode/{opencode.json,opencode.jsonc,config.json}` (`mcp`, `agent`/`agents`, `instructions`), `agent(s)/*.md`, `skill(s)/*/SKILL.md`, `AGENTS.md` |
//! | Codex | `[mcp_servers.*]` in `~/.codex/config.toml`, `~/.codex/skills/*/SKILL.md`, `~/.codex/AGENTS.md` |
//! | Cursor | `mcpServers` in the project's `.cursor/mcp.json` and `~/.cursor/mcp.json` |
//!
//! Values that look like secrets (by name, such as `GITHUB_TOKEN`, or by shape, such as `ghp_…`)
//! become `secret:NAME` references, with their values set aside to store encrypted on the
//! commander. A value that names an environment variable (`${GITHUB_TOKEN}`) becomes a reference
//! too, with the variable's value here if it is set. `deadbolt://` references stay as they are.
//! Scanning only reads. [`apply`] writes what the user kept, through a [`Sink`]: a link for
//! `ftll loadout import`, the commander itself for onboarding (`setup.import_apply`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ftll_protocol::config::{
    self, Agent, AgentMode, Item, McpServer, Part, Rule, Transport, is_deadbolt_ref, is_secret_name, parts,
};
use ftll_protocol::lane::BlobId;
use serde_json::Value;

/// The most files and bytes one skill folder may have to be imported.
const MAX_FILES: usize = ftll_protocol::config::MAX_SKILL_FILES;
const MAX_BYTES: u64 = ftll_protocol::config::MAX_SKILL_BYTES;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Claude,
    OpenCode,
    Codex,
    Cursor,
}

impl Source {
    pub const ALL: [Source; 4] = [Source::Claude, Source::OpenCode, Source::Codex, Source::Cursor];

    pub fn parse(text: &str) -> Option<Vec<Source>> {
        Some(match text {
            "all" => Self::ALL.to_vec(),
            "claude" => vec![Source::Claude],
            "opencode" => vec![Source::OpenCode],
            "codex" => vec![Source::Codex],
            "cursor" => vec![Source::Cursor],
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Source::Claude => "Claude Code",
            Source::OpenCode => "OpenCode",
            Source::Codex => "Codex",
            Source::Cursor => "Cursor",
        }
    }
}

/// A file of a skill folder.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalFile {
    pub path: String,
    pub source: PathBuf,
    pub size: u64,
    pub executable: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Candidate {
    Item(Item),
    /// A skill folder here, whose files are stored on the commander when it is imported.
    Skill {
        name: String,
        description: Option<String>,
        files: Vec<LocalFile>,
    },
}

impl Candidate {
    pub fn reference(&self) -> String {
        match self {
            Candidate::Item(item) => item.reference(),
            Candidate::Skill { name, .. } => format!("skill:{name}"),
        }
    }
}

/// A value set aside to store as a secret.
#[derive(Debug, Clone, PartialEq)]
pub struct FoundSecret {
    pub name: String,
    /// `None` when it names an environment variable that isn't set here.
    pub value: Option<String>,
    /// Where it was: "env GITHUB_TOKEN of mcp:github".
    pub what: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub source: Source,
    pub from: PathBuf,
    pub candidate: Candidate,
    /// A line on what it is ("local: npx -y server", "3 files, 12 KB").
    pub detail: String,
    pub secrets: Vec<FoundSecret>,
    /// `deadbolt://` references kept as they are.
    pub deadbolt: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub found: Vec<Found>,
    /// What was skipped, and why.
    pub notes: Vec<String>,
}

/// What `home` (and the project folder `project`) hold for `sources`. Reads `env` for values
/// named as environment variables.
pub fn scan(home: &Path, project: &Path, sources: &[Source], env: &dyn Fn(&str) -> Option<String>) -> Scan {
    let mut scan = Scan::default();
    for source in sources {
        match source {
            Source::Claude => claude(home, project, env, &mut scan),
            Source::OpenCode => opencode(home, env, &mut scan),
            Source::Codex => codex(home, env, &mut scan),
            Source::Cursor => cursor(home, project, env, &mut scan),
        }
    }
    // One item per reference: the first found wins.
    let mut seen: BTreeMap<String, (Source, PathBuf)> = BTreeMap::new();
    let mut kept = Vec::new();
    for found in std::mem::take(&mut scan.found) {
        let reference = found.candidate.reference();
        match seen.get(&reference) {
            Some((source, from)) => scan.notes.push(format!(
                "{reference} is also in {} ({}); kept the one from {} ({})",
                found.source.name(),
                tilde(&found.from, home),
                source.name(),
                tilde(from, home)
            )),
            None => {
                seen.insert(reference, (found.source, found.from.clone()));
                kept.push(found);
            }
        }
    }
    scan.found = kept;
    // Two secrets of one name must be one value.
    let mut names: BTreeMap<String, Option<String>> = BTreeMap::new();
    for found in &scan.found {
        for secret in &found.secrets {
            if let Some(known) = names.get(&secret.name)
                && *known != secret.value
                && known.is_some()
                && secret.value.is_some()
            {
                scan.notes.push(format!(
                    "the secret {} has two different values here; the first is used",
                    secret.name
                ));
            }
            names.entry(secret.name.clone()).or_insert(secret.value.clone());
        }
    }
    scan
}

/// `path` with the home folder as `~`.
pub fn tilde(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// A name a loadout item may have, from `text`.
pub fn item_name(text: &str) -> String {
    let mut name: String = text
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '-'
            }
        })
        .collect();
    while name.starts_with(['.', '_', '-']) {
        name.remove(0);
    }
    name.truncate(ftll_protocol::config::MAX_NAME);
    if name.is_empty() { "item".into() } else { name }
}

fn secret_name(text: &str) -> String {
    let mut name: String = text
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    if name.starts_with(|c: char| c.is_ascii_digit()) {
        name.insert(0, '_');
    }
    name.truncate(ftll_protocol::config::MAX_NAME);
    if is_secret_name(&name) {
        name
    } else {
        "SECRET".into()
    }
}

/// Whether `value`, under `key`, looks like a secret.
pub fn looks_secret(key: &str, value: &str) -> bool {
    if value.trim().is_empty() || parts(value).iter().any(|part| matches!(part, Part::Secret(_))) {
        return false;
    }
    let key = key.to_ascii_uppercase();
    const NAMES: [&str; 13] = [
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "API_KEY",
        "APIKEY",
        "ACCESS_KEY",
        "PRIVATE_KEY",
        "CREDENTIAL",
        "COOKIE",
        "AUTHORIZATION",
        "X-API-KEY",
        "API-KEY",
    ];
    if NAMES.iter().any(|name| key.contains(name)) || key.ends_with("_KEY") || key.ends_with("_PAT") {
        return true;
    }
    const PREFIXES: [&str; 16] = [
        "sk-",
        "sk_",
        "ghp_",
        "gho_",
        "ghs_",
        "ghu_",
        "github_pat_",
        "glpat-",
        "xoxb-",
        "xoxp-",
        "AKIA",
        "AIza",
        "Bearer ",
        "hf_",
        "npm_",
        "shpat_",
    ];
    if PREFIXES.iter().any(|prefix| value.starts_with(prefix)) {
        return true;
    }
    // A long run of letters and digits with no spaces, slashes or dots: a key, not a setting.
    value.len() >= 32
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_=+".contains(c))
        && value.chars().any(|c| c.is_ascii_digit())
        && value.chars().any(|c| c.is_ascii_alphabetic())
}

/// A whole value naming an environment variable: `$NAME` or `${NAME}`.
fn variable(value: &str) -> Option<&str> {
    let name = value
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'))
        .or_else(|| value.strip_prefix('$'))?;
    is_secret_name(name).then_some(name)
}

/// What a server's environment or header value becomes, noting any secret it held.
struct Secretize<'a> {
    server: &'a str,
    env: &'a dyn Fn(&str) -> Option<String>,
    secrets: Vec<FoundSecret>,
    deadbolt: Vec<String>,
}

impl Secretize<'_> {
    fn value(&mut self, what: &str, key: &str, value: &str) -> String {
        if is_deadbolt_ref(value) {
            self.deadbolt.push(value.to_owned());
            return value.to_owned();
        }
        if let Some(name) = variable(value) {
            self.secrets.push(FoundSecret {
                name: name.to_owned(),
                value: (self.env)(name).filter(|value| !value.is_empty()),
                what: format!("{what} {key} of mcp:{}", self.server),
            });
            return format!("secret:{name}");
        }
        // `${NAME}` inside a longer value, as in "Bearer ${TOKEN}".
        if value.contains("${") {
            let mut out = String::new();
            let mut rest = value;
            while let Some(open) = rest.find("${") {
                let Some(close) = rest[open..].find('}') else {
                    break;
                };
                let name = &rest[open + 2..open + close];
                out.push_str(&rest[..open]);
                if is_secret_name(name) {
                    self.secrets.push(FoundSecret {
                        name: name.to_owned(),
                        value: (self.env)(name).filter(|value| !value.is_empty()),
                        what: format!("{what} {key} of mcp:{}", self.server),
                    });
                    out.push_str(&format!("{{secret:{name}}}"));
                } else {
                    out.push_str(&rest[open..open + close + 1]);
                }
                rest = &rest[open + close + 1..];
            }
            out.push_str(rest);
            return out;
        }
        if looks_secret(key, value) {
            let name = secret_name(&format!("{}_{key}", self.server));
            self.secrets.push(FoundSecret {
                name: name.clone(),
                value: Some(value.to_owned()),
                what: format!("{what} {key} of mcp:{}", self.server),
            });
            return format!("secret:{name}");
        }
        value.to_owned()
    }
}

fn read_json(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&strip_jsonc(&text)).ok()
}

/// JSONC as JSON: comments out, trailing commas out.
pub fn strip_jsonc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_string = true;
                out.push(c);
            }
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            _ => out.push(c),
        }
    }
    // Trailing commas: a comma followed only by whitespace before `}` or `]`.
    let mut cleaned = String::with_capacity(out.len());
    let bytes: Vec<char> = out.chars().collect();
    let mut in_string = false;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if in_string {
            cleaned.push(c);
            if c == '\\' && i + 1 < bytes.len() {
                cleaned.push(bytes[i + 1]);
                i += 1;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
            cleaned.push(c);
        } else if c == ',' {
            let next = bytes[i + 1..].iter().find(|c| !c.is_whitespace());
            if !matches!(next, Some('}') | Some(']')) {
                cleaned.push(c);
            }
        } else {
            cleaned.push(c);
        }
        i += 1;
    }
    cleaned
}

fn strings(value: &Value) -> Vec<String> {
    match value {
        Value::Array(list) => list
            .iter()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        Value::String(one) => vec![one.clone()],
        _ => Vec::new(),
    }
}

fn string_map(value: Option<&Value>) -> Vec<(String, String)> {
    value
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| match v {
                    Value::String(s) => Some((k.clone(), s.clone())),
                    Value::Number(n) => Some((k.clone(), n.to_string())),
                    Value::Bool(b) => Some((k.clone(), b.to_string())),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// One `mcpServers` entry in the shape Claude Code, Cursor and most tools share.
fn mcp_entry(
    source: Source,
    from: &Path,
    name: &str,
    entry: &Value,
    env: &dyn Fn(&str) -> Option<String>,
    scan: &mut Scan,
) {
    let name = item_name(name);
    let mut secrets = Secretize {
        server: &name,
        env,
        secrets: Vec::new(),
        deadbolt: Vec::new(),
    };
    let disabled = entry.get("disabled").and_then(Value::as_bool).unwrap_or(false)
        || entry.get("enabled").and_then(Value::as_bool) == Some(false);
    let (transport, detail) = if let Some(url) = entry.get("url").and_then(Value::as_str) {
        let headers = string_map(entry.get("headers"))
            .into_iter()
            .map(|(key, value)| {
                let value = secrets.value("header", &key, &value);
                (key, value)
            })
            .collect();
        (
            Transport::Remote {
                url: url.to_owned(),
                headers,
            },
            format!("remote: {url}"),
        )
    } else {
        let mut command = match entry.get("command") {
            Some(Value::Array(_)) => strings(&entry["command"]),
            Some(Value::String(command)) => vec![command.clone()],
            _ => Vec::new(),
        };
        command.extend(strings(entry.get("args").unwrap_or(&Value::Null)));
        if command.is_empty() {
            scan.notes.push(format!(
                "mcp:{name} in {} has no command or url; skipped",
                from.display()
            ));
            return;
        }
        let vars = entry.get("env").or_else(|| entry.get("environment"));
        let env_map = string_map(vars)
            .into_iter()
            .map(|(key, value)| {
                let value = secrets.value("env", &key, &value);
                (key, value)
            })
            .collect();
        let detail = format!("local: {}", command.join(" "));
        (
            Transport::Local {
                command,
                env: env_map,
                cwd: entry.get("cwd").and_then(Value::as_str).map(str::to_owned),
            },
            detail,
        )
    };
    let item = Item::Mcp(McpServer {
        name: name.clone(),
        transport,
        disabled,
        broker: Vec::new(),
    });
    if let Err(error) = item.validate() {
        scan.notes.push(format!(
            "{} in {}: {error}; skipped",
            item.reference(),
            from.display()
        ));
        return;
    }
    let Secretize {
        secrets, deadbolt, ..
    } = secrets;
    scan.found.push(Found {
        source,
        from: from.to_owned(),
        candidate: Candidate::Item(item),
        detail,
        secrets,
        deadbolt,
    });
}

fn mcp_servers(
    source: Source,
    from: &Path,
    servers: Option<&Value>,
    env: &dyn Fn(&str) -> Option<String>,
    scan: &mut Scan,
) {
    if let Some(servers) = servers.and_then(Value::as_object) {
        for (name, entry) in servers {
            mcp_entry(source, from, name, entry, env, scan);
        }
    }
}

/// `---` YAML front matter and the body after it.
fn front_matter(text: &str) -> (serde_json::Map<String, Value>, String) {
    let Some(rest) = text.strip_prefix("---") else {
        return (serde_json::Map::new(), text.to_owned());
    };
    let Some(end) = rest.find("\n---") else {
        return (serde_json::Map::new(), text.to_owned());
    };
    let yaml = &rest[..end];
    let body = rest[end + 4..].trim_start_matches(['\r', '\n']).to_owned();
    let map = serde_norway::from_str::<Value>(yaml)
        .ok()
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    (map, body)
}

fn is_model(model: &str) -> bool {
    model
        .split_once('/')
        .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
}

/// An agent from a markdown file with front matter.
fn agent_file(source: Source, path: &Path, scan: &mut Scan) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    let (front, body) = front_matter(&text);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = item_name(front.get("name").and_then(Value::as_str).unwrap_or(&stem));
    let model = front.get("model").and_then(Value::as_str).map(str::to_owned);
    let mut notes = Vec::new();
    let model = match model {
        Some(model) if is_model(&model) => Some(model),
        Some(model) => {
            notes.push(format!(
                "agent:{name}: model {model:?} isn't a provider/model, so it's left out"
            ));
            None
        }
        None => None,
    };
    let mode = match front.get("mode").and_then(Value::as_str) {
        Some("primary") => AgentMode::Primary,
        Some("all") => AgentMode::All,
        _ => AgentMode::Subagent,
    };
    let item = Item::Agent(Agent {
        name,
        description: front
            .get("description")
            .and_then(Value::as_str)
            .map(str::to_owned),
        prompt: body.trim().to_owned(),
        mode,
        model,
        permissions: None,
    });
    if let Err(error) = item.validate() {
        scan.notes.push(format!("{}: {error}; skipped", path.display()));
        return;
    }
    scan.notes.extend(notes);
    scan.found.push(Found {
        source,
        from: path.to_owned(),
        detail: format!("{} lines of prompt", body.lines().count()),
        candidate: Candidate::Item(item),
        secrets: Vec::new(),
        deadbolt: Vec::new(),
    });
}

fn agents_dir(source: Source, dir: &Path, scan: &mut Scan) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .collect();
    paths.sort();
    for path in paths {
        agent_file(source, &path, scan);
    }
}

/// The files of a skill folder, as relative paths, skipping hidden folders and `node_modules`.
pub fn skill_folder(dir: &Path) -> Result<Vec<LocalFile>, String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<LocalFile>, bytes: &mut u64) -> Result<(), String> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .map_err(|error| error.to_string())?
            .flatten()
            .collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                if name.starts_with('.') || name == "node_modules" {
                    continue;
                }
                walk(root, &path, out, bytes)?;
                continue;
            }
            // A link to a folder is skipped (it could loop); a link to a file is read through.
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if !meta.is_file() || name == ".DS_Store" {
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .map_err(|error| error.to_string())?
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            *bytes += meta.len();
            #[cfg(unix)]
            let executable = {
                use std::os::unix::fs::PermissionsExt;
                meta.permissions().mode() & 0o111 != 0
            };
            #[cfg(not(unix))]
            let executable = false;
            out.push(LocalFile {
                path: rel,
                source: path,
                size: meta.len(),
                executable,
            });
            if out.len() > MAX_FILES || *bytes > MAX_BYTES {
                return Err(format!(
                    "it has more than {MAX_FILES} files or {} MB",
                    MAX_BYTES / 1024 / 1024
                ));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    let mut bytes = 0;
    walk(dir, dir, &mut out, &mut bytes)?;
    Ok(out)
}

fn skills_dir(source: Source, dir: &Path, home: &Path, scan: &mut Scan) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("SKILL.md").is_file())
        .collect();
    dirs.sort();
    for dir in dirs {
        one_skill(source, &dir, home, scan);
    }
}

/// One skill folder, as `ftll loadout add NAME skill DIR` takes it.
pub fn skill_dir(dir: &Path, scan: &mut Scan) {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    one_skill(Source::Claude, dir, &home, scan);
}

/// One agent file, as `ftll loadout add NAME agent FILE` takes it.
pub fn agent_path(path: &Path, scan: &mut Scan) {
    agent_file(Source::Claude, path, scan);
}

fn one_skill(source: Source, dir: &Path, home: &Path, scan: &mut Scan) {
    let dir = dir.to_path_buf();
    {
        let text = std::fs::read_to_string(dir.join("SKILL.md")).unwrap_or_default();
        let (front, _) = front_matter(&text);
        let folder = dir
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = item_name(front.get("name").and_then(Value::as_str).unwrap_or(&folder));
        match skill_folder(&dir) {
            Ok(files) => {
                let bytes: u64 = files.iter().map(|file| file.size).sum();
                scan.found.push(Found {
                    source,
                    from: dir.clone(),
                    detail: format!(
                        "{} file{}, {}",
                        files.len(),
                        if files.len() == 1 { "" } else { "s" },
                        size(bytes)
                    ),
                    candidate: Candidate::Skill {
                        name,
                        description: front
                            .get("description")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        files,
                    },
                    secrets: Vec::new(),
                    deadbolt: Vec::new(),
                });
            }
            Err(error) => scan.notes.push(format!(
                "skill {} ({}): {error}; skipped",
                name,
                tilde(&dir, home)
            )),
        }
    }
}

pub fn size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0)
    }
}

fn rule_file(source: Source, path: &Path, name: &str, scan: &mut Scan) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return;
    };
    if text.trim().is_empty() {
        return;
    }
    let item = Item::Rule(Rule {
        name: name.to_owned(),
        text,
    });
    if let Err(error) = item.validate() {
        scan.notes.push(format!("{}: {error}; skipped", path.display()));
        return;
    }
    let lines = match &item {
        Item::Rule(rule) => rule.text.lines().count(),
        _ => 0,
    };
    scan.found.push(Found {
        source,
        from: path.to_owned(),
        detail: format!("{lines} lines"),
        candidate: Candidate::Item(item),
        secrets: Vec::new(),
        deadbolt: Vec::new(),
    });
}

fn claude(home: &Path, project: &Path, env: &dyn Fn(&str) -> Option<String>, scan: &mut Scan) {
    let source = Source::Claude;
    skills_dir(source, &home.join(".claude/skills"), home, scan);
    agents_dir(source, &home.join(".claude/agents"), scan);
    let config = home.join(".claude.json");
    if let Some(json) = read_json(&config) {
        mcp_servers(source, &config, json.get("mcpServers"), env, scan);
        let key = project.display().to_string();
        if let Some(local) = json.get("projects").and_then(|projects| projects.get(&key)) {
            mcp_servers(source, &config, local.get("mcpServers"), env, scan);
        }
    }
    for settings in [
        home.join(".claude/settings.json"),
        home.join(".claude/settings.local.json"),
    ] {
        if let Some(json) = read_json(&settings) {
            mcp_servers(source, &settings, json.get("mcpServers"), env, scan);
        }
    }
    let shared = project.join(".mcp.json");
    if let Some(json) = read_json(&shared) {
        mcp_servers(source, &shared, json.get("mcpServers"), env, scan);
    }
    rule_file(source, &home.join(".claude/CLAUDE.md"), "claude-md", scan);
}

fn opencode(home: &Path, env: &dyn Fn(&str) -> Option<String>, scan: &mut Scan) {
    let source = Source::OpenCode;
    let dir = home.join(".config/opencode");
    for file in ["opencode.json", "opencode.jsonc", "config.json"] {
        let path = dir.join(file);
        let Some(json) = read_json(&path) else { continue };
        if let Some(mcp) = json.get("mcp").and_then(Value::as_object) {
            // OpenCode 2 keeps servers under `servers`; 1.x put them straight under `mcp`.
            let servers = match mcp.get("servers") {
                Some(servers) => servers.clone(),
                None => Value::Object(
                    mcp.iter()
                        .filter(|(key, value)| value.is_object() && key.as_str() != "timeout")
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect(),
                ),
            };
            mcp_servers(source, &path, Some(&servers), env, scan);
        }
        for key in ["agent", "agents"] {
            let Some(agents) = json.get(key).and_then(Value::as_object) else {
                continue;
            };
            for (name, agent) in agents {
                let prompt = agent
                    .get("system")
                    .or_else(|| agent.get("prompt"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if prompt.is_empty() {
                    continue;
                }
                let item = Item::Agent(Agent {
                    name: item_name(name),
                    description: agent
                        .get("description")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    prompt: prompt.to_owned(),
                    mode: match agent.get("mode").and_then(Value::as_str) {
                        Some("primary") => AgentMode::Primary,
                        Some("all") => AgentMode::All,
                        _ => AgentMode::Subagent,
                    },
                    model: agent
                        .get("model")
                        .and_then(Value::as_str)
                        .filter(|model| is_model(model))
                        .map(str::to_owned),
                    permissions: None,
                });
                if item.validate().is_ok() {
                    scan.found.push(Found {
                        source,
                        from: path.clone(),
                        detail: format!("{} lines of prompt", prompt.lines().count()),
                        candidate: Candidate::Item(item),
                        secrets: Vec::new(),
                        deadbolt: Vec::new(),
                    });
                }
            }
        }
        for instruction in strings(json.get("instructions").unwrap_or(&Value::Null)) {
            let path = if instruction.starts_with('/') {
                PathBuf::from(&instruction)
            } else {
                dir.join(&instruction)
            };
            if path.is_file() {
                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                rule_file(source, &path, &item_name(&format!("opencode-{stem}")), scan);
            } else {
                scan.notes.push(format!(
                    "OpenCode instruction {instruction:?} isn't a file here (globs and URLs aren't imported)"
                ));
            }
        }
    }
    for agents in ["agent", "agents"] {
        agents_dir(source, &dir.join(agents), scan);
    }
    for skills in ["skill", "skills"] {
        skills_dir(source, &dir.join(skills), home, scan);
    }
    rule_file(source, &dir.join("AGENTS.md"), "opencode-agents-md", scan);
}

fn codex(home: &Path, env: &dyn Fn(&str) -> Option<String>, scan: &mut Scan) {
    let source = Source::Codex;
    let path = home.join(".codex/config.toml");
    if let Ok(text) = std::fs::read_to_string(&path) {
        match text.parse::<toml::Table>() {
            Ok(table) => {
                if let Some(servers) = table.get("mcp_servers").and_then(toml::Value::as_table) {
                    for (name, server) in servers {
                        let Ok(mut entry) = serde_json::to_value(server) else {
                            continue;
                        };
                        // Codex names its bearer token by variable and its headers `http_headers`.
                        if let Some(variable) = entry.get("bearer_token_env_var").and_then(Value::as_str) {
                            let header = format!("Bearer ${{{variable}}}");
                            entry["headers"] = serde_json::json!({ "Authorization": header });
                        }
                        if let Some(headers) = entry.get("http_headers").cloned() {
                            let merged = entry
                                .get("headers")
                                .and_then(Value::as_object)
                                .cloned()
                                .unwrap_or_default()
                                .into_iter()
                                .chain(headers.as_object().cloned().unwrap_or_default())
                                .collect();
                            entry["headers"] = Value::Object(merged);
                        }
                        if entry.get("enabled") == Some(&Value::Bool(false)) {
                            entry["disabled"] = Value::Bool(true);
                        }
                        mcp_entry(source, &path, name, &entry, env, scan);
                    }
                }
            }
            Err(error) => scan.notes.push(format!("{}: {error}", tilde(&path, home))),
        }
    }
    skills_dir(source, &home.join(".codex/skills"), home, scan);
    rule_file(source, &home.join(".codex/AGENTS.md"), "codex-agents-md", scan);
}

fn cursor(home: &Path, project: &Path, env: &dyn Fn(&str) -> Option<String>, scan: &mut Scan) {
    let source = Source::Cursor;
    for path in [project.join(".cursor/mcp.json"), home.join(".cursor/mcp.json")] {
        if let Some(json) = read_json(&path) {
            mcp_servers(source, &path, json.get("mcpServers"), env, scan);
        }
    }
}

// Writing an import

/// Where an import writes: the commander, over a link or in process.
pub trait Sink {
    fn call(&self, command: config::Command) -> impl Future<Output = Result<config::Reply, String>> + Send;
    fn put_blob(&self, bytes: Vec<u8>) -> impl Future<Output = Result<BlobId, String>> + Send;
}

/// What [`apply`] wrote.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    pub rev: config::Rev,
    pub items: Vec<String>,
    pub stored: Vec<String>,
    pub unset: Vec<String>,
}

/// Copies `found` into the loadout `name` on the commander (made if it isn't there, an item of the
/// same reference replaced), with each secret's value when `copy_secrets` and one was found.
/// Secrets go first, so the loadout never names one the commander can't fill.
pub async fn apply<S: Sink>(
    sink: &S,
    found: &[&Found],
    name: &str,
    copy_secrets: bool,
) -> Result<Applied, String> {
    let secrets: BTreeMap<String, &FoundSecret> = found
        .iter()
        .flat_map(|found| &found.secrets)
        .map(|secret| (secret.name.clone(), secret))
        .collect();
    let (mut stored, mut unset) = (Vec::new(), Vec::new());
    for (secret, found) in &secrets {
        match (&found.value, copy_secrets) {
            (Some(value), true) => {
                sink.call(config::Command::SecretSet {
                    name: secret.clone(),
                    value: config::SecretValue(value.clone()),
                })
                .await?;
                stored.push(secret.clone());
            }
            _ => unset.push(secret.clone()),
        }
    }
    let mut items = Vec::new();
    for found in found {
        items.push(match &found.candidate {
            // MCP catalog: a server goes in the catalog, the loadout names it.
            Candidate::Item(Item::Mcp(server)) => {
                let name = server.name.clone();
                sink.call(config::Command::McpPut {
                    server: server.clone(),
                    expect: config::Expect::Any,
                })
                .await?;
                Item::McpRef(config::McpRef { name })
            }
            Candidate::Item(item) => item.clone(),
            Candidate::Skill {
                name,
                description,
                files,
            } => {
                let mut stored = Vec::new();
                for file in files {
                    let bytes = tokio::fs::read(&file.source)
                        .await
                        .map_err(|error| format!("{}: {error}", file.source.display()))?;
                    let size = bytes.len() as u64;
                    let blob = sink.put_blob(bytes).await?;
                    stored.push(config::SkillFile {
                        path: file.path.clone(),
                        blob,
                        size,
                        executable: file.executable,
                    });
                }
                Item::Skill(config::Skill {
                    name: name.clone(),
                    description: description.clone(),
                    files: stored,
                })
            }
        });
    }
    let existing = match sink
        .call(config::Command::LoadoutGet {
            name: name.to_owned(),
        })
        .await
    {
        Ok(config::Reply::Loadout { saved }) => Some(*saved),
        _ => None,
    };
    let (mut loadout, expect) = match existing {
        Some(saved) => (
            saved.loadout,
            config::Expect::At {
                revision: saved.revision,
            },
        ),
        None => {
            let mut loadout = config::Loadout::new(name.to_owned());
            loadout.description = "Copied from this machine's agent setups by ftll loadout import".into();
            (loadout, config::Expect::New)
        }
    };
    let references: Vec<String> = items.iter().map(Item::reference).collect();
    for item in items {
        let reference = item.reference();
        match loadout
            .items
            .iter_mut()
            .find(|known| known.reference() == reference)
        {
            Some(known) => *known = item,
            None => loadout.items.push(item),
        }
    }
    match sink.call(config::Command::LoadoutPut { loadout, expect }).await? {
        config::Reply::Changed { rev, .. } => Ok(Applied {
            rev,
            items: references,
            stored,
            unset,
        }),
        reply => Err(format!("the construct answered {reply:?}")),
    }
}
