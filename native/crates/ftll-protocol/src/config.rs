//! Loadouts: the agent config a commander owns and pushes to every satellite. See
//! `docs/COMMANDER.md` §2.6.
//!
//! - An **item** is one piece of agent tooling: an MCP server, a skill (a folder with `SKILL.md`,
//!   its files stored as blobs), an agent profile, a rule (an `AGENTS.md` fragment), or a setting
//!   (the default model or agent; permissions are FTLL's approvals' to decide). Its **reference**
//!   is `kind:name`, such as `mcp:github`.
//! - A **loadout** is a named bundle of items. It may `extend` others, taking their items first,
//!   narrowed by `include` and `exclude` patterns, with its own items winning.
//! - An **assignment** applies a loadout globally, to one project, or to one machine. A machine's
//!   effective set is resolved from its global, then project, then machine assignments, each
//!   reference kept once and the closer scope winning.
//! - **Secrets** live once on the commander, encrypted, and are referenced from an MCP server's
//!   environment and headers as `secret:NAME` (the whole value) or `{secret:NAME}` (inside one).
//!   Values never appear in a loadout, an event or a log.
//! - Every change makes a new **revision** ([`Rev`]). The commander pushes each satellite its
//!   **bundle** ([`Bundle`]) with `config.apply`; the satellite answers with what it applied, so
//!   a machine whose applied hash differs from its bundle's has drifted.
//!
//! Wire names are dotted under `config.`.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{MachineId, ProjectId};
use crate::lane::BlobId;

/// The longest name a loadout, item or secret may have.
pub const MAX_NAME: usize = 64;
/// The most items one loadout may hold.
pub const MAX_ITEMS: usize = 512;
/// The most loadouts a commander keeps.
pub const MAX_LOADOUTS: usize = 512;
/// The most loadouts one may extend, and the deepest an extends chain may go.
pub const MAX_EXTENDS: usize = 32;
/// The most include or exclude patterns a loadout may have.
pub const MAX_PATTERNS: usize = 128;
/// The most bytes of text a rule, agent prompt or description may take.
pub const MAX_TEXT: usize = 256 * 1024;
/// The most files one skill may have, and the most bytes they may take together.
pub const MAX_SKILL_FILES: usize = 1024;
pub const MAX_SKILL_BYTES: u64 = 64 * 1024 * 1024;
/// The most bytes a skill file's path may take.
pub const MAX_PATH: usize = 512;
/// The most arguments, environment variables or headers an MCP server may have, and the longest
/// each may be.
pub const MAX_ENTRIES: usize = 128;
pub const MAX_VALUE: usize = 16 * 1024;
/// The most bytes a secret's value may take.
pub const MAX_SECRET: usize = 64 * 1024;
/// The most secrets a commander keeps.
pub const MAX_SECRETS: usize = 1024;
/// The settings a loadout may set: OpenCode's default model and default agent. Permission rules
/// are not among them: FTLL's approvals decide every permission, and rules handed to OpenCode
/// could loosen what they enforce.
pub const SETTINGS: [&str; 2] = ["model", "default_agent"];

/// A config revision: every change to loadouts, assignments or secrets makes the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Rev(pub u64);

impl std::fmt::Display for Rev {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "r{}", self.0)
    }
}

// Items

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Mcp,
    Skill,
    Agent,
    Rule,
    Setting,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Mcp, Kind::Skill, Kind::Agent, Kind::Rule, Kind::Setting];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Mcp => "mcp",
            Kind::Skill => "skill",
            Kind::Agent => "agent",
            Kind::Rule => "rule",
            Kind::Setting => "setting",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == text)
    }
}

impl std::fmt::Display for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// One piece of agent tooling.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    Mcp(McpServer),
    Skill(Skill),
    Agent(Agent),
    Rule(Rule),
    Setting(Setting),
    // MCP catalog
    /// An MCP server kept once in the commander's catalog, by name. Its reference is `mcp:<name>`,
    /// the same as an inline server's, so the two override each other like any item. The commander
    /// puts the catalog's definition in its place in every bundle: satellites never see a
    /// reference.
    McpRef(McpRef),
}

/// A catalog entry's name, as a loadout item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpRef {
    pub name: String,
}

/// An MCP server in the commander's catalog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Catalogued {
    pub server: McpServer,
    /// The revision that last changed it.
    pub revision: Rev,
    pub updated_at: Millis,
    /// Loadouts that reference it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_by: Vec<String>,
}

impl Item {
    pub fn kind(&self) -> Kind {
        match self {
            Item::Mcp(_) => Kind::Mcp,
            Item::Skill(_) => Kind::Skill,
            Item::Agent(_) => Kind::Agent,
            Item::Rule(_) => Kind::Rule,
            Item::Setting(_) => Kind::Setting,
            Item::McpRef(_) => Kind::Mcp,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Item::Mcp(item) => &item.name,
            Item::Skill(item) => &item.name,
            Item::Agent(item) => &item.name,
            Item::Rule(item) => &item.name,
            Item::Setting(item) => &item.name,
            Item::McpRef(item) => &item.name,
        }
    }

    /// `kind:name`: what makes two items the same item.
    pub fn reference(&self) -> String {
        format!("{}:{}", self.kind(), self.name())
    }

