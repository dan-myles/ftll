//! Issues (N3): the screen's second kind. A project's issues with their filters and search, the
//! open one's page (body, comments, labels, assignees, the threads working on it), acting on it,
//! and starting a thread on it: a new thread in the project whose composer holds the issue's
//! brief, linked to the issue once the machine made it.
//!
//! As for pull requests, each reply is bound to the request that asked; a stale one is dropped,
//! and one act at a time is on its way.

use crate::i18n::Translate;
use ftll_client::Update;
use ftll_protocol::issues::{self, Act, Command as Issue, Filter, Reason};
use ftll_protocol::{Command, Reply, RequestId, ThreadId};
use rune::TextEdit;

use crate::app::State;

/// How many issues the list asks for.
pub const LIMIT: u32 = 50;

/// What an act on its way is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acting {
    Comment,
    Close,
    Reopen,
    Labels,
    Assignees,
}

impl Acting {
    fn of(act: &Act) -> Self {
        match act {
            Act::Comment { .. } => Acting::Comment,
            Act::Close { .. } => Acting::Close,
            Act::Reopen => Acting::Reopen,
            Act::Labels { .. } => Acting::Labels,
            Act::Assignees { .. } => Acting::Assignees,
        }
    }

    pub fn doing(self) -> &'static str {
        match self {
            Acting::Comment => "Commenting",
            Acting::Close => "Closing",
            Acting::Reopen => "Reopening",
            Acting::Labels => "Changing labels",
            Acting::Assignees => "Changing assignees",
        }
    }

    fn done(self) -> &'static str {
        match self {
            Acting::Comment => "Comment posted",
            Acting::Close => "Closed",
            Acting::Reopen => "Reopened",
            Acting::Labels => "Labels changed",
            Acting::Assignees => "Assignees changed",
        }
    }
}

/// The issues half of the screen.
#[derive(Default)]
pub struct IssuesUi {
    pub filter: Filter,
    pub query: TextEdit,
    /// Last submitted search, independent of the edits still in the field.
    pub searched: String,
    pub rows: Vec<issues::Row>,
    pub me: Option<String>,
    pub listing: Option<RequestId>,
    pub listed: bool,
    pub list_error: Option<String>,
    pub number: Option<u64>,
    pub page: Option<Box<issues::View>>,
    pub viewing: Option<RequestId>,
    pub page_error: Option<String>,
    pub reply: TextEdit,
    pub label: TextEdit,
    pub assignee: TextEdit,
    pub acting: Option<(RequestId, u64, Acting)>,
    pub act_error: Option<String>,
    pub done: Option<&'static str>,
    /// The close card, before it's sent.
    pub closing: bool,
    /// A thread on its way for issue `number`, with the brief its composer gets.
    pub starting: Option<(RequestId, u64, String)>,
    /// The link of a new thread to its issue.
    pub linking: Option<(RequestId, ThreadId)>,
}

impl IssuesUi {
    /// Whether the page's actions are held: an act or a thread on its way, or the page being read
    /// again after an act (until then it may be stale: a closed issue would offer Close again).
    pub fn busy(&self) -> bool {
        self.acting.is_some() || self.starting.is_some() || (self.viewing.is_some() && self.page.is_some())
    }
}

/// What a thread started on an issue begins with: the issue, for the user to add to and send.
pub fn brief(view: &issues::View) -> String {
    let body: String = view.body.chars().take(4_000).collect();
    let mut brief = format!(
        "Work on issue #{}: {}\n{}\n",
        view.row.number, view.row.title, view.url
    );
    if !body.trim().is_empty() {
        brief.push('\n');
        brief.push_str(body.trim());
        brief.push('\n');
    }
    brief
}

impl State {
    /// Reads the issue list for the filter and the search as they are now.
    pub fn issues_list(&mut self) {
        let Some(project) = self.pulls.open.clone() else {
            return;
        };
        let i = &mut self.pulls.issues;
        let query = i.query.text.trim().to_owned();
        i.searched.clone_from(&query);
        i.list_error = None;
        let filter = i.filter;
        self.pulls.issues.listing = self.send(Command::Issues(Issue::List {
            project,
            filter,
            query,
            limit: LIMIT,
        }));
    }

    pub fn issues_filter(&mut self, filter: Filter) {
        let i = &mut self.pulls.issues;
        if i.filter != filter {
            i.filter = filter;
            i.rows.clear();
            i.listed = false;
            self.issues_list();
        }
    }

    pub fn issues_select(&mut self, number: u64) {
        let i = &mut self.pulls.issues;
        if i.number != Some(number) {
            i.number = Some(number);
            i.page = None;
            i.page_error = None;
            i.act_error = None;
            i.done = None;
            i.closing = false;
            i.reply = TextEdit::default();
        }
        self.issues_read();
    }

    pub fn issues_read(&mut self) {
        let (Some(project), Some(number)) = (self.pulls.open.clone(), self.pulls.issues.number) else {
            return;
        };
        self.pulls.issues.viewing = self.send(Command::Issues(Issue::View { project, number }));
    }

    pub fn issues_act(&mut self, act: Act) {
        let (Some(project), Some(number)) = (self.pulls.open.clone(), self.pulls.issues.number) else {
            return;
        };
        if self.pulls.issues.busy() {
            return;
        }
        if let Some(why) = act.invalid() {
            self.pulls.issues.act_error = Some(why);
            return;
        }
        let acting = Acting::of(&act);
        self.pulls.issues.act_error = None;
        self.pulls.issues.done = None;
        if let Some(id) = self.send(Command::Issues(Issue::Act { project, number, act })) {
            self.pulls.issues.acting = Some((id, number, acting));
        }
    }

    pub fn issues_comment(&mut self) {
        let body = self.pulls.issues.reply.text.clone();
        self.issues_act(Act::Comment { body });
    }

