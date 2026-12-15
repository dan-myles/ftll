//! Loadouts in OpenCode: the config file a satellite writes for its `opencode serve`.
//!
//! Measured against OpenCode 2.4.6:
//!
//! - **`OPENCODE_CONFIG` names one more config file**, loaded above the user's global config and
//!   below project config and `OPENCODE_CONFIG_CONTENT`, and **watched**: rewriting it (atomically,
//!   by rename) reloads config in the running server, so new skills, agents, instructions and MCP
//!   servers show at once, with no restart. `OPENCODE_CONFIG_DIR` is not used: it replaces the
//!   user's `~/.config/opencode` instead of layering over it.
//! - `skills` (folders holding `<name>/SKILL.md`), `instructions` (files), `agents` and
//!   `mcp.servers` from every layer are merged. FTLL runs OpenCode isolated from the user's own
//!   config (approvals), so this file is how agent config reaches it; an `OPENCODE_CONFIG` file it
//!   replaces is merged underneath.
//! - Config text substitutes `{env:NAME}` from the server's environment. Secrets therefore never go
//!   in the file: an MCP server's secret values are written as `{env:FTLL_SECRET_…}`, and the
//!   values ride only in the environment of the `opencode serve` process, set when it starts. A
//!   new secret value needs a restart; everything else is live.
//! - The MCP service starts lazily: `GET /api/mcp` lists servers once something has used it (a
//!   session, or `POST /api/experimental/mcp/{server}/connect`).

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use ftll_protocol::config::{
    AgentMode, Item, McpServer, Part, SecretRef, Transport, is_deadbolt_ref, parts, secret_refs,
};
use serde_json::{Map, Value, json};

use crate::ServerConfig;

/// The variable naming the extra config file OpenCode reads and watches.
pub const CONFIG_FILE: &str = "OPENCODE_CONFIG";
/// Secrets reach `opencode serve` as environment variables with this prefix.
pub const SECRET_PREFIX: &str = "FTLL_SECRET_";
/// The file's name in the folder FTLL owns.
pub const FILE: &str = "opencode.json";
/// Where skills go in that folder, one folder each.
pub const SKILLS: &str = "skills";
/// Where rules go in that folder, one file each.
pub const RULES: &str = "rules";
// Executor
/// The variable holding the satellite's loopback `executor` endpoint, set on `opencode serve`.
pub const EXECUTOR_URL: &str = "FTLL_EXECUTOR_URL";
/// The variable holding that endpoint's bearer token (not an Executor credential: it opens only
/// the satellite's own tunnel).
pub const EXECUTOR_TOKEN: &str = "FTLL_EXECUTOR_TOKEN";
/// How long an Executor call may take, in milliseconds: approvals and long programs wait.
pub const EXECUTOR_TIMEOUT_MS: u64 = 20 * 60 * 1000;

/// `config` reading FTLL's config file at `file`. Returns the file the user had named in
/// `OPENCODE_CONFIG` themselves, if any: FTLL's file takes its place, so its content is merged
/// underneath FTLL's ([`render`]'s `base`).
pub fn with_config_file(mut config: ServerConfig, file: &Path) -> (ServerConfig, Option<PathBuf>) {
    let key = OsString::from(CONFIG_FILE);
    let given = config
        .env
        .iter()
        .rev()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.clone())
        .or_else(|| std::env::var_os(CONFIG_FILE))
        .map(PathBuf::from)
        .filter(|given| given != file);
    config.env.retain(|(k, _)| *k != key);
    config.env.push((key, file.as_os_str().to_owned()));
    (config, given)
}

/// The environment variable that carries the commander secret `name`.
pub fn secret_variable(secret: &SecretRef) -> String {
    match secret {
        SecretRef::Ftll(name) => format!("{SECRET_PREFIX}{name}"),
        // Satellite-resolved references get a stable name from their text.
        SecretRef::Deadbolt(reference) => {
            let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
            for byte in reference.bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
            format!("{SECRET_PREFIX}DEADBOLT_{hash:016X}")
        }
    }
}

/// `env` with every FTLL secret variable replaced by `secrets` (variable name to value).
pub fn set_secrets(config: &mut ServerConfig, secrets: &BTreeMap<String, String>) {
    config
        .env
        .retain(|(key, _)| !key.to_string_lossy().starts_with(SECRET_PREFIX));
    for (key, value) in secrets {
        config.env.push((OsString::from(key), OsString::from(value)));
    }
}