    /// Every secret this item names, in its environment and headers.
    pub fn secrets(&self) -> BTreeSet<SecretRef> {
        let mut found = BTreeSet::new();
        if let Item::Mcp(server) = self {
            for value in server.values() {
                found.extend(secret_refs(value));
            }
            for route in &server.broker {
                found.insert(SecretRef::Deadbolt(route.token.clone()));
            }
        }
        found
    }

    /// Whether this item is well formed. Says what's wrong in a sentence.
    pub fn validate(&self) -> Result<(), String> {
        let reference = self.reference();
        let wrong = |what: String| Err(format!("{reference}: {what}"));
        match self {
            Item::Mcp(server) => {
                check_name("an MCP server", &server.name)?;
                match &server.transport {
                    Transport::Local { command, env, cwd } => {
                        if command.is_empty() || command[0].trim().is_empty() {
                            return wrong("a local MCP server needs a command".into());
                        }
                        if command.len() > MAX_ENTRIES || env.len() > MAX_ENTRIES {
                            return wrong(format!(
                                "at most {MAX_ENTRIES} arguments and {MAX_ENTRIES} variables"
                            ));
                        }
                        for key in env.keys() {
                            check_variable(key).or_else(wrong)?;
                        }
                        if cwd.as_ref().is_some_and(|cwd| cwd.len() > MAX_VALUE) {
                            return wrong("the working folder is too long".into());
                        }
                    }
                    Transport::Remote { url, headers } => {
                        if !(url.starts_with("https://") || url.starts_with("http://")) {
                            return wrong(format!("{url:?} is not an http or https URL"));
                        }
                        if headers.len() > MAX_ENTRIES {
                            return wrong(format!("at most {MAX_ENTRIES} headers"));
                        }
                        for key in headers.keys() {
                            let token = !key.is_empty()
                                && key.len() <= MAX_NAME
                                && key
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
                            if !token {
                                return wrong(format!("{key:?} is not a header name"));
                            }
                        }
                    }
                    // Executor
                    Transport::Executor => {}
                }
                // Deadbolt
                if !server.broker.is_empty() && !matches!(server.transport, Transport::Local { .. }) {
                    return wrong(
                        "deadbolt's broker wraps a local server's command; a remote server can't use it"
                            .into(),
                    );
                }
                if server.broker.len() > MAX_ENTRIES {
                    return wrong(format!("at most {MAX_ENTRIES} broker routes"));
                }
                for route in &server.broker {
                    route.validate().or_else(wrong)?;
                }
                for value in server.values() {
                    if value.len() > MAX_VALUE {
                        return wrong(format!("a value is longer than {MAX_VALUE} bytes"));
                    }
                    if value.contains('\n') || value.contains('\0') {
                        return wrong("values are one line".into());
                    }
                    if let Some(name) = secret_names_malformed(value).first() {
                        return wrong(format!("{name:?} is not a secret name"));
                    }
                }
                Ok(())
            }
            Item::Skill(skill) => {
                check_name("a skill", &skill.name)?;
                if skill.files.len() > MAX_SKILL_FILES {
                    return wrong(format!("a skill has at most {MAX_SKILL_FILES} files"));
                }
                let mut seen = BTreeSet::new();
                let mut total = 0u64;
                for file in &skill.files {
                    check_path(&file.path).or_else(wrong)?;
                    if !seen.insert(file.path.as_str()) {
                        return wrong(format!("{} is listed twice", file.path));
                    }
                    total = total.saturating_add(file.size);
                }
                if !seen.contains("SKILL.md") {
                    return wrong("a skill needs a SKILL.md".into());
                }
                if total > MAX_SKILL_BYTES {
                    return wrong(format!("a skill's files take at most {MAX_SKILL_BYTES} bytes"));
                }
                text(skill.description.as_deref().unwrap_or_default()).or_else(wrong)
            }
            Item::Agent(agent) => {
                check_name("an agent", &agent.name)?;
                text(&agent.prompt).or_else(wrong)?;
                text(agent.description.as_deref().unwrap_or_default()).or_else(wrong)?;
                if let Some(model) = &agent.model
                    && !is_model(model)
                {
                    return wrong(format!("{model:?} is not a provider/model"));
                }
                if agent.permissions.is_some() {
                    return wrong(
                        "an agent can't carry permission rules: FTLL's approvals decide every permission"
                            .into(),
                    );
                }
                Ok(())
            }
            Item::Rule(rule) => {
                check_name("a rule", &rule.name)?;
                text(&rule.text).or_else(wrong)
            }
            Item::McpRef(reference) => check_name("an MCP server", &reference.name),
            Item::Setting(setting) => {
                if setting.name == "permissions" {
                    return wrong(
                        "permission defaults are FTLL's approvals' to decide, not a loadout's".into(),
                    );
                }
                if !SETTINGS.contains(&setting.name.as_str()) {
                    return wrong(format!("settings are {}", SETTINGS.join(", ")));
                }
                match (setting.name.as_str(), &setting.value) {
                    ("model", serde_json::Value::String(model)) if is_model(model) => Ok(()),
                    ("model", _) => wrong("the model is a \"provider/model\" string".into()),
                    ("default_agent", serde_json::Value::String(agent))
                        if check_name("an agent", agent).is_ok() =>
                    {
                        Ok(())
                    }
                    _ => wrong("the default agent is an agent's name".into()),
                }
            }
        }
    }
}

/// An MCP server agents may use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpServer {
    pub name: String,
    #[serde(flatten)]
    pub transport: Transport,
    /// Listed but not started.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    // Deadbolt
    /// For a local server: deadbolt's brokered mode. The server gets a placeholder key and a
    /// loopback base URL; deadbolt swaps the real credential in on the way to the API, so neither
    /// the server nor the agent ever holds it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub broker: Vec<Route>,
}

