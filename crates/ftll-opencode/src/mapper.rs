//! OpenCode 2 events (`GET /api/event`) to [`BackendEvent`]s.
//!
//! Pure: no I/O, so the mapping is tested against captured streams. OpenCode reports a tool's name
//! only when its input starts and its result only when it ends, so the mapper keeps each open
//! item's body and always reports the whole item.

use std::collections::HashMap;

use ftll_backend::{BackendEvent, BackendEventKind, SessionId};
use ftll_protocol::{ApprovalDecision, ApprovalId, ItemStatus, RunOutcome, TurnItemBody};
use serde_json::Value;

#[derive(Debug, Default)]
pub struct Mapper {
    /// Items still open, by key.
    items: HashMap<String, TurnItemBody>,
    /// Recently settled items, so a late event for one merges into what is known instead of starting
    /// from nothing, and a stale "running" can't reopen it. Bounded: the oldest go first.
    settled: HashMap<String, TurnItemBody>,
    settled_order: std::collections::VecDeque<String>,
    /// Text read back while still being written. Deltas carry no position, so later ones can't be
    /// placed against it: it waits for its end (or its run's) as stored.
    frozen: std::collections::HashSet<String>,
}

/// Settled items kept per session.
const SETTLED: usize = 512;

fn str_at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    path.iter().try_fold(value, |v, key| v.get(key))?.as_str()
}

fn tool_body(name: &str) -> TurnItemBody {
    match name {
        "shell" | "bash" => TurnItemBody::CommandExecution {
            command: String::new(),
            output: None,
            exit_code: None,
        },
        "edit" | "write" | "patch" | "apply_patch" | "multiedit" => {
            TurnItemBody::FileChange { path: String::new() }
        }
        _ => TurnItemBody::Tool {
            name: name.to_owned(),
            input: Value::Null,
            output: None,
        },
    }
}

/// Fills in what a tool was called with.
fn with_input(body: &mut TurnItemBody, input: Value) {
    match body {
        TurnItemBody::CommandExecution { command, .. } => {
            *command = str_at(&input, &["command"]).unwrap_or_default().to_owned();
        }
        TurnItemBody::FileChange { path } => {
            let found = ["path", "filePath", "file_path"]
                .iter()
                .find_map(|field| str_at(&input, &[field]));
            *path = found.unwrap_or_default().to_owned();
        }
        TurnItemBody::Tool { input: slot, .. } => *slot = input,
        _ => {}
    }
}

/// Fills in how a tool ended. `result` holds `content`, `error` and `metadata`, as both the live
/// event and the stored tool state do.
fn with_result(body: &mut TurnItemBody, result: &Value, failed: bool) {
    let output = if failed {
        str_at(result, &["error", "message"])
            .map(str::to_owned)
            .or_else(|| tool_output(result))
    } else {
        tool_output(result)
    };
    match body {
        TurnItemBody::CommandExecution {
            output: slot,
            exit_code,
            ..
        } => {
            *slot = output;
            *exit_code = result
                .get("metadata")
                .and_then(|m| m.get("exit"))
                .and_then(Value::as_i64)
                .and_then(|code| i32::try_from(code).ok());
        }
        TurnItemBody::Tool { output: slot, .. } => *slot = output,
        _ => {}
    }
}

fn approval(request: &Value) -> Option<(String, TurnItemBody)> {
    let id = str_at(request, &["id"])?;
    let resources = request
        .get("resources")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default();
    let body = TurnItemBody::ApprovalRequest {
        approval: ApprovalId(id.to_owned()),
        action: str_at(request, &["action"]).unwrap_or_default().to_owned(),
        resources,
        decision: None,
    };
    Some((format!("approval:{id}"), body))
}