/// `value` with its secrets as `{env:…}` references.
fn substitute(value: &str) -> String {
    parts(value)
        .into_iter()
        .map(|part| match part {
            Part::Text(text) => text.to_owned(),
            Part::Secret(secret) => format!("{{env:{}}}", secret_variable(&secret)),
        })
        .collect()
}

// Deadbolt

/// The deadbolt references in `items`, by who resolves them.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct DeadboltRefs {
    /// Resolved by `deadbolt run` as it starts a local server: whole environment values and
    /// broker tokens. Their values never reach OpenCode.
    pub wrapped: BTreeSet<String>,
    /// Used by OpenCode itself (a remote server's headers, or inside a longer value), so the
    /// satellite resolves them into OpenCode's environment, as it does commander secrets.
    pub resolved: BTreeSet<String>,
}

pub fn deadbolt_refs(items: &[Item]) -> DeadboltRefs {
    let mut refs = DeadboltRefs::default();
    for item in items {
        let Item::Mcp(server) = item else { continue };
        for route in &server.broker {
            refs.wrapped.insert(route.token.clone());
        }
        if let Transport::Local { env, .. } = &server.transport {
            refs.wrapped
                .extend(env.values().filter(|value| is_deadbolt_ref(value)).cloned());
        }
        for secret in env_secrets(server) {
            if let SecretRef::Deadbolt(reference) = secret {
                refs.resolved.insert(reference);
            }
        }
    }
    refs
}

/// The secrets `server` needs in OpenCode's environment: all but what `deadbolt run` resolves.
fn env_secrets(server: &McpServer) -> BTreeSet<SecretRef> {
    let local = matches!(server.transport, Transport::Local { .. });
    server
        .values()
        .filter(|value| !(local && is_deadbolt_ref(value)))
        .flat_map(|value| secret_refs(value).collect::<Vec<_>>())
        .collect()
}

