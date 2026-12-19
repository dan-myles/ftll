//! Pull requests (N3): a project's pull requests in the main column. The list with its filters
//! and search at the left; the open one's conversation, checks and files at the right, with
//! review, comment, labels, reviewers, merge, close and reopen.
//!
//! GitHub requests go through the Construct. A reply to a list,
//! page or diff that a newer request replaced is dropped, and so is one for a pull request no
//! longer open. An act waits for GitHub's answer and then reads the page and the list again;
//! while one is on its way the page's actions are held, so two clicks never send it twice.
//!
//! - [`view`]: how the screen draws.
//! - [`scenes`]: snapshots of each state, for `--snap`.

// Issues (N3)
mod browser;
mod detail;
pub(crate) mod files;
mod guide;
pub(crate) mod review;
use crate::i18n::Translate;
pub mod issues;
pub mod issues_view;
pub mod keys;
mod lines;
mod list_state;
pub(crate) use list_state::find_target;
mod preview;
pub mod saved;
pub mod scenes;
mod stack;
pub mod view;
pub(crate) mod work;

use ftll_client::Update;
use ftll_protocol::pulls::{self, Act, Command as Pr, Filter, Method, Patch, Verdict};
use ftll_protocol::{Command, ProjectId, Reply, RequestId};
use rune::TextEdit;
use rune_kit::diff::{DiffState, FileDiff};

use crate::app::State;

/// How many pull requests the list asks for.
pub const LIMIT: u32 = 50;

/// The open pull request's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Tab {
    #[default]
    Conversation,
    Checks,
    Files,
    Guide,
    Stack,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Conversation, Tab::Checks, Tab::Files, Tab::Guide];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Conversation => "Conversation",
            Tab::Checks => "Checks",
            Tab::Files => "Files",
            Tab::Guide => "Guide",
            Tab::Stack => "Stack",
        }
    }
}

/// What an act on its way is, for the page's line and to clear its field once it's done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acting {
    LineComment,
    Comment,
    Review(Verdict),
    Merge,
    Labels,
    Reviewers,
    Close,
    Reopen,
    Ready,
}

impl Acting {
    fn of(act: &Act) -> Self {
        match act {
            Act::LineComment { .. } | Act::LineReply { .. } => Acting::LineComment,
            Act::Comment { .. } => Acting::Comment,
            Act::Review { verdict, .. } => Acting::Review(*verdict),
            Act::Merge { .. } => Acting::Merge,
            Act::Labels { .. } => Acting::Labels,
            Act::Reviewers { .. } => Acting::Reviewers,
            Act::Close => Acting::Close,
            Act::Reopen => Acting::Reopen,
            Act::Ready => Acting::Ready,
        }
    }

    /// What the page says while it's on its way.
    pub fn doing(self) -> &'static str {
        match self {
            Acting::LineComment | Acting::Comment => "Commenting",
            Acting::Review(Verdict::Approve) => "Approving",
            Acting::Review(Verdict::RequestChanges) => "Requesting changes",
            Acting::Review(Verdict::Comment) => "Reviewing",
            Acting::Merge => "Merging",
            Acting::Labels => "Changing labels",
            Acting::Reviewers => "Updating reviewers",
            Acting::Close => "Closing",
            Acting::Reopen => "Reopening",
            Acting::Ready => "Marking ready",
        }
    }
}

/// The merge card, before it's sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MergeAsk {
    pub method: Method,
    pub delete_branch: bool,
}

/// Which of a project's lists the screen shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Kind {
    #[default]
    Pulls,
    Issues,
}

