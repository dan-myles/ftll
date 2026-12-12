//! Portable conversation history. Only text crosses this boundary, never another
//! agent's tools, permissions, paths, system prompts or running session.

use serde::{Deserialize, Serialize};

pub const MAX_MESSAGES: usize = 512;
pub const MAX_TEXT: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub text: String,
}

pub fn validate(messages: &[Message]) -> Result<(), &'static str> {
    if messages.is_empty() || messages.len() > MAX_MESSAGES {
        return Err("Choose a conversation with 1 to 512 messages.");
    }
    let mut left = MAX_TEXT;
    for m in messages {
        left = left
            .checked_sub(m.text.len())
            .ok_or("Conversations can contain up to 256 KB of text.")?;
        if m.text.trim().is_empty() || m.text.contains('\0') {
            return Err("Each message needs readable text.");
        }
    }
    Ok(())
}
