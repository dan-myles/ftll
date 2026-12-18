//! The composer's OpenCode calls: sessions with a model, variant and agent, prompts with files,
//! models, slash commands, compaction and rewind. The bodies and replies are pure functions, tested
//! without a server.

use std::collections::HashMap;

use base64::display::Base64Display;
use ftll_backend::{BackendError, MessageRef, Models, Prompt, PromptFile, Result, SessionConfig, SessionId};
use ftll_protocol::{ModelInfo, SlashCommand};
use reqwest::{Method, RequestBuilder};
use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::{Value, json};

use crate::http::{Client, FALLBACK_MODEL, http_error, model_ref};

/// How long [`Client::models`] keeps asking while OpenCode answers with no models.
const MODELS_DEADLINE: std::time::Duration = std::time::Duration::from_secs(3);

impl Client {
    /// Creates a session with `config`; with no model, on OpenCode's default, or
    /// [`FALLBACK_MODEL`] when OpenCode has no default (a fresh install), since a session without
    /// a model can't run.
    pub async fn create_session(&self, directory: &str, config: &SessionConfig) -> Result<SessionId> {
        let model = match &config.model {
            Some(model) => Some(model.clone()),
            None => match self.default_model(directory).await? {
                Some(default) if !model_id(&default).is_some_and(|m| m.starts_with("ftll-pin-")) => None,
                _ => Some(FALLBACK_MODEL.to_owned()),
            },
        };
        let body = session_body(directory, model.as_deref(), config)?;
        let created = self
            .json(
                "session.create",
                self.request(Method::POST, "/api/session").json(&body),
            )
            .await?;
        let id = created
            .pointer("/data/id")
            .and_then(Value::as_str)
            .ok_or_else(|| BackendError::Other("opencode session.create returned no id".into()))?;
        Ok(SessionId(id.to_owned()))
    }

    /// Sends `prompt` under `id`, the one FTLL chose for it, which OpenCode keeps as the prompt's
    /// inbox id and user message id. No overall deadline: its effect can land after FTLL stops
    /// waiting (see [`Client::unbounded`]).
    pub async fn prompt(&self, session: &SessionId, id: &str, prompt: &Prompt) -> Result<()> {
        let path = format!("/api/session/{session}/prompt");
        let sent = self
            .json(
                "session.prompt",
                self.unbounded(Method::POST, &path).json(&PromptBody(id, prompt)),
            )
            .await;
        match sent {
            Ok(_) => Ok(()),
            // PromptConflictError: OpenCode has a message with this id already, so it was sent.
            Err(BackendError::Refused(message)) if message.contains("HTTP 409") => Ok(()),
            Err(error) => Err(error),
        }
    }

    async fn empty(&self, operation: &str, request: RequestBuilder) -> Result<()> {
        let response = request.send().await.map_err(|e| http_error(operation, e))?;
        self.check(operation, response).await.map(drop)
    }

    fn located(&self, path: &str, directory: &str) -> RequestBuilder {
        self.request(Method::GET, path)
            .query(&[("location[directory]", directory)])
    }

    /// OpenCode loads a directory's models on the first request for it and answers that one with
    /// none, so an empty list is asked again for a few seconds before it's believed.
    /// The whole call ends within [`MODELS_DEADLINE`] once a first answer is in.
    pub async fn models(&self, directory: &str) -> Result<Models> {
        let deadline = tokio::time::Instant::now() + MODELS_DEADLINE;
        loop {
            let (listed, providers, default) = tokio::join!(
                self.json("model.list", self.located("/api/model", directory)),
                self.json("provider.list", self.located("/api/provider", directory)),
                self.default_model(directory),
            );
            let found = models(&listed?, &providers?, default?.as_ref())?;
            let now = tokio::time::Instant::now();
            if !found.models.is_empty() || now >= deadline {
                return Ok(found);
            }
            let pause = std::time::Duration::from_millis(200).min(deadline - now);
            tokio::time::sleep(pause).await;
        }
    }

    pub async fn commands(&self, directory: &str) -> Result<Vec<SlashCommand>> {
        let reply = self
            .json("command.list", self.located("/api/command", directory))
            .await?;
        let mut listed = commands(&reply);
        // The first catalog can arrive before the directory's plugins load.
        // Only offer commands OpenCode actually registered.
        if listed.is_empty() {
            let reply = self
                .json("command.list", self.located("/api/command", directory))
                .await?;
            listed = commands(&reply);
        }
        // `$` skills (U6): the folder's skills, which the `$` menu offers.
        let skills = self
            .json("skill.list", self.located("/api/skill", directory))
            .await?;
        listed.extend(skill_commands(&skills));
        Ok(listed)
    }

