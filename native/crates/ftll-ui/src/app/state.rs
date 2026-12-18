//! The app's state: what the daemon told us ([`Store`]), what the user is doing, and how to ask
//! the daemon for more. Every user action is a method here, so views stay declarative and tests
//! drive the same paths the buttons do.

use crate::i18n::Translate;
use std::sync::Arc;

use ftll_client::{Device, Outbox, Store, ThreadView, Update};
use ftll_protocol::{Command, ProjectId, Reply, RequestId, ThreadId};
use rune::TextEdit;

use crate::composer::{self, Composer};

#[derive(Default)]
pub struct State {
    pub store: Store,
    pub(crate) first_contact: crate::home::FirstContact,
    /// `None` until connected (and always in headless scenes).
    pub outbox: Option<Arc<dyn Outbox>>,
    pub selected: Option<ThreadId>,
    // Thread windows (N1)
    pub(crate) windows: crate::windows::Windows,
    /// The folder path typed into the sidebar's add-project field.
    pub project_path: TextEdit,
    pub composer: Composer,
    /// This machine, for files to attach and preferences. `None` in headless scenes.
    pub device: Option<Arc<dyn Device>>,
    /// A thread.create whose reply should open the new thread.
    open_on_reply: Option<RequestId>,
    /// Shown when an action can't even be sent.
    pub notice: Option<String>,
    // Sidebar & thread management
    pub sidebar: crate::sidebar::Sidebar,
    // Transcript
    pub transcript: crate::thread::TranscriptState,
    // Restyle
    pub appearance: crate::appearance::Appearance,
    // git
    pub git: crate::git::GitState,
    // Commander
    pub offline: crate::offline::Offline,
    // Design hill-climb: the commander's orchestrators, for the sidebar's top section. Empty
    // until the hub reports them.
    pub orchestrators: Vec<crate::sidebar::orchestrators::Orchestrator>,
    // terminal
    pub terminal: crate::terminal::Terminals,
    // Approvals
    pub approvals: crate::approvals::Ui,
    // Fleet UI
    pub machines: crate::machines::Machines,
    // Issues agents file (I1)
    pub feedback: crate::feedback::Feedback,
    // Boat machines (V1)
    pub boat: crate::boat::Boat,
    // Build hosts and device mirrors (F1)
    pub fleet: crate::fleet::Fleet,
    // Baku (B1)
    pub three_d: crate::three_d::ThreeD,
    // Swarms on the rail (B1)
    pub swarms: crate::swarms::SwarmsUi,
    // Commander (C1)
    pub chief: crate::chief::Ui,
    // Self-update (U6)
    /// The app taking its commander's build.
    pub app_update: crate::app_update::AppUpdate,
    // Palette, keys and notifications
    pub palette: crate::palette::Palette,
    pub keys: crate::keys::Keys,
    pub notify: crate::notify::Notify,
    // N2: announcements, the window title, F6 regions.
    pub a11y: crate::a11y::A11y,
    // N2: read aloud and dictation, through the host.
    pub speech: crate::speech::SpeechUi,
    // Hub core
    pub hub: crate::hub::HubUi,
    // Onboarding
    pub onboarding: crate::onboarding::Onboarding,
    // Thread extras (U4)
    pub search_ui: crate::search::SearchUi,
    pub details: crate::details::Details,
    // Settings and providers
    pub settings: crate::settings::Settings,
    /// Decodes attachment previews. `None` in headless scenes.
    pub images: Option<Arc<rune::ImageCache>>,
    // Files panel
    pub files: crate::files::FilesUi,
    pub panel: crate::panel::Panel,
    // Outbox and the decision queue
    pub queue: crate::queue::QueueUi,
    // Agents' visuals (V1)
    pub visuals: crate::visual::VisualUi,
    // Projects and scripts
    pub scripts: crate::scripts::ScriptsUi,
    // Motion (A1): a scene's scripted feed.
    pub motion: crate::motion::Motion,
    // Organize (N1): custom snooze, and what Copy copies.
    pub organize: crate::organize::Organize,
    /// Deep links (N1): a linked thread waiting for the commander's threads to load.
    pub links_pending: Option<ThreadId>,
    /// N2: a prompt link's prompt, on its way into a new thread's draft.
    pub prompt_link: Option<crate::prompt_links::Pending>,
    // Pull requests (N3)
    pub pulls: crate::pulls::Pulls,
    /// New and publish (N1): the New project and Publish dialogs.
    pub create: crate::create::CreateUi,
}