/// One `deadbolt run --broker --route`: requests to the loopback URL in `base_env` go to `url`,
/// with the token from `token` swapped in for the placeholder in `env`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Route {
    /// The route's alias, the first path segment on the broker.
    pub alias: String,
    /// The API's base URL: `https`, or `http` on a loopback host.
    pub url: String,
    /// `deadbolt://[vault/]item/field` of the token.
    pub token: String,
    /// The variable holding the placeholder the server sends.
    pub env: String,
    /// A header to carry the token in (such as `x-api-key`) instead of `Authorization: Bearer`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<String>,
    /// The variable holding the broker's URL for the route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_env: Option<String>,
    /// Methods allowed; deadbolt's default set when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub methods: Vec<String>,
    /// Path prefixes allowed; any path when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prefixes: Vec<String>,
}

impl Route {
    /// As `deadbolt run --route` takes it: `ALIAS=URL,KEY=VALUE,…`.
    pub fn spec(&self) -> String {
        let mut spec = format!("{}={}", self.alias, self.url);
        match &self.header {
            Some(header) => spec.push_str(&format!(",header={header},bearer={}", self.token)),
            None => spec.push_str(&format!(",bearer={}", self.token)),
        }
        spec.push_str(&format!(",env={}", self.env));
        if let Some(base) = &self.base_env {
            spec.push_str(&format!(",base-env={base}"));
        }
        for method in &self.methods {
            spec.push_str(&format!(",method={method}"));
        }
        for prefix in &self.prefixes {
            spec.push_str(&format!(",prefix={prefix}"));
        }
        spec
    }

    /// Reads `ALIAS=URL,bearer=REF,env=NAME[,header=H][,base-env=NAME][,method=M]…[,prefix=P]…`.
    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut parts = spec.split(',');
        let (alias, url) = parts
            .next()
            .and_then(|first| first.split_once('='))
            .ok_or_else(|| format!("{spec:?} doesn't start with ALIAS=URL"))?;
        let mut route = Route {
            alias: alias.to_owned(),
            url: url.to_owned(),
            token: String::new(),
            env: String::new(),
            header: None,
            base_env: None,
            methods: Vec::new(),
            prefixes: Vec::new(),
        };
        for part in parts {
            let (key, value) = part
                .split_once('=')
                .ok_or_else(|| format!("{part:?} isn't KEY=VALUE"))?;
            match key {
                "bearer" | "token" => route.token = value.to_owned(),
                "env" => route.env = value.to_owned(),
                "header" => route.header = Some(value.to_owned()),
                "base-env" => route.base_env = Some(value.to_owned()),
                "method" => route.methods.push(value.to_owned()),
                "prefix" => route.prefixes.push(value.to_owned()),
                other => return Err(format!("FTLL doesn't take the route key {other:?} yet")),
            }
        }
        route.validate()?;
        Ok(route)
    }

    pub fn validate(&self) -> Result<(), String> {
        let alias = !self.alias.is_empty()
            && self.alias.len() <= MAX_NAME
            && self
                .alias
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
        if !alias {
            return Err(format!("{:?} can't be a route's alias", self.alias));
        }
        let loopback = ["http://127.0.0.1", "http://localhost", "http://[::1]"]
            .iter()
            .any(|prefix| self.url.starts_with(prefix));
        if !(self.url.starts_with("https://") || loopback) || self.url.contains(',') {
            return Err(format!(
                "route {}: {:?} must be https (http only on loopback)",
                self.alias, self.url
            ));
        }
        if !is_deadbolt_ref(&self.token) {
            return Err(format!(
                "route {}: the token must be a deadbolt://[vault/]item/field reference",
                self.alias
            ));
        }
        for variable in std::iter::once(&self.env).chain(&self.base_env) {
            if !is_secret_name(variable) {
                return Err(format!(
                    "route {}: {variable:?} isn't a variable name",
                    self.alias
                ));
            }
        }
        let plain =
            |value: &String| !value.is_empty() && !value.contains([',', '=']) && value.len() <= MAX_VALUE;
        if !self
            .header
            .iter()
            .chain(&self.methods)
            .chain(&self.prefixes)
            .all(plain)
        {
            return Err(format!(
                "route {}: a header, method or prefix holds ',' or '='",
                self.alias
            ));
        }
        Ok(())
    }
}

impl McpServer {
    /// Every value that may name a secret: environment values and headers.
    pub fn values(&self) -> impl Iterator<Item = &String> {
        let (env, headers) = match &self.transport {
            Transport::Local { env, .. } => (Some(env), None),
            Transport::Remote { headers, .. } => (None, Some(headers)),
            Transport::Executor => (None, None),
        };
        env.into_iter()
            .flat_map(|env| env.values())
            .chain(headers.into_iter().flat_map(|headers| headers.values()))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Transport {
    /// A command the agent backend starts, speaking MCP on its stdin and stdout.
    Local {
        command: Vec<String>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        env: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
    },
    /// A server reached over HTTP.
    Remote {
        url: String,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        headers: BTreeMap<String, String>,
    },
    // Executor
    /// The commander's Executor, reached through the satellite's tunnel (`crate::executor`). The
    /// built-in loadout `executor` holds the one item of this kind; the satellite fills in its
    /// endpoint.
    Executor,
}

/// A skill: a folder with `SKILL.md` and any files beside it, each stored as a blob.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Skill {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub files: Vec<SkillFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SkillFile {
    /// Relative to the skill's folder, with `/` between parts.
    pub path: String,
    pub blob: BlobId,
    pub size: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub executable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentMode {
    /// Called by another agent.
    #[default]
    Subagent,
    /// Picked by the user.
    Primary,
    All,
}

/// An agent profile: a prompt, and optionally a model and permission rules of its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub prompt: String,
    #[serde(default)]
    pub mode: AgentMode,
    /// `provider/model`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Refused: FTLL's approvals decide every permission. Kept so an older loadout still reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<serde_json::Value>,
}

/// Instructions every agent reads, as an `AGENTS.md` fragment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub name: String,
    pub text: String,
}