/// OpenCode's config for `items`, over `base` (the user's own `OPENCODE_CONFIG` file, if they had
/// one), for the folder `dir` FTLL writes skills and rules into. An MCP server naming a secret
/// that `available` says the running server doesn't have is written disabled, so it isn't
/// started with an empty value; it is enabled once OpenCode has the value. Local servers using
/// deadbolt references start under `deadbolt run`, from the program `deadbolt`.
pub fn render(
    items: &[Item],
    dir: &Path,
    base: Option<Value>,
    available: impl Fn(&SecretRef) -> bool,
    deadbolt: &str,
) -> Value {
    let mut root = match base {
        Some(Value::Object(object)) => object,
        _ => Map::new(),
    };
    let mut skills = false;
    let mut instructions = Vec::new();
    let mut agents = Map::new();
    let mut servers = Map::new();
    for item in items {
        match item {
            Item::Skill(_) => skills = true,
            Item::Rule(rule) => instructions.push(Value::String(
                dir.join(RULES)
                    .join(format!("{}.md", rule.name))
                    .display()
                    .to_string(),
            )),
            Item::Agent(agent) => {
                let mut entry = Map::new();
                if let Some(description) = &agent.description {
                    entry.insert("description".into(), description.clone().into());
                }
                entry.insert("system".into(), agent.prompt.clone().into());
                entry.insert(
                    "mode".into(),
                    match agent.mode {
                        AgentMode::Subagent => "subagent",
                        AgentMode::Primary => "primary",
                        AgentMode::All => "all",
                    }
                    .into(),
                );
                if let Some(model) = &agent.model {
                    entry.insert("model".into(), model.clone().into());
                }
                if let Some(permissions) = &agent.permissions {
                    entry.insert("permissions".into(), permissions.clone());
                }
                agents.insert(agent.name.clone(), Value::Object(entry));
            }
            Item::Mcp(server) => {
                // Deadbolt: what `deadbolt run` resolves itself needs nothing from OpenCode.
                let missing = env_secrets(server).iter().any(|secret| !available(secret));
                let mut entry = match &server.transport {
                    Transport::Local { command, env, cwd } => {
                        let (wrapped, plain): (Vec<_>, Vec<_>) =
                            env.iter().partition(|(_, value)| is_deadbolt_ref(value));
                        let command = if wrapped.is_empty() && server.broker.is_empty() {
                            command.clone()
                        } else {
                            let mut run = vec![deadbolt.to_owned(), "run".to_owned()];
                            if !server.broker.is_empty() {
                                run.push("--broker".into());
                                for route in &server.broker {
                                    run.extend(["--route".to_owned(), route.spec()]);
                                }
                            }
                            for (key, reference) in wrapped {
                                run.extend(["--env".to_owned(), format!("{key}={reference}")]);
                            }
                            run.push("--".into());
                            run.extend(command.iter().cloned());
                            run
                        };
                        let mut entry = json!({ "type": "local", "command": command });
                        if !plain.is_empty() {
                            let env: Map<String, Value> = plain
                                .into_iter()
                                .map(|(key, value)| (key.clone(), substitute(value).into()))
                                .collect();
                            entry["environment"] = Value::Object(env);
                        }
                        if let Some(cwd) = cwd {
                            entry["cwd"] = cwd.clone().into();
                        }
                        entry
                    }
                    Transport::Remote { url, headers } => {
                        let mut entry = json!({ "type": "remote", "url": url, "oauth": false });
                        if !headers.is_empty() {
                            let headers: Map<String, Value> = headers
                                .iter()
                                .map(|(key, value)| (key.clone(), substitute(value).into()))
                                .collect();
                            entry["headers"] = Value::Object(headers);
                        }
                        entry
                    }
                    // Executor: the satellite's tunnel, whose address and token OpenCode has in
                    // its environment. Its six tools are plain tools (`executor_search`), not
                    // wrapped again in OpenCode's own code mode.
                    Transport::Executor => json!({
                        "type": "remote",
                        "url": format!("{{env:{EXECUTOR_URL}}}"),
                        "headers": { "Authorization": format!("Bearer {{env:{EXECUTOR_TOKEN}}}") },
                        "oauth": false,
                        "codemode": false,
                        "timeout": { "execution": EXECUTOR_TIMEOUT_MS },
                    }),
                };
                if server.disabled || missing {
                    entry["disabled"] = true.into();
                }
                servers.insert(server.name.clone(), entry);
            }
            Item::Setting(setting) => {
                root.insert(setting.name.clone(), setting.value.clone());
            }
            // The commander puts catalog entries in place before a bundle leaves it.
            Item::McpRef(reference) => {
                tracing::warn!(server = %reference.name, "a bundle named a catalog entry instead of its definition");
            }
        }
    }
    if skills {
        extend_list(
            &mut root,
            "skills",
            vec![Value::String(dir.join(SKILLS).display().to_string())],
        );
    }
    extend_list(&mut root, "instructions", instructions);
    extend_map(&mut root, &["agents"], agents);
    extend_map(&mut root, &["mcp", "servers"], servers);
    Value::Object(root)
}

// Settings and providers
/// FTLL's settings in OpenCode 2.4.6's config, measured live through `OPENCODE_CONFIG`: the
/// default model is `model`; the text model is the hidden `title` and `summary` agents' model;
/// custom models go under `providers.<id>.models`; a provider turned off is a `provider.use`
/// deny in `policies`, which OpenCode applies to its model list at once.
pub fn apply_settings(config: &mut Value, settings: &ftll_protocol::settings::MachineSettings) {
    use ftll_protocol::settings::CustomModel;
    let Value::Object(root) = config else {
        return;
    };
    if let Some(model) = settings.values.get("models.default").and_then(Value::as_str) {
        root.insert("model".into(), model.into());
    }
    if let Some(model) = settings.values.get("models.text").and_then(Value::as_str) {
        let agents: Map<String, Value> = ["title", "summary"]
            .into_iter()
            .map(|agent| (agent.to_owned(), json!({ "model": model })))
            .collect();
        for (agent, entry) in agents {
            let slot = root
                .entry("agents")
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .map(|agents| agents.entry(agent).or_insert_with(|| json!({})));
            if let Some(Value::Object(slot)) = slot {
                slot.extend(entry.as_object().cloned().unwrap_or_default());
            }
        }
    }
    let custom: Vec<CustomModel> = settings
        .values
        .get("models.custom")
        .and_then(|value| serde_json::from_value(value.clone()).ok())
        .unwrap_or_default();
    for model in custom {
        let name = if model.name.is_empty() {
            model.id.clone()
        } else {
            model.name
        };
        extend_map(
            root,
            &["providers", model.provider.as_str(), "models"],
            [(model.id, json!({ "name": name }))].into_iter().collect(),
        );
    }
    let disabled: Vec<Value> = settings
        .values
        .get("providers.disabled")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|provider| json!({ "action": "provider.use", "resource": provider, "effect": "deny" }))
        .collect();
    extend_list(root, "policies", disabled);
}

