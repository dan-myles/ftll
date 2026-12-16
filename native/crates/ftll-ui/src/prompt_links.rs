//! Prompt links (N2): review the destination and text before opening a new thread.
//! A link never sends anything. The user can edit the draft before sending.
//!
//! The project is named by id or by name (either case); without one, the new thread goes where
//! New thread would. The prompt waits for the commander's projects when the link comes before
//! them, and lands in the draft when the reply that opens the new thread arrives, bound to that
//! request, so a thread opened some other way never takes it.
//!
//! Copy prompt link (⌘K) makes one from the open thread's draft.

use crate::i18n::Translate;
use ftll_protocol::{ProjectId, RequestId};
use rune::Tx;

use crate::app::State;

/// A prompt link's query, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptLink {
    pub prompt: String,
    /// The project, by id or name, as written.
    pub project: Option<String>,
}

/// A prompt on its way into a new thread's draft.
#[derive(Debug, Clone)]
pub enum Pending {
    Projects(PromptLink),
    Review { project: ProjectId, prompt: String },
    Opening { request: RequestId, prompt: String },
}

/// Reads the part of a link after `ftll://new`: `?prompt=…&project=…`, percent-encoded.
pub fn parse(rest: &str) -> Result<PromptLink, String> {
    parse_in(crate::theme::Language::English, rest)
}

pub(crate) fn parse_in(language: crate::theme::Language, rest: &str) -> Result<PromptLink, String> {
    let query = rest
        .strip_prefix('/')
        .unwrap_or(rest)
        .strip_prefix('?')
        .unwrap_or("");
    let mut prompt = None;
    let mut project = None;
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = decode(value).ok_or(language.tr("That prompt link isn't encoded properly."))?;
        match key {
            "prompt" if prompt.is_none() => prompt = Some(value),
            "project" if project.is_none() => project = Some(value),
            "prompt" | "project" => return Err(language.tr("This link repeats a prompt or project.").into()),
            // Unknown keys are left alone, so later links still open here.
            _ => {}
        }
    }
    let prompt = prompt
        .filter(|p| !p.trim().is_empty())
        .ok_or(language.tr("That prompt link has no prompt."))?;
    if prompt.chars().count() > ftll_protocol::composer::MAX_PROMPT_CHARS {
        return Err(language
            .tr("That prompt link's prompt is longer than a message can be.")
            .into());
    }
    if prompt
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(language
            .tr("This prompt contains unsupported control characters.")
            .into());
    }
    let project = project.map(|p| p.trim().to_owned()).filter(|p| !p.is_empty());
    if project
        .as_ref()
        .is_some_and(|p| p.len() > 256 || p.chars().any(char::is_control))
    {
        return Err(language.tr("This link has an invalid project name.").into());
    }
    Ok(PromptLink { prompt, project })
}

/// Percent-decoding with `+` as a space; `None` for a bad escape or text that isn't UTF-8.
fn decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
                if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return None;
                }
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// `value` percent-encoded for a query: letters, digits and `-._~` as they are.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The link that opens a new thread in `project` with `prompt` in its draft.
pub fn link(project: &ProjectId, prompt: &str) -> String {
    format!(
        "ftll://new?project={}&prompt={}",
        encode(&project.0),
        encode(prompt)
    )
}

impl State {
    /// Resolve the destination and show the prompt before starting a thread.
    pub fn follow_prompt(&mut self, link: PromptLink) {
        self.prompt_link = Some(Pending::Projects(link));
        self.prompt_poll();
    }