/// One agent setting: `model` (`provider/model`) or `default_agent` (a name).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Setting {
    pub name: String,
    pub value: serde_json::Value,
}

// Secret references

/// A secret an item names. The commander resolves `secret:NAME` from its own store; a
/// `deadbolt://` reference is resolved by each satellite from its own vault.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "store", content = "name", rename_all = "snake_case")]
pub enum SecretRef {
    /// In the commander's encrypted store.
    Ftll(String),
    /// `deadbolt://[vault/]item/field`, whole.
    Deadbolt(String),
}

impl SecretRef {
    /// As it is written in a value.
    pub fn written(&self) -> String {
        match self {
            SecretRef::Ftll(name) => format!("secret:{name}"),
            SecretRef::Deadbolt(reference) => reference.clone(),
        }
    }
}

impl std::fmt::Display for SecretRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.written())
    }
}

/// Whether `name` may name a secret: a letter or `_`, then letters, digits and `_`.
pub fn is_secret_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Whether `reference` is a well-formed `deadbolt://[vault/]item/field`.
pub fn is_deadbolt_ref(reference: &str) -> bool {
    let Some(path) = reference.strip_prefix(DEADBOLT) else {
        return false;
    };
    let parts: Vec<&str> = path.split('/').collect();
    (2..=3).contains(&parts.len())
        && reference.len() <= MAX_VALUE
        && parts.iter().all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && part.chars().all(|c| c.is_alphanumeric() || " ._-@+".contains(c))
        })
}

/// The scheme of deadbolt references.
pub const DEADBOLT: &str = "deadbolt://";

/// A part of a value: literal text, or a secret to put there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part<'a> {
    Text(&'a str),
    Secret(SecretRef),
}

/// `value` split into text and secrets. A value that is exactly `secret:NAME` or a deadbolt
/// reference is that secret; inside a longer value, `{secret:NAME}` and `{deadbolt://…}` are.
/// Anything else is text, so a value merely mentioning "secret:" stays as written.
pub fn parts(value: &str) -> Vec<Part<'_>> {
    if let Some(name) = value.strip_prefix("secret:")
        && is_secret_name(name)
    {
        return vec![Part::Secret(SecretRef::Ftll(name.to_owned()))];
    }
    if is_deadbolt_ref(value) {
        return vec![Part::Secret(SecretRef::Deadbolt(value.to_owned()))];
    }
    let mut out = Vec::new();
    let mut rest = value;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        let inner = &rest[open + 1..open + close];
        let secret = match inner.strip_prefix("secret:") {
            Some(name) if is_secret_name(name) => Some(SecretRef::Ftll(name.to_owned())),
            _ if is_deadbolt_ref(inner) => Some(SecretRef::Deadbolt(inner.to_owned())),
            _ => None,
        };
        match secret {
            Some(secret) => {
                if open > 0 {
                    out.push(Part::Text(&rest[..open]));
                }
                out.push(Part::Secret(secret));
            }
            None => out.push(Part::Text(&rest[..open + close + 1])),
        }
        rest = &rest[open + close + 1..];
    }
    if !rest.is_empty() {
        out.push(Part::Text(rest));
    }
    out
}

/// The secrets `value` names.
pub fn secret_refs(value: &str) -> impl Iterator<Item = SecretRef> + '_ {
    parts(value).into_iter().filter_map(|part| match part {
        Part::Secret(secret) => Some(secret),
        Part::Text(_) => None,
    })
}

/// Names in `{secret:…}` that aren't secret names, so a typo fails instead of going out as text.
fn secret_names_malformed(value: &str) -> Vec<String> {
    let mut bad = Vec::new();
    if let Some(name) = value.strip_prefix("secret:")
        && !name.contains(char::is_whitespace)
        && !is_secret_name(name)
    {
        bad.push(name.to_owned());
    }
    let mut rest = value;
    while let Some(open) = rest.find("{secret:") {
        let after = &rest[open + "{secret:".len()..];
        match after.find('}') {
            Some(close) if !is_secret_name(&after[..close]) => bad.push(after[..close].to_owned()),
            Some(_) => {}
            None => bad.push(after.to_owned()),
        }
        rest = after;
    }
    bad
}

// Loadouts

/// A named bundle of items.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Loadout {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Loadouts whose items this one starts from, in order; a later one wins over an earlier one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extends: Vec<String>,
    /// When set, only inherited items matching one of these patterns are kept: `kind:name`,
    /// `kind:*`, a bare name, with `*` matching any run of characters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub include: Vec<String>,
    /// Inherited items matching one of these patterns are dropped.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
    /// This loadout's own items, which win over inherited ones with the same reference.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,
}

