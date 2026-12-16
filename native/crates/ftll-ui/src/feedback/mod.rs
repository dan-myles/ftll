//! The Issues screen (I1, `docs/ISSUES.md`): issues agents filed about friction they hit, from
//! the rail. Everything is asked of the commander (`feedback.*`).
//!
//! - The list: search, Open/Closed/All with counts, status filters, Newest or Priority, and the
//!   side panel (reports by model and by machine, the share with a workaround, priorities, tags).
//! - An issue's page: its body, its reports with a jump to each thread, its comments, and the
//!   status, priority and tags a person changes.
//!
//! Answers are bound to the request that asked: a page answer older than the newest applied is
//! dropped, and an issue's answer is shown only while that issue is the one open.

pub mod scenes;
#[cfg(test)]
mod tests;
pub mod view;

use std::collections::HashMap;

use ftll_client::Update;
use ftll_protocol::feedback::{self as wire, Issue, Page, Query, Scope, Sort, Status, Triage};
use ftll_protocol::{Command, Reply, RequestId, ThreadId};
use rune::TextEdit;

use crate::app::State;
use crate::i18n::Translate;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    Page(u64),
    Cleanup(u64, u64),
    Merge(u64, u64, u64),
    /// An issue's page: the order it was asked in, the issue, and whether it was a change.
    Issue(u64, u64, bool),
}

/// What the Issues screen holds.
#[derive(Default)]
pub struct Feedback {
    pub open: bool,
    pub query: Query,
    pub search: TextEdit,
    /// The commander's newest answer for the list.
    pub page: Option<Page>,
    /// The issue whose page is open, and its newest answer.
    pub viewing: Option<u64>,
    pub issue: Option<Issue>,
    pub comment: TextEdit,
    pub tags: TextEdit,
    duplicate: Option<TextEdit>,
    sort_open: bool,
    asked: HashMap<RequestId, Asked>,
    sent: u64,
    shown_page: u64,
    shown_issue: u64,
    pub error: Option<String>,
}

impl State {
    fn ask_feedback(&mut self, command: wire::Command, asked: impl FnOnce(u64) -> Asked) {
        let changes = command.changes();
        if let Some(id) = self.send(Command::Feedback(command)) {
            let issues = &mut self.feedback;
            issues.sent += 1;
            issues.asked.insert(id, asked(issues.sent));
        } else if changes {
            self.feedback.error = self.notice.take();
        }
    }

    pub fn open_feedback(&mut self) {
        // Swarms on the rail (B1): one screen in the main column at a time.
        self.swarms.open = false;
        self.feedback.open = true;
        // One screen in the main column at a time.
        self.sidebar.settings = false;
        self.close_machines();
        self.close_pulls();
        self.feedback.error = None;
        self.read_feedback();
    }

    pub fn close_feedback(&mut self) {
        self.feedback.open = false;
        self.feedback.sort_open = false;
    }

    pub fn toggle_feedback(&mut self) {
        if self.feedback.open {
            self.close_feedback();
        } else {
            self.open_feedback();
        }
    }

    /// Asks for the list again, and the open issue.
    pub fn read_feedback(&mut self) {
        if self.outbox.is_none() {
            return;
        }
        let query = self.feedback.query.clone();
        self.ask_feedback(wire::Command::List { query }, Asked::Page);
        if let Some(seq) = self.feedback.viewing {
            self.ask_feedback(wire::Command::Get { seq }, |n| Asked::Issue(n, seq, false));
        }
    }

    fn feedback_page(&mut self, offset: u32) {
        self.feedback.query.offset = offset;
        self.read_feedback();
    }

    pub fn feedback_scope(&mut self, scope: Scope) {
        self.feedback.query.scope = scope;
        self.feedback.query.statuses.clear();
        self.feedback.query.offset = 0;
        self.read_feedback();
    }

    /// Shows only `status`, or every status again.
    pub fn feedback_status(&mut self, status: Status) {
        let query = &mut self.feedback.query;
        if query.statuses == [status] {
            query.statuses.clear();
        } else {
            query.statuses = vec![status];
            query.scope = if status.is_open() {
                Scope::Open
            } else {
                Scope::Closed
            };
        }
        query.offset = 0;
        self.read_feedback();
    }

    pub fn feedback_sort(&mut self, sort: Sort) {
        self.feedback.sort_open = false;
        self.feedback.query.sort = sort;
        self.feedback.query.offset = 0;
        self.read_feedback();
    }