/// The Pull requests screen.
#[derive(Default)]
pub struct Pulls {
    /// The project whose pull requests take the main column.
    pub open: Option<ProjectId>,
    pub kind: Kind,
    pub issues: issues::IssuesUi,
    pub filter: Filter,
    pub captain: Option<ftll_protocol::captain::CaptainId>,
    pub choose_swarm: bool,
    swarm_glass: crate::theme::glass::Admission,
    pub query: TextEdit,
    pub views: saved::Menu,
    /// The search the list answers, to tell when the field has moved on.
    pub searched: String,
    pub rows: Vec<pulls::Row>,
    pub me: Option<String>,
    /// The list's request on its way; any other list reply is stale.
    pub listing: Option<RequestId>,
    pub listed: bool,
    pub list_error: Option<String>,
    /// The pull request open at the right.
    pub number: Option<u64>,
    /// The result caption while Search shows just this pull, without the repository list.
    preview: Option<String>,
    pub page: Option<Box<pulls::View>>,
    pub viewing: Option<RequestId>,
    pub page_error: Option<String>,
    pub tab: Tab,
    detail: bool,
    split: bool,
    composing: bool,
    checking_merge: Option<MergeAsk>,
    // Files
    files: files::Files,
    review: Option<review::Draft>,
    review_glass: crate::theme::glass::Admission,
    pub diff: DiffState,
    pub line: lines::Draft,
    pub guide: guide::Guide,
    pub stack_open: bool,
    /// The pull request and head the diff is of.
    pub diff_of: Option<(u64, String)>,
    pub diffing: Option<RequestId>,
    pub diff_error: Option<String>,
    pub diff_cut: bool,
    /// Paths whose patch didn't come.
    pub diff_missing: usize,
    // Acting
    pub reply: TextEdit,
    pub label: TextEdit,
    pub reviewer: TextEdit,
    pub acting: Option<(RequestId, u64, Acting)>,
    pub act_error: Option<String>,
    /// What the last act did, until the next one or another pull request.
    pub done: Option<&'static str>,
    pub merge: Option<MergeAsk>,
    pub confirm_close: bool,
}

pub(crate) fn ready(page: &pulls::View) -> bool {
    use ftll_protocol::git::{PrChecks, PrReview, PrState};
    page.row.state == PrState::Open
        && page.row.review == PrReview::Approved
        && page.row.checks == PrChecks::Passing
        && page.mergeable == pulls::Mergeable::Clean
        && !page.head_oid.is_empty()
}

impl Pulls {
    /// Whether a page's actions are held: one act at a time, and none on a page being read again
    /// after one. Until the new page comes the shown one is stale: a merged pull request would
    /// offer Merge and Close again for a moment before they went (Motion, A1).
    pub fn busy(&self) -> bool {
        self.acting.is_some() || (self.viewing.is_some() && self.page.is_some())
    }
}

/// Every file of a diff as rune-kit reads it; a file whose patch didn't come shows empty.
pub fn files_of(patches: &[Patch]) -> (Vec<FileDiff>, usize) {
    let mut missing = 0;
    let files = patches
        .iter()
        .map(|p| {
            match p
                .patch
                .as_deref()
                .and_then(|patch| rune_kit::diff::parse(patch).into_iter().next())
            {
                Some(file) => file,
                None => {
                    missing += 1;
                    FileDiff::between(None, Some(p.path.clone()), "", "")
                }
            }
        })
        .collect();
    (files, missing)
}

impl State {
    /// Opens `project`'s pull requests in the main column and reads its list.
    pub fn open_pulls(&mut self, project: ProjectId) {
        self.show_pulls(project);
        self.pulls.preview = None;
        match self.pulls.kind {
            Kind::Pulls => self.pulls_list(),
            Kind::Issues => self.issues_list(),
        }
    }

    pub(crate) fn preview_pull(&mut self, project: ProjectId, number: u64, caption: String) {
        self.pulls.kind = Kind::Pulls;
        self.show_pulls(project);
        self.pulls.preview = Some(caption);
        self.pulls.tab = Tab::Conversation;
        self.pulls_select(number);
        if self.pulls.viewing.is_none() && self.pulls.page.is_none() {
            self.pulls.page_error = self.notice.take();
        }
    }

    fn show_pulls(&mut self, project: ProjectId) {
        // Swarms on the rail (B1): one screen in the main column at a time.
        self.swarms.open = false;
        // One screen in the main column at a time.
        self.machines.open = false;
        self.feedback.open = false;
        self.sidebar.settings = false;
        self.hub.open = None;
        self.board_watch();
        self.hub.automations.open = false;
        self.close_entry();
        if self.pulls.open.as_ref() != Some(&project) {
            let kind = self.pulls.kind;
            self.pulls = Pulls {
                filter: self.pulls.filter,
                kind,
                ..Pulls::default()
            };
        }
        self.pulls_back();
        self.pulls.open = Some(project);
    }