impl Loadout {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: String::new(),
            extends: Vec::new(),
            include: Vec::new(),
            exclude: Vec::new(),
            items: Vec::new(),
        }
    }

    /// Whether this loadout is well formed on its own (whether what it extends exists, and
    /// cycles, need the others: the commander checks those).
    pub fn validate(&self) -> Result<(), String> {
        check_name("a loadout", &self.name)?;
        text(&self.description)?;
        if self.items.len() > MAX_ITEMS {
            return Err(format!("{}: at most {MAX_ITEMS} items", self.name));
        }
        if self.extends.len() > MAX_EXTENDS {
            return Err(format!(
                "{}: it extends at most {MAX_EXTENDS} loadouts",
                self.name
            ));
        }
        if self.include.len() > MAX_PATTERNS || self.exclude.len() > MAX_PATTERNS {
            return Err(format!("{}: at most {MAX_PATTERNS} patterns", self.name));
        }
        for parent in &self.extends {
            check_name("a loadout", parent)?;
            if *parent == self.name {
                return Err(format!("{} can't extend itself", self.name));
            }
        }
        for pattern in self.include.iter().chain(&self.exclude) {
            if pattern.is_empty() || pattern.len() > MAX_NAME * 2 {
                return Err(format!("{}: {pattern:?} is not a pattern", self.name));
            }
        }
        let mut seen = BTreeSet::new();
        for item in &self.items {
            item.validate()?;
            if !seen.insert(item.reference()) {
                return Err(format!("{}: {} is in it twice", self.name, item.reference()));
            }
        }
        Ok(())
    }

    /// The item with `reference` (`kind:name`), if this loadout has it.
    pub fn item(&self, reference: &str) -> Option<&Item> {
        self.items.iter().find(|item| item.reference() == reference)
    }
}

/// Whether `pattern` matches the item with `reference` (`kind:name`): a pattern with a `:` is
/// matched against the reference, one without against the name; `*` matches any run.
pub fn matches(pattern: &str, reference: &str) -> bool {
    let target = if pattern.contains(':') {
        reference
    } else {
        reference.split_once(':').map_or(reference, |(_, name)| name)
    };
    glob(pattern.as_bytes(), target.as_bytes())
}

fn glob(pattern: &[u8], text: &[u8]) -> bool {
    match pattern.split_first() {
        None => text.is_empty(),
        Some((b'*', rest)) => (0..=text.len()).any(|skip| glob(rest, &text[skip..])),
        Some((first, rest)) => text
            .split_first()
            .is_some_and(|(head, tail)| head == first && glob(rest, tail)),
    }
}

/// A loadout as the commander keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub loadout: Loadout,
    /// The revision that last changed it.
    pub revision: Rev,
    pub updated_at: Millis,
    /// Where it is assigned.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assigned: Vec<Scope>,
}

/// One line of `config.loadout_list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extends: Vec<String>,
    /// Its own items, by kind.
    pub items: BTreeMap<Kind, u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assigned: Vec<Scope>,
    pub revision: Rev,
}

/// Where a loadout applies.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum Scope {
    /// Every machine.
    Global,
    /// Every machine holding a checkout of the project.
    Project { project: ProjectId },
    /// One machine.
    Machine { machine: MachineId },
}

impl Scope {
    /// Lower applies first, so higher (closer) wins.
    pub fn rank(&self) -> u8 {
        match self {
            Scope::Global => 0,
            Scope::Project { .. } => 1,
            Scope::Machine { .. } => 2,
        }
    }
}

impl std::fmt::Display for Scope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Scope::Global => f.write_str("global"),
            Scope::Project { project } => write!(f, "project {project}"),
            Scope::Machine { machine } => write!(f, "machine {machine}"),
        }
    }
}

/// A loadout applied somewhere.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Assignment {
    pub loadout: String,
    #[serde(flatten)]
    pub scope: Scope,
}

/// What a `config.loadout_put` expects of the loadout it replaces, so two edits can't overwrite
/// each other unseen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "expect", rename_all = "snake_case")]
pub enum Expect {
    /// It must not exist yet.
    New,
    /// It must be at this revision still.
    At { revision: Rev },
    /// Whatever is there.
    #[default]
    Any,
}

// Resolution

/// An effective item and where it came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resolved {
    pub item: Item,
    /// The loadout whose assignment brought it, and the one that defined it (the same, or one
    /// it extends).
    pub loadout: String,
    pub defined_in: String,
    pub scope: Scope,
}

/// A machine's (or a preview's) effective set.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Effective {
    pub items: Vec<Resolved>,
    /// Assignments that applied, in the order they did.
    pub applied: Vec<Assignment>,
    /// Items a closer scope or a later loadout replaced, as sentences.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overridden: Vec<String>,
    /// Secrets the items name that the commander doesn't have.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing_secrets: Vec<String>,
}

// Bundles: commander to satellite

/// Secret values, by name, on their way to a satellite. Never logged, never stored.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secrets(pub BTreeMap<String, SecretValue>);

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.0.keys()).finish()
    }
}

/// A secret's value. Its debug output hides it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretValue(pub String);

impl SecretValue {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SecretValue({} bytes)", self.0.len())
    }
}