    pub fn feedback_workarounds(&mut self) {
        self.feedback.query.workarounds = !self.feedback.query.workarounds;
        self.feedback.query.offset = 0;
        self.read_feedback();
    }

    /// Searches for what the field holds.
    pub fn feedback_search(&mut self) {
        self.feedback.query.text = self.feedback.search.text.trim().to_owned();
        self.feedback.query.offset = 0;
        self.read_feedback();
    }

    pub fn open_feedback_issue(&mut self, seq: u64) {
        let issues = &mut self.feedback;
        issues.sort_open = false;
        if issues.viewing != Some(seq) {
            // A late mutation from a previous visit cannot navigate this one.
            issues.shown_issue = issues.sent + 1;
            issues.issue = None;
            issues.comment = TextEdit::default();
            issues.duplicate = None;
        }
        issues.viewing = Some(seq);
        issues.error = None;
        self.ask_feedback(wire::Command::Get { seq }, |n| Asked::Issue(n, seq, false));
    }

    pub fn close_feedback_issue(&mut self) {
        self.feedback.viewing = None;
        self.feedback.issue = None;
        self.read_feedback();
    }

    pub fn triage_feedback(&mut self, triage: Triage) {
        let Some(seq) = self.feedback.viewing else { return };
        self.feedback.error = None;
        self.ask_feedback(wire::Command::Triage { seq, triage }, |n| {
            Asked::Issue(n, seq, true)
        });
    }

    /// Replaces the open issue's tags with what the tags field holds.
    pub fn save_feedback_tags(&mut self) {
        let tags: Vec<String> = self
            .feedback
            .tags
            .text
            .split([',', ' '])
            .map(str::to_owned)
            .collect();
        match wire::tags(&tags) {
            Ok(tags) => self.triage_feedback(Triage {
                tags: Some(tags),
                ..Triage::default()
            }),
            Err(why) => self.feedback.error = Some(why),
        }
    }

    fn merge_feedback(&mut self) {
        let Some(seq) = self.feedback.viewing else { return };
        let Some(field) = self.feedback.duplicate.as_ref() else {
            return;
        };
        if self
            .feedback
            .asked
            .values()
            .any(|a| matches!(a, Asked::Merge(_, issue, _) if *issue == seq))
        {
            return;
        }
        let into = field.text.trim().trim_start_matches('#').parse::<u64>();
        let Some(into) = into.ok().filter(|n| *n != 0 && *n != seq) else {
            self.feedback.error = Some(localized!(
                self.language(),
                "Enter a different issue number.",
                "Escribe el número de otra incidencia."
            ));
            return;
        };
        self.feedback.error = None;
        self.ask_feedback(wire::Command::Merge { seq, into }, |n| Asked::Merge(n, seq, into));
    }

    pub(super) fn toggle_cleanup(&mut self) {
        if self
            .feedback
            .asked
            .values()
            .any(|ask| matches!(ask, Asked::Cleanup(..)))
        {
            return;
        }
        let Some(issue) = &self.feedback.issue else { return };
        let seq = issue.summary.seq;
        let project = issue.summary.project.clone();
        let enabled = !issue.summary.automatic_cleanup;
        self.feedback.error = None;
        self.ask_feedback(wire::Command::Cleanup { project, enabled }, |order| {
            Asked::Cleanup(order, seq)
        });
    }

    /// Makes the open issue a task on the Board of the project that hit it first.
    pub fn make_feedback_task(&mut self) {
        let Some(issue) = &self.feedback.issue else { return };
        let project = issue.summary.project.clone();
        let seq = issue.summary.seq;
        self.feedback.error = None;
        self.ask_feedback(wire::Command::Task { seq, project }, |n| {
            Asked::Issue(n, seq, true)
        });
    }

    pub fn comment_feedback(&mut self) {
        let Some(seq) = self.feedback.viewing else { return };
        let body = self.feedback.comment.text.trim().to_owned();
        if body.is_empty() {
            return;
        }
        self.feedback.comment = TextEdit::default();
        self.feedback.error = None;
        self.ask_feedback(
            wire::Command::Comment {
                seq,
                body,
                workaround: false,
            },
            |n| Asked::Issue(n, seq, true),
        );
    }

