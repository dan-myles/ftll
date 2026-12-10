//! The composer's OpenCode calls: sessions with a model, variant and agent, prompts with files,
//! models, slash commands, compaction and rewind. The bodies and replies are pure functions, tested
//! without a server.

use std::collections::HashMap;

use base64::display::Base64Display;
use ftll_backend::{BackendError, MessageRef, Models, Prompt, PromptFile, Result, SessionConfig, SessionId};
use ftll_protocol::{InteractionMode, ModelInfo, SlashCommand};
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
            None if self.default_model(directory).await?.is_none() => Some(FALLBACK_MODEL.to_owned()),
            None => None,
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
        Ok(commands(&reply))
    }

    /// Switches the session's model (when `config` names one) and agent.
    pub async fn configure(&self, session: &SessionId, config: &SessionConfig) -> Result<()> {
        if let Some(model) = &config.model {
            let body = json!({ "model": model_with_variant(model, config.variant.as_deref())? });
            let path = format!("/api/session/{session}/model");
            self.empty(
                "session.switchModel",
                self.request(Method::POST, &path).json(&body),
            )
            .await?;
        }
        let path = format!("/api/session/{session}/agent");
        let body = json!({ "agent": agent(config.mode) });
        self.empty(
            "session.switchAgent",
            self.request(Method::POST, &path).json(&body),
        )
        .await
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

/// OpenCode's agent for each interaction mode.
pub fn agent(mode: InteractionMode) -> &'static str {
    match mode {
        InteractionMode::Default => "build",
        InteractionMode::Plan => "plan",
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
        "agent": agent(config.mode),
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
        default: default.and_then(model_id),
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
            })
        );
    }

    #[test]
    fn a_session_starts_with_its_model_variant_and_agent() {
        let config = SessionConfig {
            model: None,
            variant: Some("high".into()),
            mode: InteractionMode::Plan,
        };
        assert_eq!(
            session_body("/work", Some("opencode/deepseek"), &config).unwrap(),
            json!({
                "location": { "directory": "/work" },
                "agent": "plan",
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

    #[test]
    fn commands_keep_names_and_descriptions() {
        let reply =
            json!({ "data": [{ "name": "review", "description": "review changes" }, { "name": "init" }] });
        assert_eq!(
            commands(&reply),
            [
                SlashCommand {
                    name: "review".into(),
                    description: Some("review changes".into())
                },
                SlashCommand {
                    name: "init".into(),
                    description: None
                },
            ]
        );
    }
}