    /// Shows the project's pull requests or its issues, reading the list the first time.
    pub fn pulls_kind(&mut self, kind: Kind) {
        if self.pulls.kind == kind {
            return;
        }
        self.pulls_back();
        self.pulls.kind = kind;
        match kind {
            Kind::Pulls if !self.pulls.listed && self.pulls.listing.is_none() => self.pulls_list(),
            Kind::Issues if !self.pulls.issues.listed && self.pulls.issues.listing.is_none() => {
                self.issues_list()
            }
            _ => {}
        }
    }

    /// The issues of the selected thread's project: what the palette's action opens.
    pub fn open_issues_here(&mut self) {
        self.pulls.kind = Kind::Issues;
        self.open_pulls_here();
    }

    /// The selected thread's project, else the first one: what the palette's action opens.
    pub fn open_pulls_here(&mut self) {
        let project = self
            .selected_project()
            .or_else(|| self.store.shell.projects.first().map(|p| p.id.clone()));
        match project {
            Some(project) => self.open_pulls(project),
            None => self.notice = Some(self.tr("Add a project to see its pull requests.").into()),
        }
    }

    pub fn close_pulls(&mut self) {
        self.pulls.preview = None;
        self.pulls_back();
        self.pulls.open = None;
        self.pulls.listing = None;
        self.pulls.viewing = None;
        self.pulls.diffing = None;
        self.pulls.guide.writing = None;
        self.pulls.issues.listing = None;
        self.pulls.issues.viewing = None;
    }

    fn pulls_project(&self) -> Option<&ftll_protocol::Project> {
        let open = self.pulls.open.as_ref()?;
        self.store.shell.projects.iter().find(|p| &p.id == open)
    }

    /// Reads the list for the filter and the search as they are now.
    pub fn pulls_list(&mut self) {
        let Some(project) = self.pulls.open.clone() else {
            return;
        };
        let query = self.pulls.query.text.trim().to_owned();
        self.pulls.searched = query.clone();
        self.pulls.list_error = None;
        self.pulls.listing = self.send(Command::Pulls(Pr::List {
            project,
            filter: self.pulls.filter,
            captain: self.pulls.captain.clone(),
            query,
            limit: LIMIT,
        }));
    }

    pub fn pulls_swarm(&mut self, captain: Option<ftll_protocol::captain::CaptainId>) {
        self.pulls.choose_swarm = false;
        if captain != self.pulls.captain {
            self.pulls.captain = captain;
            self.pulls.rows.clear();
            self.pulls.listed = false;
            self.pulls_list();
        }
    }

    pub fn pulls_filter(&mut self, filter: Filter) {
        if self.pulls.filter != filter {
            self.pulls.filter = filter;
            self.pulls.rows.clear();
            self.pulls.listed = false;
            self.pulls_list();
        }
    }

    fn github_pulls(&self) -> bool {
        self.pulls_project().and_then(list_state::github_repo).is_some()
    }

    pub(crate) fn toggle_pulls_layout(&mut self) {
        self.pulls.split = !self.pulls.split;
        if self.pulls.split
            && self.pulls.number.is_none()
            && let Some(first) = self.pulls.rows.first()
        {
            self.pulls_select(first.number);
        }
    }

    fn pulls_back(&mut self) {
        self.pulls.files.picking = false;
        self.pulls.review = None;
        self.pulls.checking_merge = None;
        self.pulls.merge = None;
        if self.pulls.detail {
            self.pulls.detail = false;
            self.pulls.tab = Tab::Conversation;
        }
    }

    fn open_pull(&mut self, number: u64) {
        if self.github_pulls() {
            self.pulls.detail = true;
            self.pulls.tab = Tab::Conversation;
            self.pulls.merge = None;
            self.pulls.confirm_close = false;
        }
        self.pulls_select(number);
    }

    /// The project behind a linked GitHub PR must match before using a
    /// project-scoped page or carrying its head into a merge confirmation.
    pub(crate) fn linked_repository(&self, project: &ProjectId, pr: &ftll_protocol::git::ThreadPr) -> bool {
        self.store
            .shell
            .projects
            .iter()
            .find(|p| &p.id == project)
            .and_then(list_state::github_repo)
            .is_some_and(|repo| {
                pr.url
                    .eq_ignore_ascii_case(&format!("https://github.com/{repo}/pull/{}", pr.number))
            })
    }