    // Usage limits (U6)
    /// The OpenCode Console allowance of the workspace `directory` is signed in to, if any.
    pub async fn usage_limits(
        &self,
        directory: &str,
    ) -> Result<Option<ftll_protocol::composer::UsageLimits>> {
        let reply = self
            .json(
                "usage.limits",
                self.located("/api/experimental/usage/limits", directory),
            )
            .await?;
        Ok(usage_limits(&reply))
    }

    /// Moves an idle session without changing its identity or model.
    pub async fn move_session(&self, session: &SessionId, directory: &str, automated: bool) -> Result<()> {
        if self.active_sessions().await?.contains(session)
            || !self.pending_prompts(session).await?.is_empty()
            || !self.pending_permissions(session).await?.is_empty()
        {
            return Err(BackendError::Busy);
        }
        // Restrict before moving in. Restore only once the session is back and idle.
        let rules = if automated {
            crate::approvals::candidate_rules()
        } else {
            crate::approvals::fixed_rules()
        };
        if automated {
            self.replace_rules(session, rules.clone()).await?;
        }
        let path = format!("/api/session/{session}/move");
        self.empty(
            "session.move",
            self.request(Method::POST, &path)
                .json(&json!({"directory": directory, "delivery":"queue"})),
        )
        .await?;
        if self.session_directory(session).await?.as_deref() != Some(directory)
            || self.active_sessions().await?.contains(session)
            || !self.pending_prompts(session).await?.is_empty()
            || !self.pending_permissions(session).await?.is_empty()
        {
            return Err(BackendError::Busy);
        }
        if !automated {
            self.replace_rules(session, rules.clone()).await?;
        }
        if self.permissions(session).await? != rules {
            return Err(BackendError::Other(
                "OpenCode did not confirm the session permissions".into(),
            ));
        }
        Ok(())
    }

    /// A timed-out switch may have reached the server. Only the read-back decides.
    pub(crate) async fn verify_login(
        &self,
        session: &SessionId,
        config: &SessionConfig,
        pinned: bool,
        replay: bool,
    ) -> Result<()> {
        let refusal = || {
            BackendError::Refused(
                "OpenCode could not confirm this thread's login. Check the model and login before retrying."
                    .into(),
            )
        };
        let wanted = config.model.as_deref().ok_or_else(refusal)?;
        if wanted.starts_with("ftll-pin-") != pinned {
            return Err(refusal());
        }
        if pinned {
            let directory = self.session_directory(session).await?.ok_or_else(refusal)?;
            self.check_login_overrides(&directory, wanted).await?;
        }
        let path = format!("/api/session/{session}");
        let confirmed = async || {
            let info = self.json("session.get", self.request(Method::GET, &path)).await?;
            let current = &info["data"]["model"];
            Ok::<_, BackendError>(
                model_id(current).as_deref() == Some(wanted)
                    && config
                        .variant
                        .as_deref()
                        .is_none_or(|v| current["variant"].as_str() == Some(v)),
            )
        };
        if confirmed().await? {
            return Ok(());
        }
        if !replay {
            let _ = self.configure(session, config).await;
            if confirmed().await? {
                return Ok(());
            }
        }
        Err(refusal())
    }

    /// OpenCode can resolve a child, title or command independently of the session model.
    /// Refuse an explicit override before letting the parent start.
    async fn check_login_overrides(&self, directory: &str, wanted: &str) -> Result<()> {
        let (agents, config) = tokio::try_join!(
            self.json("agent.list", self.located("/api/agent", directory)),
            self.json("config.list", self.located("/api/config", directory)),
        )?;
        let malformed =
            || BackendError::Refused("OpenCode did not report this project's model overrides.".into());
        let agents = agents["data"].as_array().ok_or_else(malformed)?;
        let config = config.as_array().ok_or_else(malformed)?;
        let overridden = agents.iter().any(|agent| {
            let model = &agent["model"];
            !model.is_null() && model_id(model).as_deref() != Some(wanted)
        }) || config.iter().any(|entry| {
            let info = &entry["info"];
            ["agents", "commands"].iter().any(|key| {
                info[*key]
                    .as_object()
                    .is_some_and(|entries| entries.values().any(|item| !item["model"].is_null()))
            })
        });
        if overridden {
            return Err(BackendError::Refused(
                "A command or agent overrides this thread's login. Remove its model override or clear the pin.".into(),
            ));
        }
        Ok(())
    }

