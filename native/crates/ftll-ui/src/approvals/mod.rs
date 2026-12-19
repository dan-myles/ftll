//! Approvals, questions and runtime modes: the cards an agent's requests show as, the badge in
//! the thread header, the mode picker in the composer, and their keyboard shortcuts.
//!
//! - `card`: approval and question cards in the transcript.
//! - `mode`: the runtime mode picker.
//! - `trust`: the choice about a project with OpenCode config of its own.
//! - `keys`: shortcuts while a request waits or the picker is open.

use crate::i18n::Translate;
mod card;
pub(crate) use card::choice_mark;
// Agent questions (U6)
mod files;
mod inbox;
mod keys;
mod mode;
pub mod scenes;
#[cfg(test)]
mod tests;
pub(crate) mod trust;

use std::collections::{HashMap, HashSet};

use ftll_client::Update;

pub(crate) use card::{offline_button, waiting_request};
pub use keys::on_key;
pub use mode::{picker, picker_menu};
pub use trust::card as trust_card;

use ftll_protocol::{
    Answers, ApprovalDecision, ApprovalId, Command, ItemStatus, PermissionGrant, Question, RequestId,
    RuntimeMode, ThreadStatus, TurnItem, TurnItemBody,
};
use rune::{El, TextEdit};

use crate::app::State;
use crate::theme::Theme;

/// What the user is doing with requests and modes.
#[derive(Debug, Default)]
pub struct Ui {
    pub picker_open: bool,
    managing_grants: bool,
    /// Answers being put together, per question request.
    drafts: HashMap<ApprovalId, Draft>,
    /// Sent answers still unconfirmed, by command; their drafts stay until the daemon took them.
    answering: HashMap<RequestId, ApprovalId>,
    /// Bumped whenever anything a card draws beyond its item changes, so its row redraws.
    revision: u64,
    /// The question option the arrow keys are on: request, question index, option index.
    highlight: Option<(ApprovalId, usize, usize)>,
    /// The exact request whose matching scope the user checked. This is
    /// only a draft. The primary action still has to be confirmed.
    remember: Option<Box<TurnItem>>,
    /// Approvals whose whole diff is shown.
    pub expanded: HashSet<ApprovalId>,
    /// A project waiting for the user's choice about its config, and what to do once they chose.
    pub trust: Option<trust::Ask>,
    /// The choice on its way, and what to retry once the daemon took it.
    deciding: Option<(RequestId, trust::Ask)>,
    /// A request came in waiting since the last frame: its card rises in.
    arrived: bool,
    // Agent questions (U6)
    /// Files being read for answers.
    reads: files::Reads,
}

impl Ui {
    /// A new preview can show a different commit under the same decision key.
    pub(crate) fn reset_candidate_choice(&mut self, request: &ApprovalId) {
        self.drafts.remove(request);
        if self.highlight.as_ref().is_some_and(|(id, ..)| id == request) {
            self.highlight = None;
        }
        self.revision += 1;
    }

    /// Motion (A1): whether `request` is an approval answered or a decision made.
    pub(crate) fn waits_on(&self, request: &RequestId) -> bool {
        self.answering.contains_key(request) || self.deciding.as_ref().is_some_and(|(id, _)| id == request)
    }

    /// Drops a draft once the daemon took its answer, and keeps it when the answer failed. Returns
    /// a command to send again: the one a project's plugins held up, once the user chose.
    pub(crate) fn on_update(&mut self, update: &Update, prompt: Option<String>) -> Option<trust::Ask> {
        if let Some(checked) = self.remember.as_deref() {
            let changed = match update {
                Update::Disconnected { .. } => true,
                Update::Stream {
                    item:
                        ftll_protocol::StreamItem::Event(ftll_protocol::EventRecord {
                            event: ftll_protocol::Event::ItemUpserted { item },
                            ..
                        }),
                    ..
                } => item.thread == checked.thread && item.id == checked.id && item != checked,
                _ => false,
            };
            if changed {
                self.forget_scope();
            }
        }
        match update {
            Update::Stream {
                item:
                    ftll_protocol::StreamItem::Event(ftll_protocol::EventRecord {
                        event: ftll_protocol::Event::ItemUpserted { item },
                        ..
                    }),
                ..
            } if item.status == ItemStatus::Running && item.body.request().is_some() => {
                self.arrived = true;
            }
            Update::Replied { request, .. } => {
                if let Some(answered) = self.answering.remove(request) {
                    self.drafts.remove(&answered);
                    self.revision += 1;
                }
                if self.deciding.as_ref().is_some_and(|(id, _)| id == request) {
                    return self.deciding.take().map(|(_, retry)| retry);
                }
            }
            Update::Failed {
                request,
                command,
                error,
            } => {
                self.answering.remove(request);
                if self.deciding.as_ref().is_some_and(|(id, _)| id == request) {
                    self.deciding = None;
                }
                if let Some(command) = command
                    && error.code == ftll_protocol::ErrorCode::Untrusted
                    && matches!(
                        command,
                        Command::ThreadCreate { .. } | Command::MessageSend { .. }
                            // Projects and scripts: a repository's scripts wait on the same choice.
                            | Command::Repo(ftll_protocol::repo::Command::ScriptsRun { .. })
                    )
                {
                    self.trust = Some(trust::Ask {
                        prompt,
                        message: error.message.clone(),
                        retry: command.clone(),
                    });
                }
            }
            _ => {}
        }
        None
    }