    pub(crate) fn open_linked_files(&mut self, project: ProjectId, number: u64) {
        self.pulls.kind = Kind::Pulls;
        self.open_pulls(project);
        self.open_pull(number);
        self.pulls_tab(Tab::Files);
    }

    pub(crate) fn open_linked_merge(&mut self, project: ProjectId, page: pulls::View) {
        if !ready(&page)
            || self.pulls.acting.is_some()
            || !self
                .thread_pr()
                .is_some_and(|pr| pr.url == page.url && self.linked_repository(&project, pr))
        {
            return;
        }
        self.pulls.kind = Kind::Pulls;
        self.open_pulls(project);
        self.open_pull(page.row.number);
        self.pulls.page = Some(Box::new(page));
        self.pulls_ask_merge(true);
    }

    /// Opens pull request `number` at the right and reads its page.
    pub fn pulls_select(&mut self, number: u64) {
        if self.pulls.number != Some(number) {
            self.pulls.reset_diff();
            self.pulls.stack_open = false;
            self.pulls.number = Some(number);
            self.pulls.page = None;
            self.pulls.page_error = None;
            self.pulls.merge = None;
            self.pulls.confirm_close = false;
            self.pulls.act_error = None;
            self.pulls.done = None;
            self.pulls.reply = TextEdit::default();
            self.pulls.composing = false;
        }
        self.pulls_read();
    }

    /// Reads the open pull request's page again.
    pub fn pulls_read(&mut self) {
        let (Some(project), Some(number)) = (self.pulls.open.clone(), self.pulls.number) else {
            return;
        };
        self.pulls.checking_merge = None;
        self.pulls.viewing = self.send(Command::Pulls(Pr::View { project, number }));
    }

    pub fn pulls_tab(&mut self, tab: Tab) {
        if self.pulls.tab != tab {
            self.pulls.files.picking = false;
            self.pulls.checking_merge = None;
            self.pulls.merge = None;
        }
        self.pulls.tab = tab;
        if matches!(tab, Tab::Files | Tab::Guide) {
            self.pulls_diff();
        }
    }

    /// Reads the diff, unless the one shown is of this pull request at its current head.
    fn pulls_diff(&mut self) {
        let (Some(project), Some(page)) = (self.pulls.open.clone(), self.pulls.page.as_ref()) else {
            return;
        };
        let at = (page.row.number, page.head_oid.clone());
        if self.pulls.diff_of.as_ref() == Some(&at) || self.pulls.diffing.is_some() {
            return;
        }
        self.pulls.diff_error = None;
        self.pulls.diffing = self.send(Command::Pulls(Pr::Diff {
            project,
            number: at.0,
            head: Some(at.1),
        }));
    }

    /// Sends `act` on the open pull request, unless one is on its way or it can't be right.
    pub fn pulls_act(&mut self, act: Act) {
        let (Some(project), Some(number)) = (self.pulls.open.clone(), self.pulls.number) else {
            return;
        };
        if self.pulls.busy() {
            return;
        }
        if let Some(why) = act.invalid() {
            self.pulls.act_error = Some(why);
            return;
        }
        let acting = Acting::of(&act);
        self.pulls.act_error = None;
        self.pulls.done = None;
        if let Some(id) = self.send(Command::Pulls(Pr::Act { project, number, act })) {
            self.pulls.acting = Some((id, number, acting));
        }
    }

    /// The composer's text as a comment, or as a review with `verdict`.
    pub fn pulls_say(&mut self, verdict: Option<Verdict>) {
        let body = self.pulls.reply.text.to_owned();
        self.pulls_act(match verdict {
            None => Act::Comment { body },
            Some(verdict) => Act::Review { verdict, body },
        });
    }

    pub fn pulls_add_label(&mut self) {
        let name = self.pulls.label.text.trim().to_owned();
        if !name.is_empty() {
            self.pulls_act(Act::Labels {
                add: vec![name],
                remove: Vec::new(),
            });
        }
    }