// BYOK (K1)
/// The commander's custom OpenAI-compatible endpoints, as providers in OpenCode 2.4.6's config
/// (measured live): `providers.<id>` with the AI SDK's OpenAI-compatible package, its base URL in
/// `settings.baseURL`, and its models. The key is a credential for provider `<id>`, never here.
pub fn apply_endpoints(config: &mut Value, endpoints: &[ftll_protocol::credential::Endpoint]) {
    let Value::Object(root) = config else {
        return;
    };
    for endpoint in endpoints {
        let models: Map<String, Value> = endpoint
            .models
            .iter()
            .map(|model| {
                let name = if model.name.is_empty() {
                    &model.id
                } else {
                    &model.name
                };
                (model.id.clone(), json!({ "name": name }))
            })
            .collect();
        let block = json!({
            "name": endpoint.name,
            "package": "@ai-sdk/openai-compatible",
            "settings": { "baseURL": endpoint.base_url },
            "models": models,
        });
        let providers = root.entry("providers").or_insert_with(|| json!({}));
        if !providers.is_object() {
            *providers = json!({});
        }
        if let Value::Object(providers) = providers {
            providers.insert(endpoint.id.clone(), block);
        }
    }
}

fn extend_list(root: &mut Map<String, Value>, key: &str, values: Vec<Value>) {
    if values.is_empty() {
        return;
    }
    let slot = root.entry(key).or_insert_with(|| json!([]));
    if !slot.is_array() {
        *slot = json!([]);
    }
    if let Value::Array(list) = slot {
        for value in values {
            if !list.contains(&value) {
                list.push(value);
            }
        }
    }
}