    pub(crate) fn prompt_poll(&mut self) -> bool {
        if self.store.shell.seq.is_none() || !matches!(self.prompt_link, Some(Pending::Projects(_))) {
            return false;
        }
        let Some(Pending::Projects(link)) = self.prompt_link.take() else {
            return false;
        };
        let project = if let Some(name) = link.project {
            let projects = &self.store.shell.projects;
            let mut by_name = projects.iter().filter(|p| p.name.eq_ignore_ascii_case(&name));
            if let Some(exact) = projects.iter().find(|p| p.id.0 == name) {
                Some(exact.id.clone())
            } else if let Some(found) = by_name.next() {
                if by_name.next().is_some() {
                    self.notice = Some(
                        self.tr("Several projects share this name. Use the project ID in the link.")
                            .into(),
                    );
                    return true;
                }
                Some(found.id.clone())
            } else {
                self.notice = Some(self.tr("This construct doesn't have the linked project.").into());
                return true;
            }
        } else {
            self.new_thread_destination()
        };
        let Some(project) = project else {
            self.notice = Some(self.tr("Add a project before opening a prompt link.").into());
            return true;
        };
        self.prompt_link = Some(Pending::Review {
            project,
            prompt: link.prompt,
        });
        true
    }

    pub(crate) fn open_prompt_draft(&mut self) {
        let Some(Pending::Review { .. }) = self.prompt_link.as_ref() else {
            return;
        };
        let Some(Pending::Review { project, prompt }) = self.prompt_link.take() else {
            return;
        };
        if !self.store.shell.projects.iter().any(|p| p.id == project) {
            self.notice = Some(self.tr("This construct doesn't have the linked project.").into());
            return;
        }
        self.start_draft(project, prompt);
    }

    pub(crate) fn start_draft(&mut self, project: ProjectId, prompt: String) {
        self.sidebar.settings = false;
        self.machines.open = false;
        self.close_picker();
        let before = self.opening();
        self.new_thread(project);
        // Keep the prompt on this picker until it sends its own request. Closing drops it.
        if let Some(picker) = &mut self.machines.picker {
            picker.prompt = Some(prompt);
        } else if self.opening() != before {
            self.bind_prompt(prompt);
        }
    }

    pub(crate) fn bind_prompt(&mut self, prompt: String) {
        self.prompt_link = self.opening().map(|request| Pending::Opening { request, prompt });
    }

    pub(crate) fn prompt_landed(&mut self, request: &RequestId) {
        if matches!(&self.prompt_link, Some(Pending::Opening { request: id, .. }) if id == request)
            && let Some(Pending::Opening { prompt, .. }) = self.prompt_link.take()
        {
            if self.composer.draft.text.is_empty() {
                self.composer.set_draft(prompt);
                self.composer.draft.focused = true;
            } else {
                self.notice = Some(
                    self.tr("The linked thread already has a draft. Your draft is unchanged.")
                        .into(),
                );
            }
        }
    }

    /// Copy prompt link: the open thread's draft as a link that starts a thread with it.
    pub fn copy_prompt_link(&mut self, tx: &mut Tx) {
        let text = &self.composer.draft.text;
        let project = self
            .selected
            .as_ref()
            .and_then(|id| self.store.shell.thread(id))
            .map(|t| t.project.clone());
        let Some(project) = project.filter(|_| !text.trim().is_empty()) else {
            self.transcript.toast = Some(self.tr("Write a prompt first, then copy its link").into());
            return;
        };
        if text.len() > crate::links::MAX_LINK {
            self.transcript.toast = Some(self.tr("This draft is too long for a link").into());
            return;
        }
        let url = link(&project, text);
        if let Err(reason) = crate::links::parse_in(self.language(), &url) {
            self.transcript.toast = Some(reason);
            return;
        }
        tx.copy(url);
        self.transcript.toast = Some(self.tr("Copied a prompt link").into());
    }
}

/// The command palette over a draft ready to share.
pub(crate) fn scene(s: &mut State) {
    crate::composer::scenes::idle(s);
    s.composer
        .set_draft("Check that the event log can replay a thread after a restart.");
    s.palette.open = true;
    s.palette.query = rune::TextEdit::new(">copy prompt");
    s.palette_refresh();
}

mod review;
pub(crate) use review::{review_scene, sheet};

#[cfg(test)]
mod tests;