impl State {
    pub fn apply(&mut self, update: Update) {
        // git: replies to its requests, and what a status or a turn's end means for the diff.
        self.git_update(&update);
        // Files panel: replies to its requests and its search's batches.
        let folder_failed = self.files_update(&update);
        // Sidebar & thread management
        let title_failed = self.sidebar_update(&update);
        self.side_chat_update(&update);
        self.import_update(&update);
        self.relocate_update(&update);
        // Commander: a message its machine couldn't take now.
        self.offline_update(&update);
        let offered = matches!(&update, Update::Failed { request, .. }
            if self.offline.unsent.as_ref().is_some_and(|m| &m.request == request));
        // Fleet UI: answers to pairing, approval, revocation and renames.
        self.machines_update(&update);
        // Issues agents file (I1)
        self.feedback_update(&update);
        // Boat machines (V1)
        self.boat_update(&update);
        // Builds (F2): the open build log's pages.
        self.fleet_update(&update);
        // Build hosts and device mirrors (F1): setting Simlock up.
        self.setup_update(&update);
        // Dogfood follow-ups (F3): who can reach the commander.
        self.reach_update(&update);
        // Settings and providers: the commander's values, providers and tools.
        // Diagnostics already shows a failed check in the machine's card. A second
        // copy in the banner would move the whole page away from the pointer.
        let branch_read = self.project_branch_reply(&update);
        let inline_failure = matches!(&update, Update::Failed { request, error, command }
            if matches!(command, Some(Command::GitMessage { .. } | Command::GitWorktrees {machine: Some(_), ..}))
                || self.image_read_failed(request, error.code)
                || self.shows_check(request)
                || self.shows_artifact_read(request)
                || self.shows_visual_render(request)
                || self.shows_account_listing(request)
                || matches!(command, Some(Command::ThreadLogins { .. }))
                || self.scripts.initializing(request));
        self.settings_update(&update);
        // Dogfood follow-ups (F3): the first account's model, once what it needs is here.
        self.first_model_update(&update);
        self.first_model_step();
        // Composer
        match &update {
            Update::Replied { request, reply } => self.composer_reply(request, Some(reply)),
            // The offline offer owns the send until it is cancelled or answered.
            Update::Failed { request, .. } if !offered => self.composer_reply(request, None),
            _ => {}
        }
        // Automations: saves, previews and secrets.
        self.automations_update(&update);
        // Memory (H2): answers to the Memory tab's reads and changes.
        self.memory_update(&update);
        self.board_reply_update(&update);
        // Dreaming (H8): starts, reverts and config changes.
        self.dreams_update(&update);
        // Agents' visuals (V1): renders and browser links.
        self.visual_update(&update);
        // Artifacts (H5): answers to the Artifacts tab's reads and changes.
        self.artifacts_update(&update);
        // Projects and scripts: scripts, clones and restores.
        self.scripts_update(&update);
        // New and publish (N1): replies to New project and Publish.
        self.new_publish_update(&update);
        // Named swarms (H7): the Drive's reads and saves, and the create sheet's answer.
        self.captains_update(&update);
        // Host picker (U6): a thread started over elsewhere replaces the empty one.
        self.host_moved(&update);
        // Self-update (U6): the commander's app, to restart on.
        self.app_update_reply(&update);
        // Usage limits (U6): a finished run asks for the allowance again.
        self.limits_update(&update);
        // Pull requests (N3): the screen's lists, pages, diffs and acts. It says their failures
        // itself, so they don't also take the banner.
        let pulls_failed = self.pulls_update(&update) | self.issues_update(&update);
        if let Update::Replied {
            request,
            reply: Reply::Thread { thread },
        } = &update
            && self.opens_on(request)
        {
            self.open_on_reply = None;
            if self.can_open_created_thread(request) {
                self.select(thread.id.clone());
                // N2: a prompt link waiting on this thread fills its draft.
                self.prompt_landed(request);
            }
        }
        let mut held_prompt = None;
        if let Update::Failed { request, .. } = &update
            && self.opens_on(request)
        {
            self.open_on_reply = None;
            use crate::prompt_links::Pending;
            if matches!(&self.prompt_link, Some(Pending::Opening { request: id, .. }) if id == request)
                && let Some(Pending::Opening { prompt, .. }) = self.prompt_link.take()
            {
                held_prompt = Some(prompt);
            }
        }
        // Transcript
        if let Update::Stream {
            topic: ftll_client::Topic::Thread(thread),
            item,
        } = &update
            && self.selected.as_ref() == Some(thread)
        {
            self.transcript.observe(item);
        }
        // Onboarding: its replies, and where it is once connected.
        self.onboarding_update(&update);
        // Outbox and the decision queue: a refused answer, and whether a new queue came.
        self.queue_reply(&update);
        let queue = State::is_queue(&update);
        // Thread extras (U4): the palette's search, and answers to the details tab's actions.
        self.search_update(&update);
        self.details_update(&update);
        let log = self.store.log.clone();
        let retry = self.approvals.on_update(&update, held_prompt);
        // Palette, keys and notifications: what the update touches, before the store takes it.
        let touch = crate::notify::Touch::of(&update);
        // Hub core: the swarms' rows follow the hubs and the projects' names; what a swarm's
        // change says to the notifier, taken before the store takes it too.
        let hubs = matches!(
            &update,
            Update::Stream {
                topic: ftll_client::Topic::Hub | ftll_client::Topic::Shell,
                ..
            }
        );
        let swarms = matches!(
            &update,
            Update::Stream {
                topic: ftll_client::Topic::Hub,
                ..
            }
        );
        // Sidebar & thread management: a shell event that leaves its thread where the list has it
        // keeps the list's index; any other change to the shell rebuilds it (Q2).
        let keep = crate::sidebar::list::Keep::before(self, &update);
        let palette_move = crate::palette::StatusMove::before(self, &update, keep.as_ref());
        let regrouped = matches!(
            &update,
            Update::Stream {
                topic: ftll_client::Topic::Shell,
                item: ftll_protocol::StreamItem::Event(record),
            } if matches!(record.event, ftll_protocol::Event::ThreadGroupSet { .. })
        );
        let (shell_seq, thread_count, snapshot) = (
            self.store.shell.seq,
            self.store.shell.threads.len(),
            matches!(
                &update,
                Update::Stream {
                    item: ftll_protocol::StreamItem::Shell(_),
                    ..
                }
            ),
        );
        // N2: only a newly completed turn on the open thread can request a suggestion.
        let finished = self.suggestion_update(&update);
        let limit = crate::thread::recovery::observe(self, &update);
        self.chief_update(&update);
        let previous = swarms.then(|| self.store.hubs.chief.clone());
        let projects_changed = matches!(&update, Update::Stream {
            item: ftll_protocol::StreamItem::Event(record), ..
        } if matches!(record.event, ftll_protocol::Event::ProjectAdded { .. } | ftll_protocol::Event::ProjectUpdated { .. }));
        let refresh_logins = self.logins_update(&update);
        // The generative canvas (G1)
        let canvas = crate::chief::canvas::patch_of(&update);
        self.store.apply(update);
        if let Some(patch) = canvas {
            self.canvas_took(patch.as_ref());
        }
        if refresh_logins {
            self.refresh_thread_logins();
        }
        if snapshot {
            self.refresh_projects();
        } else if projects_changed {
            self.sync_projects();
        }
        if swarms || queue {
            let previous = previous.unwrap_or_else(|| self.store.hubs.chief.clone());
            self.chief_sync(previous.as_ref(), queue);
        }
        if let Some((thread, limited)) = limit {
            self.note_limit(&thread, limited);
        }
        if let Some(run) = finished {
            self.suggest_after(run);
        }
        if pulls_failed || branch_read || inline_failure || folder_failed || offered || title_failed {
            self.store.last_error = None;
        }
        let shell_changed =
            snapshot || self.store.shell.seq != shell_seq || self.store.shell.threads.len() != thread_count;
        if shell_changed {
            if snapshot || regrouped || self.store.shell.threads.len() != thread_count {
                self.refresh_group_choices();
            }
            self.composer.forget_thread_miss();
            self.init_changed();
        }
        crate::sidebar::list::Keep::after(self, keep, shell_changed);
        // Self-update (U6): machines being updated, as the fleet now shows them.
        if !self.machines.updating.is_empty() {
            self.updates_settled();
        }
        if hubs {
            self.hub_sync();
        } else if shell_changed {
            // Hub finish (H11): a reply read or unread moves a swarm's count.
            self.swarm_unread_sync();
        }
        if swarms {
            self.notify_swarms();
        }
        if let Some(touch) = touch {
            self.notify_update(touch);
        }
        if queue {
            self.queue_update();
        }
        if let Some(ask) = retry {
            self.retry(ask);
        }
        if log.is_some() && self.store.log != log {
            // The selection named a thread in a log that's gone.
            self.selected = None;
            self.chief = Default::default();
            self.sidebar.limited.clear();
            self.sidebar.title_error = None;
            self.sidebar.regenerating = None;
            self.open_on_reply = None;
        }
        // Transcript
        // Hub finish (H11): an orchestrator's chat shows what is for you, unless asked for all.
        self.chat_focus();
        let view = self.selected.as_ref().and_then(|id| self.store.threads.get(id));
        self.transcript.sync(view);
        if let Some(moved) = palette_move {
            moved.after(self);
        }
    }