fn extend_map(root: &mut Map<String, Value>, path: &[&str], entries: Map<String, Value>) {
    if entries.is_empty() {
        return;
    }
    let mut slot = root;
    for (depth, key) in path.iter().enumerate() {
        let value = slot.entry(*key).or_insert_with(|| json!({}));
        if !value.is_object() {
            *value = json!({});
        }
        let Value::Object(next) = value else {
            return;
        };
        if depth + 1 == path.len() {
            next.extend(entries);
            return;
        }
        slot = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftll_protocol::config::{Agent, McpServer, Rule, Setting, Skill};

    fn items() -> Vec<Item> {
        vec![
            Item::Mcp(McpServer {
                name: "github".into(),
                transport: Transport::Local {
                    command: vec!["gh-mcp".into()],
                    env: [("TOKEN".to_owned(), "secret:GITHUB".to_owned())].into(),
                    cwd: None,
                },
                disabled: false,
                broker: Vec::new(),
            }),
            Item::Mcp(McpServer {
                name: "docs".into(),
                transport: Transport::Remote {
                    url: "https://docs.example/mcp".into(),
                    headers: [("Authorization".to_owned(), "Bearer {secret:DOCS}".to_owned())].into(),
                },
                disabled: false,
                broker: Vec::new(),
            }),
            Item::Skill(Skill {
                name: "pdf".into(),
                description: None,
                files: vec![],
            }),
            Item::Rule(Rule {
                name: "style".into(),
                text: "Be brief.".into(),
            }),
            Item::Agent(Agent {
                name: "reviewer".into(),
                description: Some("Reviews".into()),
                prompt: "You review.".into(),
                mode: AgentMode::Subagent,
                model: Some("opencode/big-pickle".into()),
                permissions: None,
            }),
            Item::Setting(Setting {
                name: "model".into(),
                value: "opencode/big-pickle".into(),
            }),
        ]
    }

    // Settings and providers
    #[test]
    fn settings_become_opencode_config_beside_loadouts() {
        let mut settings = ftll_protocol::settings::MachineSettings::default();
        settings
            .values
            .insert("models.default".into(), "opencode/flint".into());
        settings
            .values
            .insert("models.text".into(), "opencode/big-pickle".into());
        settings.values.insert(
            "models.custom".into(),
            json!([{"provider": "opencode", "id": "mine", "name": "Mine"}]),
        );
        settings
            .values
            .insert("providers.disabled".into(), json!(["anthropic"]));
        let mut config = json!({ "agents": { "title": { "system": "x" } }, "model": "a/b" });
        apply_settings(&mut config, &settings);
        assert_eq!(
            config,
            json!({
                "model": "opencode/flint",
                "agents": {
                    "title": { "system": "x", "model": "opencode/big-pickle" },
                    "summary": { "model": "opencode/big-pickle" },
                },
                "providers": { "opencode": { "models": { "mine": { "name": "Mine" } } } },
                "policies": [{ "action": "provider.use", "resource": "anthropic", "effect": "deny" }],
            })
        );
    }

    #[test]
    fn items_render_as_opencode_config_with_secrets_as_env_references() {
        let dir = Path::new("/data/opencode");
        let config = render(&items(), dir, None, |_| true, "deadbolt");
        assert_eq!(
            config["mcp"]["servers"]["github"],
            json!({ "type": "local", "command": ["gh-mcp"], "environment": { "TOKEN": "{env:FTLL_SECRET_GITHUB}" } })
        );
        assert_eq!(
            config["mcp"]["servers"]["docs"]["headers"]["Authorization"],
            "Bearer {env:FTLL_SECRET_DOCS}"
        );
        assert_eq!(config["skills"], json!(["/data/opencode/skills"]));
        assert_eq!(config["instructions"], json!(["/data/opencode/rules/style.md"]));
        assert_eq!(config["agents"]["reviewer"]["system"], "You review.");
        assert_eq!(config["agents"]["reviewer"]["mode"], "subagent");
        assert_eq!(config["model"], "opencode/big-pickle");
        assert!(config["mcp"]["servers"]["github"].get("disabled").is_none());
    }

    #[test]
    fn the_executor_item_points_at_the_satellites_tunnel() {
        let items = vec![Item::Mcp(McpServer {
            name: "executor".into(),
            transport: Transport::Executor,
            disabled: false,
            broker: Vec::new(),
        })];
        let config = render(&items, Path::new("/ftll"), None, |_| true, "deadbolt");
        let server = &config["mcp"]["servers"]["executor"];
        assert_eq!(server["type"], "remote");
        assert_eq!(server["url"], "{env:FTLL_EXECUTOR_URL}");
        assert_eq!(
            server["headers"]["Authorization"],
            "Bearer {env:FTLL_EXECUTOR_TOKEN}"
        );
        assert_eq!(server["codemode"], false);
    }

    #[test]
    fn a_server_without_its_secret_yet_is_written_disabled() {
        let config = render(
            &items(),
            Path::new("/d"),
            None,
            |secret| *secret != SecretRef::Ftll("GITHUB".into()),
            "deadbolt",
        );
        assert_eq!(config["mcp"]["servers"]["github"]["disabled"], true);
        assert!(config["mcp"]["servers"]["docs"].get("disabled").is_none());
    }

    #[test]
    fn the_users_own_file_stays_underneath() {
        let base = json!({
            "model": "a/b",
            "skills": ["/mine/skills"],
            "mcp": { "servers": { "mine": { "type": "local", "command": ["x"] } } },
            "share": "disabled"
        });
        let config = render(&items(), Path::new("/d"), Some(base), |_| true, "deadbolt");
        assert_eq!(config["skills"], json!(["/mine/skills", "/d/skills"]));
        assert_eq!(config["mcp"]["servers"]["mine"]["command"], json!(["x"]));
        assert_eq!(config["share"], "disabled");
        // A loadout's setting wins over the user's file it replaces.
        assert_eq!(config["model"], "opencode/big-pickle");
    }

    // Deadbolt
    #[test]
    fn local_servers_using_deadbolt_start_under_deadbolt_run() {
        let route = ftll_protocol::config::Route::parse(
            "openai=https://api.openai.com/v1,bearer=deadbolt://AI/OpenAI/key,env=OPENAI_API_KEY,base-env=OPENAI_BASE_URL",
        )
        .unwrap();
        let items = vec![
            Item::Mcp(McpServer {
                name: "db".into(),
                transport: Transport::Local {
                    command: vec!["db-mcp".into(), "--ro".into()],
                    env: [
                        ("DB_PASSWORD".to_owned(), "deadbolt://work/db/password".to_owned()),
                        (
                            "DB_URL".to_owned(),
                            "postgres://u:{deadbolt://work/db/password}@h".to_owned(),
                        ),
                        ("LOG".to_owned(), "info".to_owned()),
                    ]
                    .into(),
                    cwd: None,
                },
                disabled: false,
                broker: vec![route],
            }),
            Item::Mcp(McpServer {
                name: "docs".into(),
                transport: Transport::Remote {
                    url: "https://docs.example/mcp".into(),
                    headers: [(
                        "Authorization".to_owned(),
                        "deadbolt://work/docs/token".to_owned(),
                    )]
                    .into(),
                },
                disabled: false,
                broker: Vec::new(),
            }),
        ];
        let config = render(&items, Path::new("/d"), None, |_| true, "/opt/bin/deadbolt");
        let db = &config["mcp"]["servers"]["db"];
        assert_eq!(
            db["command"],
            json!([
                "/opt/bin/deadbolt",
                "run",
                "--broker",
                "--route",
                "openai=https://api.openai.com/v1,bearer=deadbolt://AI/OpenAI/key,env=OPENAI_API_KEY,base-env=OPENAI_BASE_URL",
                "--env",
                "DB_PASSWORD=deadbolt://work/db/password",
                "--",
                "db-mcp",
                "--ro"
            ])
        );
        // What deadbolt run resolves leaves the environment; a reference inside a longer value,
        // which `deadbolt run` can't splice, goes through OpenCode's environment.
        assert!(db["environment"].get("DB_PASSWORD").is_none());
        assert_eq!(db["environment"]["LOG"], "info");
        let variable = secret_variable(&SecretRef::Deadbolt("deadbolt://work/db/password".into()));
        assert_eq!(
            db["environment"]["DB_URL"],
            format!("postgres://u:{{env:{variable}}}@h")
        );
        let docs = &config["mcp"]["servers"]["docs"];
        let header = secret_variable(&SecretRef::Deadbolt("deadbolt://work/docs/token".into()));
        assert_eq!(docs["headers"]["Authorization"], format!("{{env:{header}}}"));
        let refs = deadbolt_refs(&items);
        assert_eq!(
            refs.wrapped.into_iter().collect::<Vec<_>>(),
            ["deadbolt://AI/OpenAI/key", "deadbolt://work/db/password"]
        );
        assert_eq!(
            refs.resolved.into_iter().collect::<Vec<_>>(),
            ["deadbolt://work/db/password", "deadbolt://work/docs/token"]
        );
        // A broker token never waits on OpenCode's environment.
        let only_db = render(
            &items[..1],
            Path::new("/d"),
            None,
            |secret| !matches!(secret, SecretRef::Deadbolt(r) if r.contains("OpenAI")),
            "deadbolt",
        );
        assert!(only_db["mcp"]["servers"]["db"].get("disabled").is_none());
    }

    #[test]
    fn the_file_variable_replaces_one_the_user_set() {
        let mut config = ServerConfig::default();
        config.env.push((CONFIG_FILE.into(), "/home/me/oc.json".into()));
        let (config, theirs) = with_config_file(config, Path::new("/data/opencode/opencode.json"));
        assert_eq!(theirs, Some(PathBuf::from("/home/me/oc.json")));
        let set: Vec<_> = config.env.iter().filter(|(k, _)| k == CONFIG_FILE).collect();
        assert_eq!(set.len(), 1);
        assert_eq!(set[0].1, "/data/opencode/opencode.json");
        let mut config = config;
        set_secrets(
            &mut config,
            &[("FTLL_SECRET_A".to_owned(), "1".to_owned())].into(),
        );
        set_secrets(
            &mut config,
            &[("FTLL_SECRET_B".to_owned(), "2".to_owned())].into(),
        );
        let secrets: Vec<_> = config
            .env
            .iter()
            .filter(|(k, _)| k.to_string_lossy().starts_with(SECRET_PREFIX))
            .collect();
        assert_eq!(secrets.len(), 1);
        assert_eq!(secrets[0].0, "FTLL_SECRET_B");
    }
}