fn tool_output(data: &Value) -> Option<String> {
    let parts: Vec<&str> = data
        .get("content")?
        .as_array()?
        .iter()
        .filter(|part| part.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}

fn decision(reply: &str) -> Option<ApprovalDecision> {
    match reply {
        "once" => Some(ApprovalDecision::Once),
        "always" => Some(ApprovalDecision::Always),
        "reject" => Some(ApprovalDecision::Reject),
        _ => None,
    }
}

impl Mapper {
    /// Takes in an item read back from OpenCode, so later live events for it build on it: a live
    /// tool result keeps the tool's name and input, a live reply keeps the approval's details.
    pub fn hydrate(&mut self, key: &str, status: ItemStatus, body: &TurnItemBody) {
        if status == ItemStatus::Running {
            // Settled already: a read-back of it still running is older news.
            if !self.settled.contains_key(key) {
                self.items.insert(key.to_owned(), body.clone());
                if matches!(
                    body,
                    TurnItemBody::AssistantMessage { .. } | TurnItemBody::Reasoning { .. }
                ) {
                    self.frozen.insert(key.to_owned());
                }
            }
        } else {
            self.settle(key.to_owned(), body.clone());
        }
    }

    fn settle(&mut self, key: String, body: TurnItemBody) {
        self.items.remove(&key);
        self.frozen.remove(&key);
        if self.settled.insert(key.clone(), body).is_none() {
            self.settled_order.push_back(key);
            while self.settled_order.len() > SETTLED {
                if let Some(oldest) = self.settled_order.pop_front() {
                    self.settled.remove(&oldest);
                }
            }
        }
    }

    /// What is known of `key`: open, or recently settled.
    fn known(&self, key: &str) -> Option<TurnItemBody> {
        self.items.get(key).or_else(|| self.settled.get(key)).cloned()
    }

    /// Whether `event` is about an item that isn't known yet: the first word of work this mapper
    /// hasn't seen begin.
    pub fn is_new_item(&self, event: &Value) -> bool {
        let kind = event.get("type").and_then(Value::as_str).unwrap_or_default();
        let data = event.get("data").unwrap_or(&Value::Null);
        let text_key = |prefix: &str| {
            let message = str_at(data, &["assistantMessageID"]).unwrap_or_default();
            let ordinal = data.get("ordinal").and_then(Value::as_u64).unwrap_or(0);
            format!("{prefix}:{message}:{ordinal}")
        };
        let key = match kind {
            k if k.starts_with("session.text.") => text_key("text"),
            k if k.starts_with("session.reasoning.") => text_key("reasoning"),
            k if k.starts_with("session.tool.") => {
                format!("tool:{}", str_at(data, &["id"]).unwrap_or_default())
            }
            "permission.asked" => format!("approval:{}", str_at(data, &["id"]).unwrap_or_default()),
            "permission.replied" => {
                format!("approval:{}", str_at(data, &["requestID"]).unwrap_or_default())
            }
            _ => return false,
        };
        self.known(&key).is_none()
    }

    /// Forgets open items, as when the server running them is gone. Settled ones stay.
    pub fn forget_open(&mut self) {
        self.items.clear();
        self.frozen.clear();
    }

    /// Maps one decoded event. Events FTLL doesn't show map to nothing.
    pub fn map(&mut self, event: &Value) -> Vec<BackendEvent> {
        let Some(kind) = event.get("type").and_then(Value::as_str) else {
            return Vec::new();
        };
        let data = event.get("data").unwrap_or(&Value::Null);
        let Some(session) = str_at(data, &["sessionID"]) else {
            return Vec::new();
        };
        let session = SessionId(session.to_owned());
        let event_id = event.get("id").and_then(Value::as_str).unwrap_or_default();
        self.map_session(kind, data, event_id)
            .into_iter()
            .map(|kind| BackendEvent {
                session: session.clone(),
                run: None,
                kind,
            })
            .collect()
    }

    fn upsert(&mut self, key: String, status: ItemStatus, body: TurnItemBody) -> BackendEventKind {
        if status == ItemStatus::Running {
            self.items.insert(key.clone(), body.clone());
        } else {
            self.settle(key.clone(), body.clone());
        }
        BackendEventKind::Item { key, status, body }
    }

    fn map_session(&mut self, kind: &str, data: &Value, event_id: &str) -> Vec<BackendEventKind> {
        let text_key = |prefix: &str| {
            let message = str_at(data, &["assistantMessageID"]).unwrap_or_default();
            let ordinal = data.get("ordinal").and_then(Value::as_u64).unwrap_or(0);
            format!("{prefix}:{message}:{ordinal}")
        };
        let tool_key = || format!("tool:{}", str_at(data, &["id"]).unwrap_or_default());
        match kind {
            "session.text.started" | "session.reasoning.started" => {
                let prefix = if kind == "session.text.started" {
                    "text"
                } else {
                    "reasoning"
                };
                if self.known(&text_key(prefix)).is_some() {
                    // Already known, from a read-back: a late start must not reset it.
                    return Vec::new();
                }
                let (key, body) = if kind == "session.text.started" {
                    let body = TurnItemBody::AssistantMessage {
                        text: String::new(),
                        streaming: true,
                    };
                    (text_key("text"), body)
                } else {
                    let body = TurnItemBody::Reasoning {
                        text: String::new(),
                        streaming: true,
                    };
                    (text_key("reasoning"), body)
                };
                vec![self.upsert(key, ItemStatus::Running, body)]
            }
            "session.text.delta" | "session.reasoning.delta" => {
                let key = text_key(if kind == "session.text.delta" {
                    "text"
                } else {
                    "reasoning"
                });
                let delta = str_at(data, &["delta"]).unwrap_or_default().to_owned();
                if self.settled.contains_key(&key) || self.frozen.contains(&key) {
                    // Final already, or read back as it stood: deltas can't be placed against it.
                    return Vec::new();
                }
                let mut out = Vec::new();
                if !self.items.contains_key(&key) {
                    let body = if kind == "session.text.delta" {
                        TurnItemBody::AssistantMessage {
                            text: String::new(),
                            streaming: true,
                        }
                    } else {
                        TurnItemBody::Reasoning {
                            text: String::new(),
                            streaming: true,
                        }
                    };
                    out.push(self.upsert(key.clone(), ItemStatus::Running, body));
                }
                if let Some(body) = self.items.get_mut(&key) {
                    body.append_text(&delta);
                }
                out.push(BackendEventKind::TextDelta { key, text: delta });
                out
            }
            "session.text.ended" | "session.reasoning.ended" => {
                let is_text = kind == "session.text.ended";
                let key = text_key(if is_text { "text" } else { "reasoning" });
                let text = match str_at(data, &["text"]) {
                    Some(text) => text.to_owned(),
                    None => match self.known(&key).as_ref() {
                        Some(
                            TurnItemBody::AssistantMessage { text, .. }
                            | TurnItemBody::Reasoning { text, .. },
                        ) => text.clone(),
                        _ => String::new(),
                    },
                };
                let body = if is_text {
                    TurnItemBody::AssistantMessage {
                        text,
                        streaming: false,
                    }
                } else {
                    TurnItemBody::Reasoning {
                        text,
                        streaming: false,
                    }
                };
                vec![self.upsert(key, ItemStatus::Completed, body)]
            }
            "session.tool.input.started" => {
                if self.known(&tool_key()).is_some() {
                    return Vec::new();
                }
                let name = str_at(data, &["name"]).unwrap_or("tool");
                vec![self.upsert(tool_key(), ItemStatus::Running, tool_body(name))]
            }
            "session.tool.called" => {
                let key = tool_key();
                let input = data.get("input").cloned().unwrap_or(Value::Null);
                let mut body = self.known(&key).unwrap_or_else(|| tool_body("tool"));
                with_input(&mut body, input);
                vec![self.upsert(key, ItemStatus::Running, body)]
            }
            "session.tool.success" | "session.tool.failed" => {
                let key = tool_key();
                let failed = kind == "session.tool.failed";
                let mut body = self.known(&key).unwrap_or_else(|| tool_body("tool"));
                with_result(&mut body, data, failed);
                let status = if failed {
                    ItemStatus::Failed
                } else {
                    ItemStatus::Completed
                };
                vec![self.upsert(key, status, body)]
            }
            "permission.asked" => match approval(data) {
                Some((key, body)) => vec![self.upsert(key, ItemStatus::Running, body)],
                None => Vec::new(),
            },
            "permission.replied" => {
                let Some(id) = str_at(data, &["requestID"]) else {
                    return Vec::new();
                };
                let key = format!("approval:{id}");
                let reply = str_at(data, &["reply"]).and_then(decision);
                let mut body = self.known(&key).unwrap_or(TurnItemBody::ApprovalRequest {
                    approval: ApprovalId(id.to_owned()),
                    action: String::new(),
                    resources: Vec::new(),
                    decision: None,
                });
                if let TurnItemBody::ApprovalRequest { decision, .. } = &mut body {
                    *decision = reply;
                }
                vec![self.upsert(key, ItemStatus::Completed, body)]
            }
            "session.step.failed" => {
                if str_at(data, &["error", "type"]) == Some("aborted") {
                    return Vec::new();
                }
                let message = str_at(data, &["error", "message"]).unwrap_or("The step failed.");
                let body = TurnItemBody::Error {
                    message: message.to_owned(),
                };
                vec![self.upsert(format!("error:{event_id}"), ItemStatus::Failed, body)]
            }
            "session.execution.succeeded" => vec![BackendEventKind::RunFinished {
                outcome: RunOutcome::Completed,
            }],
            "session.execution.failed" => {
                let message = str_at(data, &["error", "message"])
                    .unwrap_or("The run failed.")
                    .to_owned();
                vec![BackendEventKind::RunFinished {
                    outcome: RunOutcome::Failed { message },
                }]
            }
            "session.execution.interrupted" => {
                let reason = str_at(data, &["reason"]).unwrap_or("user").to_owned();
                vec![BackendEventKind::RunFinished {
                    outcome: RunOutcome::Interrupted { reason },
                }]
            }
            "session.renamed" => match str_at(data, &["title"]) {
                Some(title) => vec![BackendEventKind::Renamed {
                    title: title.to_owned(),
                }],
                None => Vec::new(),
            },
            _ => Vec::new(),
        }
    }
}

/// Whether a stored message is an idle marker: OpenCode writes one as each busy period ends
/// (except an interruption by its own shutdown).
pub fn is_idle(message: &Value) -> bool {
    message.get("type").and_then(Value::as_str) == Some("idle")
}

/// Stored messages (newest first) cut into busy periods at their idle markers: the periods that
/// ended, oldest first, each newest first with its marker; then what came after the last marker,
/// newest first, which belongs to a period still going (or one that died without a marker).
pub fn periods(messages: &[Value]) -> (Vec<Vec<Value>>, Vec<Value>) {
    let first_marker = messages.iter().position(is_idle).unwrap_or(messages.len());
    let open = messages[..first_marker].to_vec();
    let mut ended = Vec::new();
    let mut rest = &messages[first_marker..];
    while let Some(marker) = rest.first() {
        let next = rest[1..].iter().position(is_idle).map_or(rest.len(), |i| i + 1);
        let mut period = vec![marker.clone()];
        period.extend(rest[1..next].iter().cloned());
        ended.push(period);
        rest = &rest[next..];
    }
    ended.reverse();
    (ended, open)
}

/// What OpenCode has stored for a run FTLL lost sight of while its event stream was down.
#[derive(Debug, Default, PartialEq)]
pub struct Recovered {
    /// Items as they stand, under the keys live events use, so either copy lands on the same item.
    pub items: Vec<BackendEventKind>,
    /// How the run ended, or `None` while OpenCode is still running it.
    pub outcome: Option<RunOutcome>,
    /// Something was still being written and left out; read the run again once it ends.
    pub unsettled: bool,
}

/// Reads a busy period back from its stored messages (newest first; see [`periods`]) and the
/// session's pending permission requests.
///
/// While the run is still `active`, only what is settled is restored: finished replies, tools that
/// ran or failed, tools still running, and pending approvals. A reply still being written arrives
/// whole with its live `text.ended`, so restoring part of it could only duplicate text.
///
/// Live events number text and reasoning parts per kind within a message (`ordinal`); captures from
/// OpenCode 2.4.6 agree. Were that wrong for a message with both, a recovered part would land as a
/// second item next to the streamed one rather than replace it.
pub fn recover(messages: &[Value], permissions: &[Value], active: bool) -> Recovered {
    let run: Vec<&Value> = messages.iter().collect();
    let mut items = Vec::new();
    let mut unsettled = false;
    for message in run.iter().rev() {
        if message.get("type").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let id = str_at(message, &["id"]).unwrap_or_default();
        let completed = !active || message.pointer("/time/completed").is_some();
        let (mut texts, mut thoughts) = (0, 0);
        let parts: &[Value] = message
            .get("content")
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice);
        for (index, part) in parts.iter().enumerate() {
            // A part with another after it is finished, even in a message still being written.
            let settled = completed || index + 1 < parts.len();
            let text = || str_at(part, &["text"]).unwrap_or_default().to_owned();
            let (key, status, body) = match part.get("type").and_then(Value::as_str) {
                Some("text") => {
                    texts += 1;
                    let body = TurnItemBody::AssistantMessage {
                        text: text(),
                        streaming: false,
                    };
                    (format!("text:{id}:{}", texts - 1), ItemStatus::Completed, body)
                }
                Some("reasoning") => {
                    thoughts += 1;
                    let body = TurnItemBody::Reasoning {
                        text: text(),
                        streaming: false,
                    };
                    (
                        format!("reasoning:{id}:{}", thoughts - 1),
                        ItemStatus::Completed,
                        body,
                    )
                }
                Some("tool") => {
                    let Some(tool) = str_at(part, &["id"]) else {
                        continue;
                    };
                    let state = part.get("state").unwrap_or(&Value::Null);
                    let mut body = tool_body(str_at(part, &["name"]).unwrap_or("tool"));
                    with_input(&mut body, state.get("input").cloned().unwrap_or(Value::Null));
                    let status = match str_at(state, &["status"]) {
                        Some("completed") => ItemStatus::Completed,
                        Some("error") => ItemStatus::Failed,
                        Some("running") if active => ItemStatus::Running,
                        // Still streaming its input: the live events will say what it is.
                        _ => {
                            unsettled |= active;
                            continue;
                        }
                    };
                    if status != ItemStatus::Running {
                        with_result(&mut body, state, status == ItemStatus::Failed);
                    }
                    items.push(BackendEventKind::Item {
                        key: format!("tool:{tool}"),
                        status,
                        body,
                    });
                    continue;
                }
                _ => continue,
            };
            if settled {
                items.push(BackendEventKind::Item { key, status, body });
            } else {
                // Still being written: restored as it stands, streaming. Its live end completes
                // it, or (if that came before the read) the run's end closes it as stored.
                unsettled = true;
                let body = match body {
                    TurnItemBody::AssistantMessage { text, .. } => TurnItemBody::AssistantMessage {
                        text,
                        streaming: true,
                    },
                    TurnItemBody::Reasoning { text, .. } => TurnItemBody::Reasoning {
                        text,
                        streaming: true,
                    },
                    other => other,
                };
                items.push(BackendEventKind::Item {
                    key,
                    status: ItemStatus::Running,
                    body,
                });
            }
        }
    }
    if active {
        for (key, body) in permissions.iter().filter_map(approval) {
            items.push(BackendEventKind::Item {
                key,
                status: ItemStatus::Running,
                body,
            });
        }
        return Recovered {
            items,
            outcome: None,
            unsettled,
        };
    }
    let ended = run
        .first()
        .filter(|m| m.get("type").and_then(Value::as_str) == Some("idle"));
    let outcome = match ended.and_then(|m| str_at(m, &["outcome"])) {
        Some("succeeded") => RunOutcome::Completed,
        Some("failed") => RunOutcome::Failed {
            message: "The run failed.".into(),
        },
        Some(_) => RunOutcome::Interrupted {
            reason: "user".into(),
        },
        // OpenCode writes an idle marker whenever a run ends; a run that stopped without one
        // died with its server.
        None => RunOutcome::Failed {
            message: "OpenCode stopped before this run finished.".into(),
        },
    };
    Recovered {
        items,
        outcome: Some(outcome),
        unsettled: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(key: &str, status: ItemStatus, body: TurnItemBody) -> BackendEventKind {
        BackendEventKind::Item {
            key: key.into(),
            status,
            body,
        }
    }

    fn reply(text: &str) -> TurnItemBody {
        TurnItemBody::AssistantMessage {
            text: text.into(),
            streaming: false,
        }
    }

    #[test]
    fn a_run_that_ended_unseen_is_recovered_from_its_messages() {
        let messages = [
            json!({"id": "msg_idle", "type": "idle", "outcome": "succeeded"}),
            json!({"id": "msg_a", "type": "assistant", "content": [
                {"type": "reasoning", "text": "Thinking it over"},
                {"type": "text", "text": "pong"}
            ]}),
            json!({"id": "msg_u", "type": "user", "text": "Reply with exactly: pong"}),
        ];
        let thought = TurnItemBody::Reasoning {
            text: "Thinking it over".into(),
            streaming: false,
        };
        assert_eq!(
            recover(&messages, &[], false),
            Recovered {
                items: vec![
                    item("reasoning:msg_a:0", ItemStatus::Completed, thought),
                    item("text:msg_a:0", ItemStatus::Completed, reply("pong")),
                ],
                outcome: Some(RunOutcome::Completed),
                unsettled: false,
            }
        );
    }

    /// Stored tool parts as OpenCode 2.4.6 returns them from `session.message.list`.
    #[test]
    fn stored_tools_come_back_with_their_outcome() {
        let messages = [
            json!({"id": "msg_idle", "type": "idle", "outcome": "succeeded"}),
            json!({"id": "msg_a", "type": "assistant", "time": {"created": 1, "completed": 2}, "content": [
                {"type": "tool", "id": "t-shell", "name": "shell", "executed": false,
                 "state": {"status": "completed", "input": {"command": "echo probe-tool"},
                           "content": [{"type": "text", "text": "probe-tool\n"}],
                           "metadata": {"status": "completed", "truncated": false, "exit": 0}},
                 "time": {"created": 1, "ran": 1, "completed": 2}},
                {"type": "tool", "id": "t-read", "name": "read", "executed": false,
                 "state": {"status": "error", "input": {"path": "/nope"},
                           "error": {"type": "unknown", "message": "no such file"}},
                 "time": {"created": 1}}
            ]}),
            json!({"id": "msg_u", "type": "user", "text": "go"}),
        ];
        let recovered = recover(&messages, &[], false);
        assert_eq!(
            recovered.items,
            [
                item(
                    "tool:t-shell",
                    ItemStatus::Completed,
                    TurnItemBody::CommandExecution {
                        command: "echo probe-tool".into(),
                        output: Some("probe-tool\n".into()),
                        exit_code: Some(0),
                    }
                ),
                item(
                    "tool:t-read",
                    ItemStatus::Failed,
                    TurnItemBody::Tool {
                        name: "read".into(),
                        input: json!({"path": "/nope"}),
                        output: Some("no such file".into()),
                    }
                ),
            ]
        );
    }

    #[test]
    fn a_still_active_run_gets_what_settled_and_its_pending_approvals_but_no_end() {
        let messages = [
            json!({"id": "msg_b", "type": "assistant", "time": {"created": 3}, "content": [
                {"type": "text", "text": "Writing the file."},
                {"type": "tool", "id": "t-write", "name": "write", "executed": false,
                 "state": {"status": "running", "input": {"path": "made.txt", "content": "hi"}, "metadata": {}},
                 "time": {"created": 3, "ran": 3}}
            ]}),
            json!({"id": "msg_a", "type": "assistant", "time": {"created": 1, "completed": 2}, "content": [
                {"type": "text", "text": "pong"}
            ]}),
            json!({"id": "msg_u", "type": "user", "text": "go"}),
        ];
        let permissions = [json!({
            "id": "per_1", "sessionID": "ses_1", "action": "edit", "resources": ["made.txt"],
            "save": ["*"], "source": {"type": "tool", "messageID": "msg_b", "id": "t-write"}
        })];
        let recovered = recover(&messages, &permissions, true);
        assert_eq!(recovered.outcome, None, "OpenCode is still running it");
        assert_eq!(
            recovered.items,
            [
                item("text:msg_a:0", ItemStatus::Completed, reply("pong")),
                // Model output comes part by part: text with a tool call after it is finished.
                item("text:msg_b:0", ItemStatus::Completed, reply("Writing the file.")),
                item(
                    "tool:t-write",
                    ItemStatus::Running,
                    TurnItemBody::FileChange {
                        path: "made.txt".into()
                    }
                ),
                item(
                    "approval:per_1",
                    ItemStatus::Running,
                    TurnItemBody::ApprovalRequest {
                        approval: ApprovalId("per_1".into()),
                        action: "edit".into(),
                        resources: vec!["made.txt".into()],
                        decision: None,
                    }
                ),
            ]
        );
        assert!(!recovered.unsettled);
    }

    #[test]
    fn a_reply_still_being_written_comes_back_streaming() {
        let messages = [
            json!({"id": "msg_b", "type": "assistant", "time": {"created": 3}, "content": [
                {"type": "text", "text": "still being writ"}
            ]}),
            json!({"id": "msg_u", "type": "user", "text": "go"}),
        ];
        let recovered = recover(&messages, &[], true);
        let streaming = TurnItemBody::AssistantMessage {
            text: "still being writ".into(),
            streaming: true,
        };
        assert_eq!(
            recovered.items,
            [item("text:msg_b:0", ItemStatus::Running, streaming)]
        );
        assert!(recovered.unsettled);
    }

    #[test]
    fn stored_messages_split_into_busy_periods_at_idle_markers() {
        // Newest first: a period going (a wake joined it), one that ended, and one before it.
        let messages = [
            json!({"id": "m7", "type": "assistant"}),
            json!({"id": "m6", "type": "synthetic"}),
            json!({"id": "m5", "type": "user"}),
            json!({"id": "m4", "type": "idle", "outcome": "succeeded"}),
            json!({"id": "m3", "type": "assistant"}),
            json!({"id": "m2", "type": "user"}),
            json!({"id": "m1", "type": "idle", "outcome": "interrupted"}),
            json!({"id": "m0", "type": "assistant"}),
        ];
        let (ended, open) = periods(&messages);
        let ids = |list: &[Value]| {
            list.iter()
                .map(|m| m["id"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(&open),
            ["m7", "m6", "m5"],
            "a synthetic message doesn't split a period"
        );
        assert_eq!(ended.len(), 2);
        assert_eq!(ids(&ended[0]), ["m1", "m0"], "oldest first");
        assert_eq!(ids(&ended[1]), ["m4", "m3", "m2"]);
    }
}
