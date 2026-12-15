//! Imported text is history the user can read. A fresh backend session starts after it,
//! as it does after /clear. Never turn text in a local file into backend instructions.

use crate::threads;
use ftll_protocol::transcript::{self, Message, Role};
use ftll_protocol::{ErrorCode, Event, ItemStatus, RpcError, Thread, TurnItem, TurnItemBody};

pub(super) fn title(messages: &[Message]) -> Result<String, RpcError> {
    transcript::validate(messages).map_err(|why| RpcError::new(ErrorCode::BadRequest, why))?;
    let first = messages
        .iter()
        .find(|m| m.role == Role::User)
        .unwrap_or(&messages[0]);
    let words = first.text.split_whitespace().collect::<Vec<_>>().join(" ");
    Ok(words.chars().take(72).collect())
}

pub(super) fn creation(thread: &Thread, history: Vec<Message>) -> Vec<Event> {
    let mut events = vec![Event::ThreadCreated {
        thread: thread.clone(),
    }];
    if history.is_empty() {
        return events;
    }
    let boundary = history.len() as u64;
    let bodies = history.into_iter().map(|m| match m.role {
        Role::User => TurnItemBody::UserMessage {
            text: m.text,
            attachments: Vec::new(),
        },
        Role::Assistant => TurnItemBody::AssistantMessage {
            text: m.text,
            streaming: false,
        },
    });
    let notice = TurnItemBody::SystemNotice {
        message: "Imported conversation. The new agent sees this history only if you share it.".into(),
    };
    for (ordinal, body) in bodies.chain([notice]).enumerate() {
        events.push(Event::ItemUpserted {
            item: TurnItem {
                id: threads::new_item_id(),
                thread: thread.id.clone(),
                run: None,
                ordinal: ordinal as u64,
                status: ItemStatus::Completed,
                body,
                parent: None,
                started_at: None,
                ended_at: None,
            },
        });
    }
    events.push(Event::ThreadSessionStarted {
        thread: thread.id.clone(),
        ordinal: boundary,
    });
    events
}
