//! Explain decisions whose actions FTLL owns. Tool authors supply their own
//! cards before submission. Older persisted requests must still be answerable.

use ftll_protocol::TurnItemBody;
use ftll_protocol::queue::{Decision, Entry, Evidence, OptionChange};

pub(super) fn explain(entry: &Entry) -> Option<Box<Decision>> {
    let mut options = Vec::new();
    let mut change = |label: &str, consequence: &str| {
        options.push(OptionChange {
            label: label.into(),
            consequence: consequence.into(),
            diagram: None,
        });
    };
    let mut context = entry.detail.clone();
    let why = match entry.key.split(':').next()? {
        "approval" => {
            let TurnItemBody::ApprovalRequest {
                action,
                resources,
                always,
                ..
            } = &entry.item.as_ref()?.body
            else {
                return None;
            };
            context = format!(
                "{} requested {action} for {}.",
                entry.machine.as_ref()?,
                resources.join(", ")
            );
            change("Allow once", "Run this request and ask again next time.");
            if !always.is_empty() {
                change(
                    "Always allow",
                    &format!(
                        "Run this request and remember permission for {}.",
                        always.join(", ")
                    ),
                );
            }
            change("Deny", "Refuse this request and send the refusal to the agent.");
            "This action falls outside the permissions you gave the thread."
        }
        "input" => {
            let TurnItemBody::UserInputRequest { questions, .. } = &entry.item.as_ref()?.body else {
                return None;
            };
            context = format!(
                "The agent is waiting for your answers to {} question(s).",
                questions.len()
            );
            for q in questions {
                for option in &q.options {
                    let reply = format!("Send “{}” as the answer to “{}”.", option.value, q.question);
                    change(
                        &option.label,
                        option
                            .description
                            .as_deref()
                            .filter(|d| !d.is_empty())
                            .unwrap_or(&reply),
                    );
                }
            }
            "The agent stopped to ask for your preference before continuing."
        }
        "alert" if entry.key.starts_with("alert:breaker:") => {
            change(super::RESUME, "Reset the stop and let the swarm take new work.");
            change("Dismiss", "Leave the swarm stopped.");
            "The swarm hit its limit. Only you can restart it early."
        }
        "board" if entry.key.starts_with("board:grant:") => {
            change(
                crate::hub::board::queue::GRANT,
                "Raise this task’s limit by one round and notify the worker.",
            );
            change(
                "Dismiss",
                "Keep the current limit and tell the worker you declined.",
            );
            "The worker has used its review allowance. Only you can extend it."
        }
        "dream" => {
            change(
                "Keep them",
                "Leave the tasks on the Board and keep the habits on probation.",
            );
            change("Dismiss them", "Cancel these tasks and discard these habits.");
            change("Dismiss", "Close the request without changing tasks or habits.");
            "These proposals came from a dream. Only you can decide which ones become ongoing work."
        }
        "ask" if entry.push_hooks.is_some() => {
            context = entry.title.clone();
            change("Decline", "Stop the push.");
            change("Allow once", "Run these hooks for this push only.");
            change(
                "Push without hooks",
                "Send the changes without running the hooks.",
            );
            change(
                "Always allow these hooks in this project",
                "Run the hooks now and remember this set for the project.",
            );
            "These hooks run project code on your machine and need your permission."
        }
        "ask" if entry.secret_name.is_some() => {
            context = entry.title.clone();
            change(
                "Save to vault",
                "Save the value in the vault and send the agent only the outcome.",
            );
            change("Decline", "Leave the vault unchanged.");
            "Only you can supply the private value."
        }
        "ask" if entry.key.starts_with("ask:build:") => {
            context = entry.title.clone();
            change("Allow once", "Queue this build. Ask again for the next build.");
            change(
                "Always for this thread",
                "Queue this build and allow future builds from this thread.",
            );
            change("Decline", "Do not queue the build.");
            "This thread has no permission to run builds on your hosts."
        }
        "ask" if entry.key.starts_with("ask:vault:") => {
            context = entry.title.clone();
            change("Decline", "Leave the command unstarted.");
            change("Allow once", "Run this command once with the listed environment.");
            "This thread needs permission to run with private configuration."
        }
        "chief" => {
            change("Approve", "Run the exact command shown below once.");
            change("Decline", "Do not run the command. Tell Construct you declined.");
            "This action exceeds Construct's authority."
        }
        "notice" | "ask" if entry.options.is_empty() && !entry.other => return None,
        "notice" | "ask" | "board" | "artifact" => {
            for option in &entry.options {
                change(option, &format!("Send “{option}” back to the author."));
            }
            if entry.other {
                change("Reply", "Send your answer to the author.");
            }
            change("Dismiss", "Close the request without choosing an option.");
            "The author asked for your input before proceeding."
        }
        _ => return None,
    };
    if context.is_empty() {
        context.clone_from(&entry.title);
    }
    Some(Box::new(Decision {
        question: entry.title.clone(),
        context,
        links: vec![Evidence::Source {
            label: if entry.thread.is_some() {
                "Source thread"
            } else {
                "Project"
            }
            .into(),
        }],
        options,
        recommendation: None,
        why_human: why.into(),
    }))
}