/// What a satellite should run: its effective items, and the values of the commander's secrets
/// they name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bundle {
    pub rev: Rev,
    /// SHA-256 of the items and the versions of the secrets they name: equal hashes, same config.
    pub hash: String,
    pub items: Vec<Item>,
    #[serde(default)]
    pub secrets: Secrets,
    /// Apply even if this hash is already applied, rewriting every file (`ftll loadout sync`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub force: bool,
    // Settings and providers
    /// The commander settings this machine runs with; `hash` covers them.
    #[serde(default, skip_serializing_if = "crate::settings::MachineSettings::is_empty")]
    pub settings: crate::settings::MachineSettings,
}

/// How a satellite's agent backend took a bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Took {
    /// OpenCode picked the change up while running.
    Live,
    /// OpenCode was restarted, while idle, to take new secret values.
    Restarted,
    /// OpenCode restarts once the runs going now finish; new runs wait for it.
    RestartWaiting { runs: u32 },
    /// The machine runs no agent backend; the files are in place for when it does.
    NoBackend,
}

/// A machine's config, as `ftll loadout status` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MachineState {
    pub machine: MachineId,
    pub online: bool,
    /// The revision and hash this machine should run.
    pub wanted: Rev,
    pub wanted_hash: String,
    /// What it last said it applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied: Option<Rev>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub took: Option<Took>,
    /// How its deadbolt answered, when its set uses deadbolt references.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadbolt: Option<String>,
    pub in_sync: bool,
    /// Its last failure to apply, while it hasn't applied since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_at: Option<Millis>,
    /// Items in its set, by kind.
    pub items: BTreeMap<Kind, u32>,
}

/// A secret the commander keeps, without its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretInfo {
    pub name: String,
    pub created_at: Millis,
    pub updated_at: Millis,
    /// Loadouts whose items name it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub used_by: Vec<String>,
}

// Commands, replies, events

/// Config commands. A client sends them to its commander, except [`Command::Apply`], which only
/// a commander sends its satellite. Reading needs `read`; changing anything needs `admin`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    #[serde(rename = "config.loadout_list")]
    LoadoutList,
    #[serde(rename = "config.loadout_get")]
    LoadoutGet { name: String },
    /// Create or replace a loadout. Skill files must already be on the commander (`blob.put`).
    #[serde(rename = "config.loadout_put")]
    LoadoutPut {
        loadout: Loadout,
        #[serde(default)]
        expect: Expect,
    },
    /// Delete a loadout and its assignments. Refused while another loadout extends it.
    #[serde(rename = "config.loadout_delete")]
    LoadoutDelete { name: String },
    #[serde(rename = "config.assign")]
    Assign { assignment: Assignment },
    #[serde(rename = "config.unassign")]
    Unassign { assignment: Assignment },
    /// The effective set for a machine and, or, a project; global only when neither is given.
    #[serde(rename = "config.resolve")]
    Resolve {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<ProjectId>,
    },
    /// Every machine's config: its revision, whether it's in sync, its last error.
    #[serde(rename = "config.status")]
    Status,
    /// Push the config to one machine, or every online one, now, rewriting its files.
    #[serde(rename = "config.sync")]
    Sync {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        machine: Option<MachineId>,
    },
    #[serde(rename = "config.secret_set")]
    SecretSet { name: String, value: SecretValue },
    #[serde(rename = "config.secret_list")]
    SecretList,
    #[serde(rename = "config.secret_remove")]
    SecretRemove { name: String },
    /// Commander to satellite: run this bundle. Answered [`Reply::Applied`] once it is in place.
    #[serde(rename = "config.apply")]
    Apply { bundle: Bundle },
    // MCP catalog
    /// Every MCP server in the catalog. Replies [`Reply::McpServers`].
    #[serde(rename = "config.mcp_list")]
    McpList,
    /// Replies [`Reply::McpServer`].
    #[serde(rename = "config.mcp_get")]
    McpGet { name: String },
    /// Add or replace a catalog entry. Loadouts referencing it get the new definition.
    #[serde(rename = "config.mcp_put")]
    McpPut {
        server: McpServer,
        #[serde(default)]
        expect: Expect,
    },
    /// Remove a catalog entry. Refused while a loadout references it.
    #[serde(rename = "config.mcp_delete")]
    McpDelete { name: String },
}

impl Command {
    /// Whether the command changes config (and so needs `admin`).
    pub fn changes(&self) -> bool {
        !matches!(
            self,
            Command::LoadoutList
                | Command::LoadoutGet { .. }
                | Command::Resolve { .. }
                | Command::Status
                | Command::SecretList
                | Command::McpList
                | Command::McpGet { .. }
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "config.loadouts")]
    Loadouts { loadouts: Vec<Summary> },
    #[serde(rename = "config.loadout")]
    Loadout { saved: Box<Saved> },
    /// A change committed as revision `rev`. `changed` is false when it was already so.
    #[serde(rename = "config.changed")]
    Changed { rev: Rev, changed: bool },
    #[serde(rename = "config.effective")]
    Effective { effective: Box<Effective> },
    #[serde(rename = "config.status")]
    Status { rev: Rev, machines: Vec<MachineState> },
    /// `pushed` got the config now; `offline` get it when they're back.
    #[serde(rename = "config.synced")]
    Synced {
        pushed: Vec<MachineId>,
        offline: Vec<MachineId>,
    },
    #[serde(rename = "config.secrets")]
    Secrets { secrets: Vec<SecretInfo> },
    // MCP catalog
    #[serde(rename = "config.mcp_servers")]
    McpServers { servers: Vec<Catalogued> },
    #[serde(rename = "config.mcp_server")]
    McpServer { entry: Box<Catalogued> },
    /// A satellite applied the bundle with this hash, at `rev`.
    #[serde(rename = "config.applied")]
    Applied {
        rev: Rev,
        hash: String,
        took: Took,
        /// How the machine's deadbolt answered for the references the bundle uses.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        deadbolt: Option<String>,
    },
}

