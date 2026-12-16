//! Read only the file or folder the user chose. Never discover agent directories automatically.
//! Each format has its own allowlist. In particular, Codex also logs system instructions,
//! tool calls and a second representation of the same assistant text.

use ftll_protocol::transcript::{self, MAX_MESSAGES, MAX_TEXT, Message, Role};
use serde_json::Value;

mod folder;
pub(crate) use folder::list;
pub use folder::{Batch, Session, Sessions};
pub use tokio::sync::oneshot::error::TryRecvError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    /// Preview metadata stays on this device.
    pub agent: &'static str,
    pub path: String,
    pub messages: Vec<Message>,
    /// Only the newest complete messages fit.
    pub shortened: bool,
}

pub fn read(path: &std::path::Path) -> Result<Conversation, String> {
    use crate::device::{Budget, LocalFile, read_local};
    let LocalFile::File { data, .. } =
        read_local(path, &Budget::new(ftll_protocol::composer::MAX_ATTACHMENT_BYTES))?
    else {
        return Err("Choose a session file instead of a folder.".into());
    };
    let mut conversation = parse(&data)?;
    let path = std::env::home_dir()
        .and_then(|home| path.strip_prefix(home).ok())
        .map_or_else(
            || path.display().to_string(),
            |rest| format!("~/{}", rest.display()),
        );
    conversation.path = path.chars().filter(|c| !c.is_control()).collect();
    Ok(conversation)
}

fn role(name: &str) -> Option<Role> {
    match name {
        "user" => Some(Role::User),
        "assistant" => Some(Role::Assistant),
        _ => None,
    }
}

fn text(value: &Value) -> Option<String> {
    if let Some(s) = value.as_str() {
        return Some(s.to_owned());
    }
    let parts = value.as_array()?;
    let words: Vec<_> = parts
        .iter()
        .filter(|p| matches!(p["type"].as_str(), Some("text" | "input_text" | "output_text")))
        .filter_map(|p| p["text"].as_str())
        .collect();
    Some(words.join("\n"))
}

fn extract(row: &Value) -> Option<(Role, String, bool)> {
    // ACP session/update notifications, as recorded by clients that save the stream.
    if row["method"] == "session/update" {
        let update = &row["params"]["update"];
        let author = match update["sessionUpdate"].as_str()? {
            "user_message_chunk" => Role::User,
            "agent_message_chunk" => Role::Assistant,
            _ => return None,
        };
        let part = &update["content"];
        if part["type"] != "text" {
            return None;
        }
        return Some((author, part["text"].as_str()?.to_owned(), true));
    }
    let message = match row["type"].as_str()? {
        // Claude Code and Pi
        "user" | "assistant" | "message" if row["isMeta"] != true && row["isSidechain"] != true => {
            &row["message"]
        }
        // Codex rollouts
        "response_item" if row["payload"]["type"] == "message" => &row["payload"],
        _ => return None,
    };
    Some((
        role(message["role"].as_str()?)?,
        text(&message["content"])?,
        false,
    ))
}

fn parse(data: &[u8]) -> Result<Conversation, String> {
    use std::collections::VecDeque;
    let mut messages: VecDeque<Message> = VecDeque::new();
    let mut used = 0;
    let mut shortened = false;
    let mut chunked = false;
    let mut agent = None;
    let mut session = None;
    let mut push = |row: Value| -> Result<(), String> {
        let Some((role, text, chunk)) = extract(&row) else {
            return Ok(());
        };
        if text.is_empty() || (!chunk && text.trim().is_empty()) {
            return Ok(());
        }
        let source = if chunk {
            "ACP"
        } else {
            match row["type"].as_str() {
                Some("message") => "Pi",
                Some("response_item") => "Codex",
                _ => "Claude Code",
            }
        };
        if chunk
            && let Some(id) = row["params"]["sessionId"].as_str()
            && session.get_or_insert_with(|| id.to_owned()) != id
        {
            return Err("Choose an ACP log with a single session.".into());
        }
        let previous = agent.get_or_insert(source);
        if *previous != source {
            *previous = "Mixed";
        }
        used += text.len();
        if chunk
            && chunked
            && let Some(last) = messages.back_mut()
            && last.role == role
        {
            last.text.push_str(&text);
        } else {
            messages.push_back(Message { role, text });
        }
        chunked = chunk;
        while used > MAX_TEXT || messages.len() > MAX_MESSAGES {
            if messages.len() == 1 {
                return Err("A single message is over the 256 KB import limit.".into());
            }
            if let Some(first) = messages.pop_front() {
                used -= first.text.len();
                shortened = true;
            }
        }
        Ok(())
    };
    // Stream records rather than allocating a JSON tree for a session's tool output.
    for row in serde_json::Deserializer::from_slice(data).into_iter::<Value>() {
        push(row.map_err(|e| format!("Could not read the session near line {}.", e.line()))?)?;
    }
    let messages: Vec<_> = messages
        .into_iter()
        .filter(|m| !m.text.trim().is_empty())
        .collect();
    if messages.is_empty() {
        return Err("No conversation found. Choose a Claude Code, Codex or Pi JSONL file or an ACP session/update log.".into());
    }
    transcript::validate(&messages)?;
    Ok(Conversation {
        agent: agent.unwrap_or("Agent"),
        path: String::new(),
        messages,
        shortened,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_only_conversation_text_and_coalesces_acp_chunks() {
        let data = br#"
{"type":"user","message":{"role":"user","content":"First"}}
{"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"private"},{"type":"text","text":"Second"}]}}
{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"ignore"}]}}
{"type":"event_msg","payload":{"type":"agent_message","message":"duplicate"}}
{"type":"response_item","payload":{"type":"message","role":"developer","content":[{"type":"input_text","text":"instructions"}]}}
{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Third"}]}}
{"type":"message","message":{"role":"assistant","content":[{"type":"text","text":"Fourth"}]}}
{"method":"session/update","params":{"update":{"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"Next"}}}}
{"method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Two "}}}}
{"method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"words"}}}}
"#;
        let imported = parse(data).unwrap();
        let words: Vec<_> = imported
            .messages
            .iter()
            .map(|m| (m.role, m.text.as_str()))
            .collect();
        use Role::*;
        assert_eq!(
            words,
            [
                (User, "First"),
                (Assistant, "Second"),
                (User, "Third"),
                (Assistant, "Fourth"),
                (User, "Next"),
                (Assistant, "Two words")
            ]
        );
        assert!(parse(b"{}\n{").is_err());
        let mixed = br#"
{"method":"session/update","params":{"sessionId":"a","update":{"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"One"}}}}
{"method":"session/update","params":{"sessionId":"b","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Two"}}}}
"#;
        assert!(parse(mixed).unwrap_err().contains("single session"));
        let many = br#"{"type":"user","message":{"role":"user","content":"Hi"}}
"#
        .repeat(MAX_MESSAGES + 1);
        let clipped = parse(&many).unwrap();
        assert_eq!(clipped.agent, "Claude Code");
        assert!(clipped.shortened);
        assert_eq!(clipped.messages.len(), MAX_MESSAGES);
    }
}