    pub fn pulls_remove_label(&mut self, name: String) {
        self.pulls_act(Act::Labels {
            add: Vec::new(),
            remove: vec![name],
        });
    }

    pub fn pulls_add_reviewer(&mut self) {
        let name = self.pulls.reviewer.text.trim().trim_start_matches('@').to_owned();
        if !name.is_empty() {
            self.pulls_act(Act::Reviewers {
                add: vec![name],
                remove: Vec::new(),
            });
        }
    }

    /// Opens the merge card, or closes it.
    pub fn pulls_ask_merge(&mut self, open: bool) {
        if open && self.github_pulls() && !self.pulls.page.as_deref().is_some_and(ready) {
            return;
        }
        self.pulls.checking_merge = None;
        self.pulls.merge = open.then_some(MergeAsk {
            method: Method::Squash,
            delete_branch: true,
        });
        self.pulls.confirm_close = false;
    }

    /// Merges at the head the page was read at: GitHub refuses it if the branch moved since.
    pub fn pulls_merge(&mut self) {
        let (Some(ask), Some(page)) = (self.pulls.merge, self.pulls.page.as_ref()) else {
            return;
        };
        if self.pulls.busy() {
            return;
        }
        if self.github_pulls() || self.pulls.detail {
            if ready(page) {
                self.pulls_read();
                self.pulls.checking_merge = self.pulls.viewing.as_ref().map(|_| ask);
            }
            return;
        }
        self.send_merge(ask, page.head_oid.clone());
    }

    fn send_merge(&mut self, ask: MergeAsk, head: String) {
        self.pulls_act(Act::Merge {
            method: ask.method,
            head,
            delete_branch: ask.delete_branch,
        });
    }