    pub fn issues_close(&mut self, reason: Reason) {
        self.issues_act(Act::Close { reason });
    }

    pub fn issues_add_label(&mut self) {
        let name = self.pulls.issues.label.text.trim().to_owned();
        if !name.is_empty() {
            self.issues_act(Act::Labels {
                add: vec![name],
                remove: Vec::new(),
            });
        }
    }

    pub fn issues_remove_label(&mut self, name: String) {
        self.issues_act(Act::Labels {
            add: Vec::new(),
            remove: vec![name],
        });
    }

    pub fn issues_add_assignee(&mut self) {
        let name = self
            .pulls
            .issues
            .assignee
            .text
            .trim()
            .trim_start_matches('@')
            .to_owned();
        if !name.is_empty() {
            self.issues_act(Act::Assignees {
                add: vec![name],
                remove: Vec::new(),
            });
        }
    }

    pub fn issues_remove_assignee(&mut self, name: String) {
        self.issues_act(Act::Assignees {
            add: Vec::new(),
            remove: vec![name],
        });
    }

    /// Starts a thread on the open issue, where new threads of the project start.
    pub fn issues_start_thread(&mut self) {
        let (Some(project), Some(view)) = (self.pulls.open.clone(), self.pulls.issues.page.as_ref()) else {
            return;
        };
        if self.pulls.issues.busy() {
            return;
        }
        let number = view.row.number;
        let brief = brief(view);
        let title = format!("#{number} {}", view.row.title);
        let workspace = self.new_thread_workspace(&project);
        self.pulls.issues.act_error = None;
        if let Some(id) = self.send(Command::ThreadCreate {
            project,
            title: Some(title),
            model: None,
            workspace,
        }) {
            self.pulls.issues.starting = Some((id, number, brief));
        }
    }

    /// The project's threads linked to issue `number`, newest first as the shell has them.
    pub fn issue_threads(&self, number: u64) -> Vec<(ThreadId, String)> {
        let Some(project) = &self.pulls.open else {
            return Vec::new();
        };
        self.store
            .shell
            .threads
            .iter()
            .filter(|t| &t.project == project && t.issue.as_ref().is_some_and(|i| i.number == number))
            .map(|t| (t.id.clone(), t.title.clone()))
            .collect()
    }

    /// Replies to the issue requests. True for a failure of one of them, which the page shows.
    pub fn issues_update(&mut self, update: &Update) -> bool {
        let language = self.keys.remembered.language;
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error.message.clone())),
            _ => return false,
        };
        let failed = outcome.is_err();
        let i = &mut self.pulls.issues;
        if i.listing.as_ref() == Some(request) {
            i.listing = None;
            i.listed = true;
            match outcome {
                Ok(Reply::Issues(issues::Reply::List { rows, me })) => {
                    i.rows = rows.clone();
                    i.me = me.clone();
                    if i.number.is_none()
                        && let Some(first) = i.rows.first().map(|r| r.number)
                    {
                        self.issues_select(first);
                    }
                }
                Ok(_) => {}
                Err(message) => i.list_error = Some(message),
            }
        } else if i.viewing.as_ref() == Some(request) {
            i.viewing = None;
            match outcome {
                Ok(Reply::Issues(issues::Reply::View { view })) if Some(view.row.number) == i.number => {
                    if let Some(row) = i.rows.iter_mut().find(|r| r.number == view.row.number) {
                        *row = view.row.clone();
                    }
                    if !view.row.state.is_open() {
                        i.closing = false;
                    }
                    i.page = Some(view.clone());
                    i.page_error = None;
                }
                Ok(_) => {}
                Err(message) => i.page_error = Some(message),
            }
        } else if i.acting.as_ref().is_some_and(|(id, ..)| id == request) {
            let Some((_, number, acting)) = i.acting.take() else {
                return failed;
            };
            match outcome {
                Ok(_) => {
                    i.done = Some(acting.done());
                    match acting {
                        Acting::Comment => i.reply = TextEdit::default(),
                        Acting::Labels => i.label = TextEdit::default(),
                        Acting::Assignees => i.assignee = TextEdit::default(),
                        // The close card stays, held, until the page is read again; it goes as
                        // the issue shows closed (Motion, A1).
                        Acting::Close | Acting::Reopen => {}
                    }
                    if i.number == Some(number) {
                        self.issues_read();
                    }
                    if self.pulls.issues.viewing.is_none() {
                        self.pulls.issues.closing = false;
                    }
                    self.issues_list();
                }
                Err(message) if i.number == Some(number) => i.act_error = Some(message),
                Err(_) => {}
            }
        } else if i.starting.as_ref().is_some_and(|(id, ..)| id == request) {
            let Some((_, number, brief)) = i.starting.take() else {
                return failed;
            };
            match outcome {
                Ok(Reply::Thread { thread }) => {
                    let id = thread.id.clone();
                    // The thread is made; the link follows on its own request. If it fails the
                    // thread stays, unlinked, and the page says so.
                    let linking = self
                        .send(Command::Issues(Issue::Link {
                            thread: id.clone(),
                            number: Some(number),
                        }))
                        .map(|request| (request, id.clone()));
                    self.pulls.issues.linking = linking;
                    self.select(id);
                    self.composer.set_draft(brief);
                }
                Ok(_) => {}
                Err(message) => i.act_error = Some(message),
            }
        } else if i.linking.as_ref().is_some_and(|(id, _)| id == request) {
            i.linking = None;
            if let Err(message) = outcome {
                i.act_error = Some(localized!(
                    language,
                    "The thread started, but linking it failed: {message}",
                    "Se inició el hilo pero no se pudo vincular: {message}"
                ));
            }
        } else {
            return false;
        }
        failed
    }
}