/// What happened to config, in the commander's log. Never carries a secret's value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {
    #[serde(rename = "config.loadout_saved")]
    LoadoutSaved { loadout: Loadout, rev: Rev },
    #[serde(rename = "config.loadout_deleted")]
    LoadoutDeleted { name: String, rev: Rev },
    #[serde(rename = "config.assigned")]
    Assigned { assignment: Assignment, rev: Rev },
    #[serde(rename = "config.unassigned")]
    Unassigned { assignment: Assignment, rev: Rev },
    #[serde(rename = "config.secret_set")]
    SecretSet { name: String, rev: Rev },
    #[serde(rename = "config.secret_removed")]
    SecretRemoved { name: String, rev: Rev },
    // MCP catalog
    #[serde(rename = "config.mcp_saved")]
    McpSaved { server: McpServer, rev: Rev },
    #[serde(rename = "config.mcp_deleted")]
    McpDeleted { name: String, rev: Rev },
    /// `machine` runs the bundle with `hash`, of `rev`.
    #[serde(rename = "config.applied")]
    Applied {
        machine: MachineId,
        rev: Rev,
        hash: String,
        took: Took,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        deadbolt: Option<String>,
    },
    #[serde(rename = "config.apply_failed")]
    ApplyFailed {
        machine: MachineId,
        rev: Rev,
        hash: String,
        error: String,
    },
}

// Checks

fn check_name(what: &str, name: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && name.len() <= MAX_NAME
        && name.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if valid {
        Ok(())
    } else {
        Err(format!(
            "{name:?} can't name {what}: use letters, digits, '.', '_' and '-', starting with a letter or digit, \
             at most {MAX_NAME} characters"
        ))
    }
}

/// Whether `name` may name a loadout or item.
pub fn is_name(name: &str) -> bool {
    check_name("it", name).is_ok()
}

fn check_variable(key: &str) -> Result<(), String> {
    if is_secret_name(key) {
        Ok(())
    } else {
        Err(format!("{key:?} is not an environment variable name"))
    }
}

/// A relative path with `/` between plain parts: no `..`, `.`, empty or hidden-root parts.
fn check_path(path: &str) -> Result<(), String> {
    let plain = !path.is_empty()
        && path.len() <= MAX_PATH
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains('\0')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    if plain {
        Ok(())
    } else {
        Err(format!("{path:?} is not a plain relative path"))
    }
}

fn text(text: &str) -> Result<(), String> {
    if text.len() > MAX_TEXT {
        Err(format!("text is at most {MAX_TEXT} bytes"))
    } else {
        Ok(())
    }
}