    /// Switches the session's model, when `config` names one.
    pub async fn configure(&self, session: &SessionId, config: &SessionConfig) -> Result<()> {
        let Some(model) = &config.model else {
            return Ok(());
        };
        let body = json!({ "model": model_with_variant(model, config.variant.as_deref())? });
        let path = format!("/api/session/{session}/model");
        self.empty(
            "session.switchModel",
            self.request(Method::POST, &path).json(&body),
        )
        .await
    }

    // N2: unlike an objective or resume, a control doesn't prompt the model.
    pub(crate) async fn goal_control(&self, session: &SessionId, action: &str) -> Result<String> {
        // RPCs are scoped to a directory. Without it OpenCode can report
        // rpc.unavailable even when this session has an active goal.
        let directory = self
            .session_directory(session)
            .await?
            .ok_or_else(|| BackendError::Other("OpenCode did not report the goal's directory".into()))?;
        if !action.is_empty() {
            let path = format!("/api/session/{session}/command");
            self.empty(
                "session.command",
                self.request(Method::POST, &path)
                    .json(&json!({ "name": "goal", "text": action })),
            )
            .await?;
        }
        let reply = self
            .json(
                "opencode.goal.get",
                self.request(Method::POST, "/api/rpc/opencode.goal/get")
                    .query(&[("location[directory]", directory)])
                    .json(&json!({"input":{"sessionID":session.0}})),
            )
            .await?;
        goal_message(&reply)
    }

    pub async fn command(&self, session: &SessionId, name: &str, arguments: &str) -> Result<()> {
        let path = format!("/api/session/{session}/command");
        let body = json!({ "name": name, "text": arguments });
        // No overall deadline, as for a prompt.
        self.empty("session.command", self.unbounded(Method::POST, &path).json(&body))
            .await
    }

    pub async fn compact(&self, session: &SessionId) -> Result<()> {
        let path = format!("/api/session/{session}/compact");
        self.json(
            "session.compact",
            self.unbounded(Method::POST, &path).json(&json!({})),
        )
        .await
        .map(drop)
    }

    /// Rewinds the conversation to before `message`, leaving files as they are.
    pub async fn rewind(&self, session: &SessionId, message: &MessageRef) -> Result<()> {
        let path = format!("/api/session/{session}/revert/stage");
        let body = json!({ "messageID": message.0, "files": false });
        self.json(
            "session.revert.stage",
            self.request(Method::POST, &path).json(&body),
        )
        .await?;
        let path = format!("/api/session/{session}/revert/commit");
        self.empty("session.revert.commit", self.request(Method::POST, &path))
            .await
    }
}

/// `Model.Ref` for `model` with `variant`.
pub fn model_with_variant(model: &str, variant: Option<&str>) -> Result<Value> {
    let mut reference = model_ref(model)?;
    if let Some(variant) = variant {
        reference["variant"] = json!(variant);
    }
    Ok(reference)
}

/// `session.create`'s body. `model` is the one to use, already resolved.
pub fn session_body(directory: &str, model: Option<&str>, config: &SessionConfig) -> Result<Value> {
    let mut body = json!({
        "location": { "directory": directory },
        // Approvals: every session asks FTLL before acting, and its subagents copy that.
        "permissions": crate::approvals::fixed_rules(),
    });
    if let Some(model) = model {
        body["model"] = model_with_variant(model, config.variant.as_deref())?;
    }
    Ok(body)
}

fn file_uri(path: &str) -> String {
    let mut uri = String::from("file://");
    for byte in path.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                uri.push(byte as char)
            }
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    uri
}

fn file_name(path: &str) -> &str {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or(path)
}

/// `session.prompt`'s body. It serializes straight into the request: a file's bytes are encoded
/// into its `data:` URL as they're written, never held as a base64 string of their own.
pub struct PromptBody<'a>(pub &'a str, pub &'a Prompt);