    /// A refresh may replace the issue before a mounted button's click arrives.
    fn feedback_board(&mut self, project: &ftll_protocol::ProjectId, seq: u64, detail: bool) {
        let Some(issue) = self.feedback.issue.as_ref() else {
            return;
        };
        if !self.feedback.open
            || self.feedback.viewing != Some(issue.summary.seq)
            || !issue
                .summary
                .task
                .as_ref()
                .is_some_and(|task| task.project == *project && task.seq == seq)
        {
            return;
        }
        self.close_feedback();
        self.open_hub(project.clone());
        self.close_artifacts();
        self.board_tab(ftll_protocol::hub::board::Tab::Tasks);
        self.show_board(true);
        self.board_open(detail.then_some(seq));
    }

    /// Jumps to the thread that filed a report.
    pub fn open_reporting_thread(&mut self, thread: ThreadId) {
        self.close_feedback();
        self.select(thread);
    }

    /// Motion (A1): whether `request` is one of the screen's own, still unanswered: its answer
    /// (a list, an issue, a triage) is a beat the screen moves to.
    pub(crate) fn feedback_waits_on(&self, request: &RequestId) -> bool {
        self.feedback.open && self.feedback.asked.contains_key(request)
    }

    pub(crate) fn feedback_update(&mut self, update: &Update) {
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let issues = &mut self.feedback;
        let Some(asked) = issues.asked.remove(request) else {
            return;
        };
        let changed = match (asked, outcome) {
            (Asked::Merge(order, seq, into), result) => {
                if issues.viewing == Some(seq) && order >= issues.shown_issue {
                    match result {
                        Ok(Reply::Feedback(wire::Reply::Issue(issue))) if issue.summary.seq == into => {
                            issues.viewing = Some(into);
                            issues.shown_issue = order;
                            issues.tags = TextEdit::new(issue.summary.tags.join(", "));
                            issues.issue = Some((**issue).clone());
                            issues.duplicate = None;
                            issues.comment = TextEdit::default();
                        }
                        Err(error) => issues.error = Some(error.message.clone()),
                        _ => {}
                    }
                }
                result.is_ok()
            }
            (Asked::Cleanup(order, seq), result) => {
                if let Err(error) = result {
                    if issues.viewing == Some(seq) && order >= issues.shown_issue {
                        issues.error = Some(error.message.clone());
                    }
                } else if issues.open {
                    self.read_feedback();
                }
                return;
            }
            (Asked::Page(order), Ok(Reply::Feedback(wire::Reply::Page(page)))) => {
                if order >= issues.shown_page {
                    issues.shown_page = order;
                    issues.page = Some((**page).clone());
                }
                false
            }
            (Asked::Issue(order, seq, change), Ok(Reply::Feedback(wire::Reply::Issue(issue)))) => {
                if issues.viewing == Some(seq) && order >= issues.shown_issue {
                    issues.shown_issue = order;
                    if issues.issue.as_ref().map(|i| &i.summary.tags) != Some(&issue.summary.tags) {
                        issues.tags = TextEdit::new(issue.summary.tags.join(", "));
                    }
                    issues.issue = Some((**issue).clone());
                }
                change
            }
            (_, Ok(_)) => false,
            (Asked::Issue(order, seq, _), Err(error)) => {
                if issues.viewing == Some(seq) && order >= issues.shown_issue {
                    issues.error = Some(error.message.clone());
                }
                false
            }
            (Asked::Page(order), Err(error)) => {
                if issues.viewing.is_none() && order >= issues.shown_page {
                    issues.error = Some(error.message.clone());
                }
                false
            }
        };
        // A change shows in the list too.
        if changed && self.feedback.page.is_some() {
            let query = self.feedback.query.clone();
            self.ask_feedback(wire::Command::List { query }, Asked::Page);
        }
    }
}

/// A status's words.
pub fn status_name(status: Status) -> &'static str {
    match status {
        Status::Triage => "Triage",
        Status::Todo => "Todo",
        Status::InProgress => "In progress",
        Status::Blocked => "Blocked",
        Status::Closed => "Closed",
    }
}

/// A priority's words: "P1 High".
pub fn priority_name(priority: u8) -> &'static str {
    match priority {
        0 => "Urgent",
        1 => "High",
        2 => "Medium",
        _ => "Low",
    }
}

/// The mark a status shows with. Triage waits on a person, so it is the one amber mark.
pub fn status_mark(status: Status) -> crate::theme::Status {
    use crate::theme::Status as Mark;
    match status {
        Status::Triage => Mark::Waiting,
        Status::Todo => Mark::Idle,
        Status::InProgress => Mark::Running,
        Status::Blocked => Mark::Failed,
        Status::Closed => Mark::Done,
    }
}