fn is_model(model: &str) -> bool {
    model
        .split_once('/')
        .is_some_and(|(provider, model)| !provider.is_empty() && !model.is_empty())
        && model.len() <= MAX_NAME * 4
        && !model.contains(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mcp(name: &str, env: &[(&str, &str)]) -> Item {
        Item::Mcp(McpServer {
            name: name.into(),
            transport: Transport::Local {
                command: vec!["npx".into(), "server".into()],
                env: env.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect(),
                cwd: None,
            },
            disabled: false,
            broker: Vec::new(),
        })
    }

    #[test]
    fn items_travel_flat_under_their_kind() {
        let item = mcp("github", &[("TOKEN", "secret:GITHUB")]);
        let json = serde_json::to_string(&item).unwrap();
        assert_eq!(
            json,
            r#"{"kind":"mcp","name":"github","type":"local","command":["npx","server"],"env":{"TOKEN":"secret:GITHUB"}}"#
        );
        assert_eq!(serde_json::from_str::<Item>(&json).unwrap(), item);
        assert_eq!(item.reference(), "mcp:github");
        assert_eq!(
            item.secrets().into_iter().collect::<Vec<_>>(),
            vec![SecretRef::Ftll("GITHUB".into())]
        );
    }

    #[test]
    fn secrets_are_whole_values_or_braced_inside_one() {
        assert_eq!(
            parts("secret:TOKEN"),
            vec![Part::Secret(SecretRef::Ftll("TOKEN".into()))]
        );
        assert_eq!(
            parts("Bearer {secret:TOKEN}!"),
            vec![
                Part::Text("Bearer "),
                Part::Secret(SecretRef::Ftll("TOKEN".into())),
                Part::Text("!")
            ]
        );
        assert_eq!(
            parts("deadbolt://work/github/token"),
            vec![Part::Secret(SecretRef::Deadbolt(
                "deadbolt://work/github/token".into()
            ))]
        );
        assert_eq!(parts("{not a secret}"), vec![Part::Text("{not a secret}")]);
        assert_eq!(
            parts("the secret: is out"),
            vec![Part::Text("the secret: is out")]
        );
        assert!(is_deadbolt_ref("deadbolt://github/token"));
        assert!(!is_deadbolt_ref("deadbolt://token"));
        assert!(!is_deadbolt_ref("deadbolt://a/../b"));
        assert!(mcp("x", &[("K", "{secret:bad name}")]).validate().is_err());
        assert!(mcp("x", &[("K", "secret:9bad")]).validate().is_err());
        assert!(mcp("x", &[("K", "plain value")]).validate().is_ok());
    }

    // Deadbolt
    #[test]
    fn broker_routes_read_and_write_as_deadbolt_takes_them() {
        let spec = "openai=https://api.openai.com/v1,bearer=deadbolt://AI/OpenAI/key,env=OPENAI_API_KEY,base-env=OPENAI_BASE_URL,method=POST,prefix=/chat";
        let route = Route::parse(spec).unwrap();
        assert_eq!(route.spec(), spec);
        assert_eq!(route.token, "deadbolt://AI/OpenAI/key");
        assert!(
            Route::parse("x=http://api.example.com,bearer=deadbolt://a/b,env=K").is_err(),
            "plain http off loopback"
        );
        assert!(
            Route::parse("x=https://a,bearer=secret:K,env=K").is_err(),
            "not a deadbolt reference"
        );
        assert!(Route::parse("x=https://a,bearer=deadbolt://a/b,env=K,glob=*").is_err());
        let mut server = match mcp("api", &[]) {
            Item::Mcp(server) => server,
            _ => unreachable!(),
        };
        server.broker.push(route);
        let item = Item::Mcp(server.clone());
        assert!(item.validate().is_ok());
        assert!(
            item.secrets()
                .contains(&SecretRef::Deadbolt("deadbolt://AI/OpenAI/key".into()))
        );
        server.transport = Transport::Remote {
            url: "https://x".into(),
            headers: BTreeMap::new(),
        };
        assert!(
            Item::Mcp(server).validate().is_err(),
            "a broker on a remote server"
        );
    }

    #[test]
    fn loadouts_refuse_what_they_cannot_hold() {
        let mut loadout = Loadout::new("base");
        loadout.items.push(mcp("github", &[]));
        assert!(loadout.validate().is_ok());
        loadout.items.push(mcp("github", &[]));
        assert!(loadout.validate().unwrap_err().contains("twice"));
        loadout.items.pop();
        loadout.extends.push("base".into());
        assert!(loadout.validate().unwrap_err().contains("itself"));
        assert!(Loadout::new("../etc").validate().is_err());
        let skill = |path: &str| {
            Item::Skill(Skill {
                name: "pdf".into(),
                description: None,
                files: vec![SkillFile {
                    path: path.into(),
                    blob: BlobId::parse(&"a".repeat(64)).unwrap(),
                    size: 1,
                    executable: false,
                }],
            })
        };
        assert!(skill("SKILL.md").validate().is_ok());
        assert!(skill("../SKILL.md").validate().is_err());
        assert!(skill("/SKILL.md").validate().is_err());
        assert!(skill("README.md").validate().unwrap_err().contains("SKILL.md"));
        let setting = |name: &str, value: serde_json::Value| {
            Item::Setting(Setting {
                name: name.into(),
                value,
            })
        };
        assert!(setting("model", "opencode/big-pickle".into()).validate().is_ok());
        assert!(setting("model", "big-pickle".into()).validate().is_err());
        assert!(setting("theme", "dark".into()).validate().is_err());
        // Permission rules could loosen what FTLL's approvals enforce.
        assert!(
            setting("permissions", serde_json::json!([{"action": "*"}]))
                .validate()
                .unwrap_err()
                .contains("approvals")
        );
    }

    #[test]
    fn patterns_match_references_or_names() {
        assert!(matches("mcp:*", "mcp:github"));
        assert!(!matches("mcp:*", "skill:github"));
        assert!(matches("github", "mcp:github"));
        assert!(matches("skill:pdf-*", "skill:pdf-tools"));
        assert!(!matches("skill:pdf-*", "skill:pdf"));
        assert!(matches("*", "rule:style"));
    }

    #[test]
    fn config_commands_sit_flat_and_hide_secret_values() {
        let set: crate::Command =
            serde_json::from_str(r#"{"command":"config.secret_set","name":"TOKEN","value":"hunter2"}"#)
                .unwrap();
        let crate::Command::Config(command) = &set else {
            panic!("not a config command: {set:?}");
        };
        assert!(command.changes());
        assert!(!format!("{set:?}").contains("hunter2"));
        assert!(!set.is_machine_command());
        let bundle = Bundle {
            rev: Rev(3),
            hash: "h".into(),
            items: vec![],
            secrets: Secrets([("TOKEN".to_owned(), SecretValue("hunter2".into()))].into()),
            force: false,
            settings: Default::default(),
        };
        assert!(!format!("{bundle:?}").contains("hunter2"));
        let reply = crate::Reply::Config(Reply::Changed {
            rev: Rev(4),
            changed: true,
        });
        let json = serde_json::to_string(&reply).unwrap();
        assert_eq!(json, r#"{"reply":"config.changed","rev":4,"changed":true}"#);
        assert_eq!(serde_json::from_str::<crate::Reply>(&json).unwrap(), reply);
        let assigned = crate::Event::Config(Event::Assigned {
            assignment: Assignment {
                loadout: "base".into(),
                scope: Scope::Machine {
                    machine: "studio".into(),
                },
            },
            rev: Rev(2),
        });
        let json = serde_json::to_string(&assigned).unwrap();
        assert_eq!(
            json,
            r#"{"event":"config.assigned","assignment":{"loadout":"base","scope":"machine","machine":"studio"},"rev":2}"#
        );
        assert_eq!(serde_json::from_str::<crate::Event>(&json).unwrap(), assigned);
    }
}