impl Serialize for PromptBody<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let PromptBody(id, prompt) = *self;
        let mut body = serializer.serialize_map(None)?;
        body.serialize_entry("text", &prompt.text)?;
        body.serialize_entry("id", id)?;
        // OpenCode 2.4.6 steers any prompt into a busy session (it's the default), and starts a
        // busy period on an idle one. A prompt meant to start a run goes only while FTLL shows
        // no period open; the session task refuses it (Busy) otherwise.
        body.serialize_entry("delivery", "steer")?;
        if !prompt.files.is_empty() {
            let files: Vec<FilePart<'_>> = prompt.files.iter().map(FilePart).collect();
            body.serialize_entry("files", &files)?;
        }
        // `$` skills (U6): `PromptInput.SkillAttachment`s, loaded with the message.
        if !prompt.skills.is_empty() {
            let skills: Vec<Value> = prompt.skills.iter().map(|id| json!({ "id": id })).collect();
            body.serialize_entry("skills", &skills)?;
        }
        body.end()
    }
}

/// One `PromptInput.FileAttachment`: bytes as a `data:` URL, a path as a `file:` URL.
struct FilePart<'a>(&'a PromptFile);

impl Serialize for FilePart<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut part = serializer.serialize_map(Some(2))?;
        match self.0 {
            PromptFile::Bytes { name, mime, data } => {
                part.serialize_entry("uri", &DataUrl { mime, data })?;
                part.serialize_entry("name", name)?;
            }
            PromptFile::Path { path } => {
                part.serialize_entry("uri", &file_uri(path))?;
                part.serialize_entry("name", file_name(path))?;
            }
        }
        part.end()
    }
}

struct DataUrl<'a> {
    mime: &'a str,
    data: &'a [u8],
}

impl Serialize for DataUrl<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let encoded = Base64Display::new(self.data, &base64::engine::general_purpose::STANDARD);
        serializer.collect_str(&format_args!("data:{};base64,{encoded}", self.mime))
    }
}

fn str_of<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// `provider/model` of a `Model.Info` or `Model.Ref`.
pub fn model_id(model: &Value) -> Option<String> {
    let provider = str_of(model, "providerID")?;
    let id = str_of(model, "id")?;
    Some(format!("{provider}/{id}"))
}

/// Usable chat models from `model.list`, named by `provider.list`, grouped by provider.
/// Fails on a reply that isn't the shape the spec gives, rather than reading it as no models.
pub fn models(models: &Value, providers: &Value, default: Option<&Value>) -> Result<Models> {
    for (operation, reply) in [("model.list", models), ("provider.list", providers)] {
        if !reply.get("data").is_some_and(Value::is_array) {
            return Err(BackendError::Other(format!(
                "opencode {operation} answered without a data list"
            )));
        }
    }
    let provider_names: HashMap<&str, &str> = providers
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| Some((str_of(p, "id")?, str_of(p, "name")?)))
        .collect();
    let mut list: Vec<ModelInfo> = models
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|m| m.get("enabled").and_then(Value::as_bool).unwrap_or(true))
        .filter(|m| str_of(m, "status") != Some("deprecated"))
        .filter_map(|m| {
            let provider = str_of(m, "providerID")?.to_owned();
            if provider.starts_with("ftll-pin-") {
                return None;
            }
            let variants = m
                .get("variants")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|v| str_of(v, "id").map(str::to_owned))
                .collect();
            let images = m
                .pointer("/capabilities/input")
                .and_then(Value::as_array)
                .is_some_and(|input| input.iter().any(|kind| kind.as_str() == Some("image")));
            Some(ModelInfo {
                id: model_id(m)?,
                name: str_of(m, "name").unwrap_or_default().to_owned(),
                provider_name: provider_names
                    .get(provider.as_str())
                    .map_or_else(|| provider.clone(), |name| (*name).to_owned()),
                provider,
                variants,
                context: m.pointer("/limit/context").and_then(Value::as_u64),
                images,
            })
        })
        .collect();
    list.sort_by(|a, b| (&a.provider_name, &a.name).cmp(&(&b.provider_name, &b.name)));
    Ok(Models {
        models: list,
        default: default.and_then(model_id).filter(|m| !m.starts_with("ftll-pin-")),
    })
}

/// OpenCode trims a matching pair of quotes and accepts controls in any case.
/// These commands complete synchronously, without a model turn to watch.
pub(crate) fn goal_control(arguments: &str) -> Option<&'static str> {
    let raw = arguments.trim();
    let text = [('"', '"'), ('\'', '\''), ('“', '”'), ('‘', '’')]
        .into_iter()
        .find_map(|(left, right)| raw.strip_prefix(left)?.strip_suffix(right))
        .unwrap_or(raw)
        .trim();
    ["", "pause", "clear"]
        .into_iter()
        .find(|c| c.eq_ignore_ascii_case(text))
}