    /// Replies to the screen's requests. A reply to a request it no longer waits on is dropped.
    /// True when it was a failure of one of the screen's own requests, which it shows itself.
    pub fn pulls_update(&mut self, update: &Update) -> bool {
        let language = self.keys.remembered.language;
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error.message.clone())),
            _ => return false,
        };
        let failed = outcome.is_err();
        if self.pulls.guide.writing.as_ref() == Some(request) {
            self.pulls.guide_reply(language, outcome);
            return failed;
        }
        let p = &self.pulls;
        let ours = [&p.listing, &p.viewing, &p.diffing]
            .into_iter()
            .any(|id| id.as_ref() == Some(request))
            || p.acting.as_ref().is_some_and(|(id, ..)| id == request);
        if !ours {
            return false;
        }
        let github = self.github_pulls();
        let p = &mut self.pulls;
        if p.listing.as_ref() == Some(request) {
            p.listing = None;
            match outcome {
                Ok(Reply::Pulls(pulls::Reply::List { rows, me })) => {
                    p.rows = rows.clone();
                    p.views.sort.order(&mut p.rows);
                    p.me = me.clone();
                    p.listed = true;
                    // Only the split layout needs a page before the user picks a row.
                    if (!github || p.split)
                        && p.number.is_none()
                        && let Some(first) = p.rows.first().map(|r| r.number)
                    {
                        self.pulls_select(first);
                    }
                }
                Ok(_) => {}
                Err(message) => {
                    p.list_error = Some(message);
                    p.listed = true;
                }
            }
        } else if p.viewing.as_ref() == Some(request) {
            p.viewing = None;
            let confirmation = p.checking_merge.take();
            let reviewing = p
                .review
                .as_mut()
                .and_then(|r| r.checking.take())
                .filter(|(id, _)| id == request);
            match outcome {
                Ok(Reply::Pulls(pulls::Reply::View { view })) if Some(view.row.number) == p.number => {
                    // The list's row follows the page, which is newer.
                    if let Some(row) = p.rows.iter_mut().find(|r| r.number == view.row.number) {
                        *row = view.row.clone();
                    }
                    // The Construct supplies the decision and GitHub enforces the
                    // exact head on mutation. Never transfer consent to a new tip.
                    let same_branch = p.page.as_ref().is_some_and(|old| {
                        old.head_oid == view.head_oid
                            && old.row.head == view.row.head
                            && old.row.base == view.row.base
                    });
                    if github && (!same_branch || !ready(view)) {
                        p.merge = None;
                    }
                    if !same_branch || !view.row.state.is_open() {
                        if reviewing.is_some() {
                            p.act_error = Some(localized!(
                                language,
                                "The pull request changed. Review the new version before submitting.",
                                "La solicitud cambió. Revisa la nueva versión antes de enviarla."
                            ));
                        }
                        p.review = None;
                    }
                    if !view.row.state.is_open() {
                        p.merge = None;
                        p.confirm_close = false;
                    }
                    if p.page.as_ref().is_some_and(|old| old.head_oid != view.head_oid) {
                        p.reset_diff();
                        p.merge = None;
                    }
                    p.page = Some(view.clone());
                    if p.diff_of.is_some() {
                        p.anchors();
                    }
                    p.page_error = None;
                    if let Some((_, act)) = reviewing
                        && p.review.is_some()
                    {
                        review::checked(self, act);
                    } else if let Some(ask) = confirmation {
                        p.merge = None;
                        if github && same_branch && ready(view) {
                            self.send_merge(ask, view.head_oid.clone());
                        } else {
                            self.pulls.act_error = Some(localized!(
                                language,
                                "The pull request changed. Review it again before merging.",
                                "La solicitud cambió. Revísala antes de fusionarla."
                            ));
                        }
                    } else if matches!(p.tab, Tab::Files | Tab::Guide) {
                        self.pulls_diff();
                    }
                }
                Ok(_) => {}
                Err(message) => {
                    p.merge = None;
                    if reviewing.is_some() {
                        p.act_error = Some(message);
                    } else {
                        p.page_error = Some(message);
                    }
                }
            }
        } else if p.diffing.as_ref() == Some(request) {
            p.diffing = None;
            match outcome {
                Ok(Reply::Pulls(pulls::Reply::Diff { files, cut })) => {
                    let Some(page) = p.page.as_ref() else {
                        return failed;
                    };
                    let (parsed, missing) = files_of(files);
                    p.diff = DiffState::new(parsed);
                    p.diff_of = Some((page.row.number, page.head_oid.clone()));
                    p.anchors();
                    p.diff_cut = *cut;
                    p.diff_missing = missing;
                    p.guide = guide::Guide::from_files(p.diff.files());
                }
                Ok(_) => {}
                Err(message) => p.diff_error = Some(message),
            }
        } else if p.acting.as_ref().is_some_and(|(id, ..)| id == request) {
            let Some((_, number, acting)) = p.acting.take() else {
                return failed;
            };
            match outcome {
                Ok(_) => {
                    if p.number != Some(number) {
                        self.pulls_list();
                        return failed;
                    }
                    p.done = Some(match acting {
                        Acting::Comment | Acting::LineComment => "Comment posted",
                        Acting::Review(Verdict::Approve) => "Approved",
                        Acting::Review(Verdict::RequestChanges) => "Changes requested",
                        Acting::Review(Verdict::Comment) => "Review posted",
                        Acting::Merge => "Merged",
                        Acting::Labels => "Labels changed",
                        Acting::Reviewers => "Reviewers updated",
                        Acting::Close => "Closed",
                        Acting::Reopen => "Reopened",
                        Acting::Ready => "Ready for review",
                    });
                    match acting {
                        Acting::LineComment => p.clear_line(),
                        Acting::Comment | Acting::Review(_) => {
                            p.review = None;
                            p.reply = TextEdit::default();
                            p.composing = false;
                        }
                        Acting::Labels => p.label = TextEdit::default(),
                        Acting::Reviewers => p.reviewer = TextEdit::default(),
                        // The merge and close cards stay, held, until the page is read again:
                        // then they go as the pull request shows merged or closed, in one beat
                        // (Motion, A1).
                        Acting::Merge | Acting::Close | Acting::Reopen | Acting::Ready => {}
                    }
                    if p.number == Some(number) {
                        self.pulls_read();
                    }
                    if self.pulls.viewing.is_none() {
                        self.pulls.merge = None;
                        self.pulls.confirm_close = false;
                    }
                    self.pulls_list();
                }
                Err(message) if p.number == Some(number) => p.act_error = Some(message),
                Err(_) => {}
            }
        }
        failed
    }
}