    pub(crate) fn forget_scope(&mut self) {
        if self.remember.take().is_some() {
            self.revision += 1;
        }
    }

    /// Whether a request came in waiting since last asked: the commit that shows it animates, as
    /// it comes from data rather than input.
    pub fn take_arrival(&mut self) -> bool {
        std::mem::take(&mut self.arrived)
    }
}

/// One question request's unsent answers, by question key.
#[derive(Debug, Default)]
struct Draft {
    /// The agent can change a question without changing its key.
    questions: HashMap<String, Question>,
    picked: HashMap<String, Vec<String>>,
    typed: HashMap<String, TextEdit>,
    // Agent questions (U6)
    /// Files for the answer, by question key.
    files: HashMap<String, Vec<crate::composer::Pending>>,
}

impl Draft {
    fn matches(&self, question: &Question) -> bool {
        self.questions.get(&question.key) == Some(question)
    }

    fn edit(&mut self, question: &Question) {
        if !self.matches(question) {
            self.picked.remove(&question.key);
            self.typed.remove(&question.key);
            self.files.remove(&question.key);
            self.questions.insert(question.key.clone(), question.clone());
        }
    }

    fn picked(&self, key: &str) -> &[String] {
        self.picked.get(key).map(Vec::as_slice).unwrap_or_default()
    }

    fn typed(&self, key: &str) -> &str {
        self.typed.get(key).map_or("", |edit| edit.text.trim())
    }

    fn answered(&self, question: &Question) -> bool {
        // Agent questions (U6): files alone answer a question.
        !self.values(question).is_empty()
            || self.matches(question) && self.files.get(&question.key).is_some_and(|f| !f.is_empty())
    }

    /// The options picked and anything typed; on a single-answer question, what's typed wins.
    fn values(&self, question: &Question) -> Vec<String> {
        if !self.matches(question) {
            return Vec::new();
        }
        let typed = self.typed(&question.key);
        let mut values = if question.multiple || typed.is_empty() {
            self.picked(&question.key).to_vec()
        } else {
            Vec::new()
        };
        if !typed.is_empty() {
            values.push(typed.to_owned());
        }
        values
    }

    /// Whether `value` shows as picked.
    fn is_picked(&self, question: &Question, value: &str) -> bool {
        self.values(question).iter().any(|v| v == value)
    }

    fn answers(&self, questions: &[Question]) -> Answers {
        questions
            .iter()
            .map(|q| (q.key.clone(), self.values(q)))
            .collect()
    }
}

/// The transcript entry for an approval or question item; `None` for any other item.
pub fn item(item: &TurnItem, s: &State, th: &Theme) -> Option<El> {
    match &item.body {
        TurnItemBody::ApprovalRequest { .. } => Some(card::approval(item, s, th)),
        TurnItemBody::UserInputRequest { .. } => Some(card::question(item, s, th)),
        _ => None,
    }
}

/// What a transcript row draws for a request beyond its item: approval state, and which card is
/// the oldest waiting, since only that one shows keys. Zero for other items.
pub fn row_revision(s: &State, item: &TurnItem) -> (u64, u64) {
    if item.body.request().is_none() {
        return (0, 0);
    }
    let oldest = s.pending().next().map_or(u64::MAX, |oldest| oldest.ordinal);
    // Spellcheck (U6): the answer field draws it.
    let spellcheck = u64::from(crate::settings::spellcheck(s));
    let offline = u64::from(matches!(item.body, TurnItemBody::ApprovalRequest { .. }) && !s.can_approve());
    (s.approvals.revision * 4 + spellcheck * 2 + offline, oldest)
}

/// Where the arrow keys start: the first question with options and no answer.
fn active_question(questions: &[Question], draft: Option<&Draft>) -> Option<usize> {
    questions
        .iter()
        .position(|q| !q.options.is_empty() && !draft.is_some_and(|d| d.answered(q)))
}