fn goal_message(reply: &Value) -> Result<String> {
    let invalid = || BackendError::Other("OpenCode returned an unreadable goal".into());
    let goal = reply.get("output").ok_or_else(invalid)?;
    if goal.is_null() {
        return Ok("No goal is set.".into());
    }
    let status = match str_of(goal, "status") {
        Some("active") => "Active goal",
        Some("paused") => "Paused goal",
        Some("complete") => "Completed goal",
        _ => return Err(invalid()),
    };
    let objective = str_of(goal, "objective").ok_or_else(invalid)?;
    Ok(match str_of(goal, "reason").filter(|r| !r.is_empty()) {
        Some(reason) => format!("{status}\n{objective}\n{reason}"),
        None => format!("{status}\n{objective}"),
    })
}

/// `command.list`'s commands.
pub fn commands(reply: &Value) -> Vec<SlashCommand> {
    reply
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| {
            Some(SlashCommand {
                name: str_of(c, "name")?.to_owned(),
                description: str_of(c, "description").map(str::to_owned),
                skill: None,
            })
        })
        .collect()
}

// Usage limits (U6)
/// `experimental.usage.limits`' answer: OpenCode Go's meters, then each spending budget.
pub fn usage_limits(reply: &Value) -> Option<ftll_protocol::composer::UsageLimits> {
    use ftll_protocol::composer::{UsageLimits, UsageMeter};
    let data = reply.get("data").filter(|d| !d.is_null())?;
    let workspace = data.get("workspace");
    let account = workspace
        .and_then(|w| str_of(w, "name").or_else(|| str_of(w, "id")))
        .unwrap_or("OpenCode")
        .to_owned();
    let resets = |v: &Value| v.get("resetsAt").and_then(Value::as_f64).map(|ms| ms as i64);
    let mut meters = Vec::new();
    if let Some(go) = data.get("go") {
        for (key, label) in [
            ("rolling", "Rolling"),
            ("weekly", "Weekly"),
            ("monthly", "Monthly"),
        ] {
            let Some(meter) = go.get(key) else { continue };
            meters.push(UsageMeter {
                label: label.into(),
                percent: meter
                    .get("percent")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0)
                    .clamp(0.0, 100.0) as f32,
                limited: meter.get("limited").and_then(Value::as_bool).unwrap_or(false),
                resets_at: resets(meter),
            });
        }
    }
    for budget in data
        .get("budgets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let (Some(limit), Some(spent)) = (
            budget.get("limit").and_then(Value::as_f64),
            budget.get("spent").and_then(Value::as_f64),
        ) else {
            continue;
        };
        let percent = if limit > 0.0 {
            (spent / limit * 100.0).clamp(0.0, 100.0)
        } else {
            100.0
        };
        meters.push(UsageMeter {
            label: format!("Budget ${limit:.0}"),
            percent: percent as f32,
            limited: spent >= limit,
            resets_at: resets(budget),
        });
    }
    Some(UsageLimits {
        account,
        meters,
        url: workspace.and_then(|w| str_of(w, "usageURL")).map(str::to_owned),
    })
}