    pub(crate) fn send(&mut self, command: Command) -> Option<RequestId> {
        match &self.outbox {
            Some(outbox) => {
                self.notice = None;
                Some(outbox.send(command))
            }
            None => {
                self.notice = Some(self.tr("Not connected to this machine yet.").into());
                None
            }
        }
    }

    pub fn new_thread(&mut self, project: ProjectId) {
        if self.needs_init(&project) {
            return;
        }
        // Fleet UI: a project on several machines asks where the thread runs.
        if self.pick_machine(&project) {
            return;
        }
        self.create_thread(project, ftll_protocol::placement::Place::Auto);
    }

    // Host picker (U6)
    /// The thread create whose reply opens the new thread, while one is on its way.
    pub(crate) fn opening(&self) -> Option<RequestId> {
        self.open_on_reply.clone()
    }

    pub(crate) fn opens_on(&self, request: &RequestId) -> bool {
        self.open_on_reply.as_ref() == Some(request)
    }

    /// Starts a thread in `project` on `on`, and opens it once the machine made it.
    pub(crate) fn create_thread(&mut self, project: ProjectId, on: ftll_protocol::placement::Place) {
        let workspace = self.new_thread_workspace(&project);
        self.create_thread_in(project, on, workspace);
    }

    pub(crate) fn create_thread_in(
        &mut self,
        project: ProjectId,
        on: ftll_protocol::placement::Place,
        workspace: ftll_protocol::WorkspaceChoice,
    ) {
        use ftll_protocol::placement::{self, Place};
        // Composer: new threads start on the model last picked.
        let model = self.composer.prefs.default_model.clone();
        let cold = match &on {
            Place::Machine { machine } if !crate::machines::picker::holds(self, &project, machine) => {
                Some((project.clone(), machine.clone()))
            }
            _ => None,
        };
        let command = match on {
            Place::Auto => Command::ThreadCreate {
                project,
                title: None,
                model,
                workspace,
            },
            // Fleet UI: a chosen machine.
            on => Command::Placement(placement::Command::ThreadCreate {
                project,
                title: None,
                model,
                workspace,
                on,
            }),
        };
        // N2: a superseded create can no longer open its prompt.
        if matches!(
            self.prompt_link,
            Some(crate::prompt_links::Pending::Opening { .. })
        ) {
            self.prompt_link = None;
        }
        self.open_on_reply = self.send(command);
        self.machines.preparing =
            cold.and_then(|(project, machine)| Some((self.opening()?, project, machine)));
        // Composer: and on its effort and mode, once the thread exists.
        if let Some(id) = self.open_on_reply.clone() {
            self.new_thread_asked(id);
        }
    }