/// "Needs approval" or "Needs your answer", with how many wait when more than one: the thread's
/// bar shows it beside the title while the agent waits on the user.
pub fn waiting_label(s: &State) -> Option<String> {
    let label = match s.thread()?.thread.status {
        ThreadStatus::NeedsApproval => s.tr("Needs approval"),
        ThreadStatus::NeedsInput => s.tr("Needs your answer"),
        _ => return None,
    };
    let count = s.pending().count();
    Some(if count > 1 {
        format!("{label} ({count})")
    } else {
        label.to_owned()
    })
}

fn mode_label(mode: RuntimeMode) -> &'static str {
    match mode {
        RuntimeMode::ApprovalRequired => "Ask before changes",
        RuntimeMode::AutoAcceptEdits => "Auto-accept edits",
        RuntimeMode::Auto => "Automatic",
        RuntimeMode::FullAccess => "Full access",
    }
}

impl State {
    /// The selected thread's requests still waiting, oldest first.
    pub fn pending(&self) -> impl Iterator<Item = &TurnItem> {
        // Outbox and the decision queue: on the Inbox's page, the request open there is the one
        // waiting, whatever thread is selected beneath it.
        let inbox = crate::queue::view::showing(self);
        let queued = self.queue.item.as_ref().filter(|_| inbox);
        queued.into_iter().chain(
            self.thread()
                .filter(|_| !inbox)
                .into_iter()
                .flat_map(|view| view.items.iter())
                .filter(|item| item.status == ItemStatus::Running && item.body.request().is_some()),
        )
    }

    /// An approval needs a live link, even during a short reconnect.
    pub(crate) fn can_approve(&self) -> bool {
        matches!(self.store.connection, ftll_client::Connection::Connected { .. })
    }

    fn toggle_scope(&mut self, request: &ApprovalId) {
        if !self.can_approve() || crate::queue::view::showing(self) {
            return;
        }
        let Some(item) = self
            .pending()
            .find(|item| {
                matches!(&item.body, TurnItemBody::ApprovalRequest { approval, always, .. }
                if approval == request && !always.is_empty())
            })
            .cloned()
        else {
            return;
        };
        self.approvals.remember = (self.approvals.remember.as_deref() != Some(&item)).then(|| Box::new(item));
        self.approvals.revision += 1;
    }

    pub fn respond_approval(&mut self, approval: ApprovalId, decision: ApprovalDecision) {
        if !self.can_approve() {
            return;
        }
        // Outbox and the decision queue: answered on the Inbox's page, the queue routes it.
        if let Some(key) = self.queue_request(&approval) {
            self.answer_entry(&key, ftll_protocol::queue::Answer::Approval { decision });
            return;
        }
        if let Some(thread) = self.selected.clone() {
            if self
                .approvals
                .remember
                .as_deref()
                .is_some_and(|item| item.body.request() == Some(&approval))
            {
                self.approvals.forget_scope();
            }
            self.send(Command::ApprovalRespond {
                thread,
                approval,
                decision,
            });
        }
    }

    /// Reopening a choice from Construct keeps that option selected for review.
    pub(crate) fn draft_choice(&mut self, request: &ApprovalId, question: &Question, value: &str) {
        if !self
            .approvals
            .drafts
            .get(request)
            .is_some_and(|draft| draft.is_picked(question, value))
        {
            self.pick(request, question, value);
        }
    }

    /// Picks `value` for a question, or unpicks it. A single-answer question keeps one pick, and
    /// picking clears what was typed.
    pub fn pick(&mut self, request: &ApprovalId, question: &Question, value: &str) {
        self.approvals.revision += 1;
        let draft = self.approvals.drafts.entry(request.clone()).or_default();
        draft.edit(question);
        let picked = draft.picked.entry(question.key.clone()).or_default();
        if let Some(at) = picked.iter().position(|v| v == value) {
            picked.remove(at);
        } else if question.multiple {
            picked.push(value.to_owned());
        } else {
            *picked = vec![value.to_owned()];
            draft.typed.remove(&question.key);
        }
    }

    /// The option the arrow keys are on in `request`'s card, as (question, option).
    pub fn highlighted(&self, request: &ApprovalId) -> Option<(usize, usize)> {
        let (id, question, option) = self.approvals.highlight.as_ref()?;
        (id == request).then_some((*question, *option))
    }