// `$` skills (U6)
/// `skill.list`'s skills, as commands the `$` menu offers.
pub fn skill_commands(reply: &Value) -> Vec<SlashCommand> {
    reply
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|s| {
            Some(SlashCommand {
                name: str_of(s, "name")?.to_owned(),
                description: str_of(s, "description")
                    .filter(|d| !d.trim().is_empty())
                    .map(str::to_owned),
                skill: Some(str_of(s, "id")?.to_owned()),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftll_backend::Intent;

    #[test]
    fn attachments_become_data_and_file_urls() {
        let prompt = Prompt {
            replay: false,
            text: "look".into(),
            files: vec![
                PromptFile::Bytes {
                    name: "a.txt".into(),
                    mime: "text/plain".into(),
                    data: b"hi".to_vec().into(),
                },
                PromptFile::Path {
                    path: "/work/my app/src".into(),
                },
            ],
            intent: Intent::Start,
            skills: vec!["pdf".into()],
        };
        assert_eq!(
            serde_json::to_value(PromptBody("msg_0001", &prompt)).unwrap(),
            json!({
                "text": "look",
                "id": "msg_0001",
                "delivery": "steer",
                "files": [
                    { "uri": "data:text/plain;base64,aGk=", "name": "a.txt" },
                    { "uri": "file:///work/my%20app/src", "name": "src" },
                ],
                "skills": [{ "id": "pdf" }],
            })
        );
    }

    #[test]
    fn a_session_starts_with_its_model_and_variant() {
        let config = SessionConfig {
            model: None,
            variant: Some("high".into()),
        };
        assert_eq!(
            session_body("/work", Some("opencode/deepseek"), &config).unwrap(),
            json!({
                "location": { "directory": "/work" },
                "model": { "providerID": "opencode", "id": "deepseek", "variant": "high" },
                // Approvals: it asks FTLL before acting.
                "permissions": crate::approvals::fixed_rules(),
            })
        );
    }

    #[test]
    fn models_keep_usable_chat_models_with_their_variants() {
        let models_reply = json!({ "data": [
            { "id": "big-pickle", "providerID": "opencode", "name": "Big Pickle", "enabled": true,
              "status": "active", "variants": [], "capabilities": { "input": ["text"] },
              "limit": { "context": 200000, "output": 32000 } },
            { "id": "flash", "providerID": "opencode", "name": "Flash", "enabled": true,
              "status": "active", "variants": [{ "id": "low" }, { "id": "high" }],
              "capabilities": { "input": ["text", "image"] }, "limit": { "context": 1000, "output": 10 } },
            { "id": "old", "providerID": "opencode", "name": "Old", "enabled": true,
              "status": "deprecated", "variants": [], "capabilities": { "input": ["text"] },
              "limit": { "context": 1, "output": 1 } },
        ]});
        let providers = json!({ "data": [{ "id": "opencode", "name": "OpenCode" }] });
        let default = json!({ "id": "big-pickle", "providerID": "opencode" });
        let listed = models(&models_reply, &providers, Some(&default)).unwrap();
        assert_eq!(listed.default.as_deref(), Some("opencode/big-pickle"));
        let ids: Vec<&str> = listed.models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["opencode/big-pickle", "opencode/flash"]);
        assert_eq!(listed.models[1].variants, ["low", "high"]);
        assert!(listed.models[1].images && !listed.models[0].images);
        assert_eq!(listed.models[0].provider_name, "OpenCode");
        assert_eq!(listed.models[0].context, Some(200_000));
    }

    #[test]
    fn a_reply_without_a_data_list_is_an_error_not_an_empty_catalog() {
        let providers = json!({ "data": [] });
        assert!(models(&json!({ "error": "busy" }), &providers, None).is_err());
        assert!(
            models(&json!({ "data": [] }), &providers, None)
                .unwrap()
                .models
                .is_empty()
        );
    }

    // Usage limits (U6)
    #[test]
    fn usage_limits_read_go_meters_and_budgets_and_none_when_signed_out() {
        assert_eq!(usage_limits(&json!({ "data": null })), None);
        let reply = json!({ "data": {
            "workspace": { "id": "wrk_1", "name": "Team", "usageURL": "https://opencode.ai/usage" },
            "go": {
                "rolling": { "percent": 92.5, "limited": false, "resetsAt": 1000 },
                "weekly": { "percent": 40, "limited": false, "resetsAt": 2000 },
                "monthly": { "percent": 10, "limited": false, "resetsAt": 3000 },
            },
            "budgets": [{ "id": "b", "limit": 20, "spent": 20, "resetsAt": 4000 }],
        }});
        let limits = usage_limits(&reply).unwrap();
        assert_eq!(limits.account, "Team");
        assert_eq!(limits.meters.len(), 4);
        let fullest = limits.fullest().unwrap();
        assert_eq!(
            (fullest.label.as_str(), fullest.limited, fullest.resets_at),
            ("Budget $20", true, Some(4000))
        );
    }

    #[test]
    fn commands_keep_names_and_descriptions() {
        let reply =
            json!({ "data": [{ "name": "review", "description": "review changes" }, { "name": "init" }] });
        assert_eq!(
            commands(&reply),
            [
                SlashCommand {
                    name: "review".into(),
                    description: Some("review changes".into()),
                    skill: None,
                },
                SlashCommand {
                    name: "init".into(),
                    description: None,
                    skill: None,
                },
            ]
        );
        // `$` skills (U6)
        let skills = json!({ "data": [{ "id": "skl_1", "name": "pdf", "description": "", "path": "/s", "content": "" }] });
        assert_eq!(
            skill_commands(&skills),
            [SlashCommand {
                name: "pdf".into(),
                description: None,
                skill: Some("skl_1".into()),
            }]
        );
    }
}