    /// Asks for the selected thread again after the daemon couldn't send it. Nothing fetches it
    /// again on its own, so the same failure doesn't repeat by itself.
    pub fn retry_load(&mut self) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        if let Some(outbox) = &self.outbox
            && self.store.unavailable.remove(&thread).is_some()
        {
            outbox.watch(thread);
        }
    }

    pub fn select(&mut self, thread: ThreadId) {
        self.organize.index = None;
        if self.selected.as_ref() == Some(&thread) {
            return;
        }
        // A new step in the window's history: Back returns here, and Forward forgets its way.
        if let Some(previous) = self.selected.clone() {
            self.sidebar.back.push(previous);
            self.sidebar.forward.clear();
        }
        self.show(thread);
    }

    /// Back: the thread opened before this one.
    pub fn go_back(&mut self) {
        if self.projects_visible() {
            self.organize.index = None;
            return;
        }
        while let Some(to) = self.sidebar.back.pop() {
            if self.store.shell.thread(&to).is_some() {
                if let Some(here) = self.selected.clone() {
                    self.sidebar.forward.push(here);
                }
                self.show(to);
                self.keep_read();
                return;
            }
        }
    }

    /// Forward: the thread Back left.
    pub fn go_forward(&mut self) {
        while let Some(to) = self.sidebar.forward.pop() {
            if self.store.shell.thread(&to).is_some() {
                if let Some(here) = self.selected.clone() {
                    self.sidebar.back.push(here);
                }
                self.show(to);
                self.keep_read();
                return;
            }
        }
    }

    /// A search may open a message in the thread already selected behind another
    /// page. Reveal it without replacing its subscription or resetting its draft.
    pub(crate) fn show_thread_pane(&mut self) {
        self.organize.index = None;
        self.git.overview = None;
        self.leave_chief();
        self.machines.open = false;
        self.feedback.open = false;
        self.swarms.open = false;
        self.hub.open = None;
        self.board_watch();
        self.hub.automations.open = false;
        self.close_entry();
        self.sidebar.settings = false;
        self.close_pulls();
    }

    /// Opens `thread` without touching the history.
    fn show(&mut self, thread: ThreadId) {
        if self.selected.as_ref() == Some(&thread) {
            return;
        }
        if let Some(outbox) = &self.outbox {
            if let Some(previous) = self.selected.take() {
                outbox.unwatch(previous.clone());
                self.store.threads.remove(&previous);
            }
            outbox.watch(thread.clone());
        }
        self.show_thread_pane();
        self.approvals.forget_scope();
        self.notify_opened(&thread);
        // An open thread is a tab, at the end, until it is closed.
        if !self.sidebar.tabs.contains(&thread) {
            self.sidebar.tabs.push(thread.clone());
        }
        self.expand_visual(None);
        self.selected = Some(thread);
        self.composer.reset();
        // Dogfood follow-ups (F3): an opened thread's composer takes the keys, as T3's does,
        // however it was opened (a row, ⌘K, a search hit, the Inbox, a notification), so a
        // card's ↵, ⇧↵ and esc work at once. The field's model focus wins over where the press
        // or a closing palette leaves focus.
        self.composer.draft.focused = true;
        composer::opened(self);
        // Transcript
        self.transcript.reset();
        // Hub finish (H11): an orchestrator's chat shows what is for you, unless asked for all.
        self.chat_focus();
        let view = self.selected.as_ref().and_then(|id| self.store.threads.get(id));
        self.transcript.sync(view);
    }

    /// Leaves no thread open.
    pub fn deselect(&mut self) {
        let Some(previous) = self.selected.take() else {
            return;
        };
        if let Some(outbox) = &self.outbox {
            outbox.unwatch(previous.clone());
            self.store.threads.remove(&previous);
        }
        self.composer.reset();
        self.transcript.reset();
    }

    pub fn thread(&self) -> Option<&ThreadView> {
        self.store.threads.get(self.selected.as_ref()?)
    }

    pub fn running(&self) -> bool {
        let Some(id) = &self.selected else { return false };
        match self.store.threads.get(id) {
            Some(view) => view.running(),
            None => self.store.shell.thread(id).is_some_and(|t| t.status.is_running()),
        }
    }

    /// Stops the selected thread's running run, by id, so a resent stop can't hit a later run.
    pub fn stop(&mut self) {
        let Some(view) = self.thread() else { return };
        let running = view
            .runs
            .iter()
            .rev()
            .find(|r| r.status == ftll_protocol::RunStatus::Running)
            // Approvals: with no run of its own, the thread may still wait on its subagents, which
            // Stop ends too.
            .or_else(|| {
                view.thread
                    .status
                    .is_running()
                    .then(|| view.runs.last())
                    .flatten()
            });
        if let Some(run) = running.map(|r| r.id.clone()) {
            let thread = view.thread.id.clone();
            self.send(Command::RunInterrupt { thread, run });
        }
    }
}