    /// Moves the highlight one option down or up, across the card's questions. The first move
    /// lands on the first unanswered question. False when no question has options.
    pub fn move_highlight(&mut self, request: &ApprovalId, questions: &[Question], down: bool) -> bool {
        let stops: Vec<(usize, usize)> = questions
            .iter()
            .enumerate()
            .flat_map(|(q, question)| (0..question.options.len()).map(move |o| (q, o)))
            .collect();
        if stops.is_empty() {
            return false;
        }
        let at = match self.highlighted(request) {
            Some(current) => {
                let index = stops.iter().position(|stop| *stop == current).unwrap_or(0);
                if down {
                    (index + 1).min(stops.len() - 1)
                } else {
                    index.saturating_sub(1)
                }
            }
            None => {
                let draft = self.approvals.drafts.get(request);
                let start = active_question(questions, draft)
                    .or_else(|| questions.iter().position(|q| !q.options.is_empty()))
                    .unwrap_or(0);
                stops.iter().position(|(q, _)| *q == start).unwrap_or(0)
            }
        };
        let (question, option) = stops[at];
        self.approvals.revision += 1;
        self.approvals.highlight = Some((request.clone(), question, option));
        true
    }

    /// Picks the highlighted option. On a single-answer question the highlight moves on to the
    /// first question still unanswered, or goes, so the next ↵ submits. False when nothing is
    /// highlighted.
    pub fn pick_highlighted(&mut self, request: &ApprovalId, questions: &[Question]) -> bool {
        let Some((at, option)) = self.highlighted(request) else {
            return false;
        };
        let Some(question) = questions.get(at) else {
            return false;
        };
        let Some(value) = question.options.get(option).map(|o| o.value.clone()) else {
            return false;
        };
        self.pick(request, question, &value);
        if !question.multiple {
            let draft = self.approvals.drafts.get(request);
            self.approvals.highlight =
                active_question(questions, draft).map(|next| (request.clone(), next, 0));
        }
        true
    }

    /// The field for a question's typed answer.
    fn typed_answer(&mut self, request: &ApprovalId, question: &Question) -> &mut TextEdit {
        self.approvals.revision += 1;
        let draft = self.approvals.drafts.entry(request.clone()).or_default();
        draft.edit(question);
        draft.typed.entry(question.key.clone()).or_default()
    }

    fn questions(&self, request: &ApprovalId) -> Option<&[Question]> {
        // Outbox and the decision queue: the question open on the Inbox's page.
        let queued = self.queue_request(request).and(self.queue.item.as_ref());
        queued
            .into_iter()
            .chain(self.thread().into_iter().flat_map(|view| view.items.iter()))
            .find_map(|item| match &item.body {
                TurnItemBody::UserInputRequest {
                    request: id,
                    questions,
                    ..
                } if id == request => Some(questions.as_slice()),
                _ => None,
            })
    }

    /// Whether every required question has an answer.
    pub fn can_submit(&self, request: &ApprovalId) -> bool {
        let Some(questions) = self.questions(request) else {
            return false;
        };
        let draft = self.approvals.drafts.get(request);
        !questions.is_empty()
            && questions
                .iter()
                .all(|q| !q.required || draft.is_some_and(|d| d.answered(q)))
            && draft.is_some_and(|d| questions.iter().any(|q| d.answered(q)))
    }

    pub fn submit_answers(&mut self, request: ApprovalId) {
        if !self.can_submit(&request) {
            return;
        }
        let Some(questions) = self.questions(&request).map(<[Question]>::to_vec) else {
            return;
        };
        // Agent questions (U6): the files go with the answer, so it waits for them.
        if self.approvals.reads.waiting(&request) {
            self.notice = Some(self.tr("Wait for the files to be read, then submit.").into());
            return;
        }
        let draft = self.approvals.drafts.get(&request);
        let answers = draft.map(|d| d.answers(&questions));
        let files = draft.map(|d| d.attachments(&questions)).unwrap_or_default();
        if !files.is_empty() {
            self.answer_with_files(request, answers, files);
            return;
        }
        self.answer_questions(request, answers);
    }

    // Agent questions (U6)
    /// Answers with files straight to the thread's machine, also from the Inbox: the decision
    /// queue records answers as words, and a file's bytes don't belong in that record. The
    /// question's entry leaves the queue once its item settles.
    fn answer_with_files(
        &mut self,
        request: ApprovalId,
        answers: Option<Answers>,
        files: std::collections::BTreeMap<String, Vec<ftll_protocol::Attachment>>,
    ) {
        let queued = self
            .queue_request(&request)
            .and(self.queue.item.as_ref())
            .map(|item| item.thread.clone());
        let Some(thread) = queued.or_else(|| self.selected.clone()) else {
            return;
        };
        self.approvals.highlight = None;
        self.approvals.revision += 1;
        let sent = self.send(Command::QuestionRespond {
            thread,
            request: request.clone(),
            answers,
            files,
        });
        if let Some(command) = sent {
            self.approvals.answering.insert(command, request);
        }
    }

    pub fn dismiss_questions(&mut self, request: ApprovalId) {
        self.answer_questions(request, None);
    }

    fn answer_questions(&mut self, request: ApprovalId, answers: Option<Answers>) {
        // Outbox and the decision queue: answered on the Inbox's page, the queue routes it.
        if let Some(key) = self.queue_request(&request) {
            self.approvals.highlight = None;
            self.approvals.revision += 1;
            self.answer_queue_questions(&key, answers);
            return;
        }
        let Some(thread) = self.selected.clone() else {
            return;
        };
        if self
            .approvals
            .highlight
            .as_ref()
            .is_some_and(|(id, ..)| *id == request)
        {
            self.approvals.highlight = None;
            self.approvals.revision += 1;
        }
        let sent = self.send(Command::QuestionRespond {
            thread,
            request: request.clone(),
            answers,
            files: Default::default(),
        });
        if let Some(command) = sent {
            self.approvals.answering.insert(command, request);
        }
    }

    pub fn toggle_diff(&mut self, approval: &ApprovalId) {
        if !self.approvals.expanded.remove(approval) {
            self.approvals.expanded.insert(approval.clone());
        }
        self.approvals.revision += 1;
    }

    /// The selected thread's mode, else the one new threads start in.
    pub fn runtime_mode(&self) -> RuntimeMode {
        self.thread()
            .map(|view| view.thread.runtime_mode)
            .or_else(|| {
                let id = self.selected.as_ref()?;
                Some(self.store.shell.thread(id)?.runtime_mode)
            })
            .unwrap_or(self.store.shell.default_runtime_mode)
    }

    pub fn set_runtime_mode(&mut self, mode: RuntimeMode) {
        self.approvals.picker_open = false;
        let Some(thread) = self.selected.clone() else {
            return;
        };
        if mode != self.runtime_mode() {
            self.send(Command::ThreadRuntimeModeSet { thread, mode });
        }
    }

    /// Takes back an "always allow"; the menu stays open to take back another.
    pub fn revoke_grant(&mut self, grant: PermissionGrant) {
        if let Some(thread) = self.selected.clone() {
            self.send(Command::ThreadGrantRevoke { thread, grant });
        }
    }

    /// The user's choice about the waiting project's config; what it held up goes again once the
    /// daemon took it.
    pub fn decide_trust(&mut self, choice: ftll_protocol::ProjectTrust) {
        let Some(ask) = self.approvals.trust.take() else {
            return;
        };
        let Some(project) = self.project_of(&ask.retry) else {
            return;
        };
        if let Some(request) = self.send(Command::ProjectTrustSet {
            project,
            trust: choice,
        }) {
            self.approvals.deciding = Some((request, ask));
        }
    }

    fn project_of(&self, command: &Command) -> Option<ftll_protocol::ProjectId> {
        match command {
            Command::ThreadCreate { project, .. } => Some(project.clone()),
            Command::MessageSend { thread, .. } => Some(self.store.shell.thread(thread)?.project.clone()),
            // Projects and scripts
            Command::Repo(ftll_protocol::repo::Command::ScriptsRun { thread, .. }) => {
                Some(self.store.shell.thread(thread)?.project.clone())
            }
            _ => None,
        }
    }

    /// Sends again what a project's config held up.
    pub(crate) fn retry(&mut self, ask: trust::Ask) {
        match ask.retry {
            Command::ThreadCreate { project, .. } => match ask.prompt {
                Some(prompt) => self.start_draft(project, prompt),
                None => self.new_thread(project),
            },
            // Projects and scripts: its answer shows in the scripts menu.
            Command::Repo(ftll_protocol::repo::Command::ScriptsRun { thread, script }) => {
                self.run_script_in(thread, &script);
            }
            command => {
                self.send(command);
            }
        }
    }

    /// Changes the selected thread's folder's choice about its config, for new threads.
    pub fn set_project_trust(&mut self, trust: ftll_protocol::ProjectTrust) {
        let Some(project) = self.selected_project() else {
            return;
        };
        self.send(Command::ProjectTrustSet { project, trust });
    }

    pub fn set_default_runtime_mode(&mut self, mode: RuntimeMode) {
        self.approvals.picker_open = false;
        self.send(Command::DefaultRuntimeModeSet { mode });
    }

    pub fn toggle_mode_picker(&mut self) {
        self.approvals.managing_grants = false;
        self.approvals.picker_open = !self.approvals.picker_open && self.selected.is_some();
    }
}
