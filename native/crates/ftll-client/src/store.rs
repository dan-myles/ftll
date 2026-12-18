//! What a client knows about one daemon: a fold over the [`Update`]s its connection delivers.
//!
//! Pure and synchronous: the UI owns a [`Store`] and applies updates on its own thread.

use std::collections::HashMap;

use ftll_protocol::{
    Command, Event, EventRecord, LogId, MachineId, Project, ProjectId, QueuedMessage, Reply, RequestId,
    RpcError, Run, RunId, RunStatus, RuntimeMode, Seq, ShellSnapshot, StreamItem, Thread, ThreadId,
    ThreadSnapshot, ThreadStatus, TurnItem, TurnItemId, Usage,
};

/// Which stream an item came from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Topic {
    Shell,
    Thread(ThreadId),
    // Fleet UI
    /// The commander's machines and devices ([`ftll_protocol::machine::Fleet`]).
    Fleet,
    // Hub core
    /// Every project hub ([`ftll_protocol::hub::Hubs`]).
    Hub,
    // Files panel
    /// One content search, by the id [`crate::Outbox::grep`] returned. Not kept in the store.
    Grep(RequestId),
    // Automations
    /// Every automation ([`ftll_protocol::automation::Automations`]).
    Automations,
    // Outbox and the decision queue
    /// The decision queue ([`ftll_protocol::queue::Queue`]).
    Queue,
    // Board
    /// The Board page the app watches ([`ftll_protocol::hub::board::BoardPage`]).
    Board,
    // The fleet map (V2)
    /// The commander's links and what moves on them, while the map is watched
    /// ([`ftll_protocol::flows::Flows`]).
    Flows,
    // The generative canvas (G1)
    /// The Construct's canvas ([`ftll_protocol::canvas::Document`]), as snapshots and patches.
    Canvas,
}

/// Everything a connection reports.
#[derive(Debug, Clone, PartialEq)]
pub enum Update {
    Connecting,
    Connected {
        machine: MachineId,
        log: LogId,
    },
    Disconnected {
        reason: String,
    },
    Stream {
        topic: Topic,
        item: StreamItem,
    },
    Replied {
        request: RequestId,
        reply: Reply,
    },
    Failed {
        request: RequestId,
        command: Option<Command>,
        error: RpcError,
    },
    /// FTLL refused to follow `topic` (a thread it couldn't read, say), so it isn't followed.
    Unavailable {
        topic: Topic,
        error: RpcError,
    },
    // Offline upgrades (U7)
    /// A refusal can name an exact release even before a link is up.
    AppUpgrade(Option<String>),
    /// The remote host must move forward. Never install an older app for it.
    ConstructUpgrade(String),
    // Connection lamp (O2)
    /// What the link to the commander is: on connecting, and again when its route or round trip
    /// changes.
    Link(LinkInfo),
}

/// The link to the commander, as the app shows it (O2): who answered, on what build, and how the
/// bytes travel.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LinkInfo {
    /// The commander's name from the handshake.
    pub name: String,
    /// Its build, e.g. `ftll 0.1.1 (build 4f2a9c1e7b03)`.
    pub software: Option<String>,
    pub route: Option<ftll_protocol::machine::Route>,
    /// The round trip in milliseconds, when the transport measures it.
    pub rtt_ms: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub enum Connection {
    #[default]
    Connecting,
    Connected {
        machine: MachineId,
    },
    Disconnected {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shell {
    /// `None` until the first snapshot.
    pub seq: Option<Seq>,
    pub projects: Vec<Project>,
    /// Newest activity first.
    pub threads: Vec<Thread>,
    /// Runs seen starting and not yet ending, per thread: a thread is idle only once none is
    /// going (a user's run can wait while the agent's own work runs).
    going: HashMap<ThreadId, Vec<RunId>>,
    // Approvals
    /// The mode new threads start in.
    pub default_runtime_mode: RuntimeMode,
    // S5: who started a thread
    /// The threads an agent started, as the commander says ([`ShellSnapshot::agents`] and
    /// `thread.launched`).
    agents: std::collections::HashSet<ThreadId>,
}

impl Shell {
    /// Whether an agent started `thread` (with FTLL's tools), rather than the user.
    pub fn by_agent(&self, thread: &ThreadId) -> bool {
        self.agents.contains(thread)
    }

    pub fn threads_in<'a>(&'a self, project: &'a ProjectId) -> impl Iterator<Item = &'a Thread> + 'a {
        self.threads.iter().filter(move |t| &t.project == project)
    }

    pub fn thread(&self, id: &ThreadId) -> Option<&Thread> {
        self.threads.iter().find(|t| &t.id == id)
    }

    fn reset(&mut self, snapshot: ShellSnapshot) {
        *self = Shell {
            seq: Some(snapshot.seq),
            projects: snapshot.projects,
            threads: snapshot.threads,
            going: HashMap::new(),
            default_runtime_mode: snapshot.default_runtime_mode,
            agents: snapshot.agents.into_iter().collect(),
        };
    }

    fn touch(&mut self, id: &ThreadId, at: i64, change: impl FnOnce(&mut Thread)) {
        if let Some(index) = self.threads.iter().position(|t| &t.id == id) {
            let thread = &mut self.threads[index];
            change(thread);
            thread.updated_at = at;
            // To the top, in one pass over the threads above it (a remove and an insert at 0
            // each moved all of them).
            self.threads[..=index].rotate_right(1);
        }
    }

    fn apply(&mut self, record: &EventRecord) {
        if self.seq.is_some_and(|seq| record.seq <= seq) {
            return;
        }
        self.seq = Some(record.seq);
        match &record.event {
            Event::ProjectAdded { project } => {
                // Commander: a project another machine already had comes again with a checkout
                // more, so the newer copy replaces the one held.
                match self.projects.iter_mut().find(|p| p.id == project.id) {
                    Some(stored) => *stored = project.clone(),
                    None => self.projects.push(project.clone()),
                }
            }
            Event::ThreadCreated { thread } => {
                self.threads.retain(|t| t.id != thread.id);
                self.threads.insert(0, thread.clone());
            }
            // S5
            Event::ThreadLaunched { thread } => {
                self.agents.insert(thread.clone());
            }
            // Thread transfer (H9): a thread moved here is new to this machine's sidebar.
            Event::ThreadImported { thread, .. } => {
                self.threads.retain(|t| t.id != thread.id);
                self.threads.insert(0, thread.clone());
            }
            Event::ThreadRenamed { thread, title } => self.touch(thread, record.at, |t| {
                t.title.clone_from(title);
                // Sidebar & thread management
                t.sidebar.title_revision += 1;
            }),
            Event::RunStarted { run } => {
                self.going
                    .entry(run.thread.clone())
                    .or_default()
                    .push(run.id.clone());
                self.touch(&run.thread, record.at, |t| {
                    t.status = ThreadStatus::Running;
                    t.activity = None;
                    t.sidebar.wake();
                })
            }
            Event::RunFinished { thread, run, outcome } => {
                let going = self.going.entry(thread.clone()).or_default();
                going.retain(|r| r != run);
                let idle = going.is_empty();
                if idle {
                    self.going.remove(thread);
                }
                self.touch(thread, record.at, |t| {
                    if idle {
                        t.status = ThreadStatus::after(outcome);
                    }
                    t.activity = None;
                    t.sidebar.run_finished(outcome);
                })
            }
            Event::ItemUpserted { .. } | Event::ItemTextAppended { .. } => {}
            // Sidebar & thread management
            Event::ProjectUpdated { .. }
            | Event::ThreadPlaced { .. }
            | Event::ThreadTitled { .. }
            | Event::ThreadsReordered { .. }
            | Event::ThreadUnreadSet { .. }
            // Thread groups (N1)
            | Event::ThreadGroupSet { .. }
            | Event::ThreadDeleted { .. } => self.apply_sidebar(&record.event, record.at),
            // Approvals
            Event::ThreadStatusChanged { thread, activity: Some(line), .. } => {
                if let Some(t) = self.threads.iter_mut().find(|t| &t.id == thread)
                    && t.status == ThreadStatus::Running
                {
                    t.activity = Some(line.clone());
                }
            }
            Event::ThreadStatusChanged { thread, status, activity: None } => {
                self.touch(thread, record.at, |t| {
                    t.status = *status;
                    t.activity = None;
                })
            }
            Event::ThreadRuntimeModeSet { thread, mode } => {
                self.touch(thread, record.at, |t| t.runtime_mode = *mode)
            }
            Event::DefaultRuntimeModeSet { mode } => self.default_runtime_mode = *mode,
            Event::ThreadPermissionsGranted { thread, grants } => {
                self.touch(thread, record.at, |t| t.grants.extend(grants.iter().cloned()))
            }
            Event::ThreadPermissionRevoked { thread, grant } => {
                self.touch(thread, record.at, |t| t.grants.retain(|held| held != grant))
            }
            Event::ProjectTrustSet { project, trust } => {
                if let Some(known) = self.projects.iter_mut().find(|p| p.id == *project) {
                    known.trust = *trust;
                }
            }
            // Git actions: in place, without moving the thread up.
            Event::ThreadPrLinked { thread, pr } | Event::ThreadPrUpdated { thread, pr } => {
                if let Some(t) = self.threads.iter_mut().find(|t| &t.id == thread) {
                    t.pr = Some(pr.clone());
                }
            }
            Event::ThreadPrUnlinked { thread } => {
                if let Some(t) = self.threads.iter_mut().find(|t| &t.id == thread) {
                    t.pr = None;
                }
            }
            // Per-thread login
            Event::ThreadLoginChanged { thread, login } => {
                if let Some(t) = self.threads.iter_mut().find(|t| &t.id == thread) {
                    t.login.clone_from(login);
                }
            }
            // Resume at reset (U6)
            Event::ThreadResumeSet { thread, resume } => {
                if let Some(t) = self.threads.iter_mut().find(|t| &t.id == thread) {
                    t.resume_at = *resume;
                }
            }
            // Cleanup (N3): in place, without moving the thread up.
            Event::ThreadWorktreeParked { thread, branch } => {
                if let Some(w) = self
                    .threads
                    .iter_mut()
                    .find(|t| &t.id == thread)
                    .and_then(|t| t.workspace.as_mut())
                {
                    w.parked = branch.clone();
                }
            }
            // Issues (N3): in place, without moving the thread up.
            Event::ThreadIssueSet { thread, issue } => {
                if let Some(t) = self.threads.iter_mut().find(|t| &t.id == thread) {
                    t.issue = issue.clone();
                }
            }
            // Commander: its subjects reach the app on streams of their own.
            Event::Machine(_)
            | Event::Placement(_)
            | Event::Config(_)
            | Event::Hub(_)
            | Event::Automation(_)
            | Event::Captain(_)
            // Batches (H10)
            | Event::Swarm(_)
            | Event::Tool(_)
            | Event::Executor(_)
            | Event::Catalog(_)
            // Outbox and the decision queue
            | Event::Queue(_) => {}
            // Composer
            event => composer::apply_shell(self, event),
        }
    }
}

/// One thread's transcript.
#[derive(Debug, Clone, PartialEq)]
pub struct ThreadView {
    pub seq: Seq,
    pub thread: Thread,
    pub runs: Vec<Run>,
    /// In transcript order.
    pub items: Vec<TurnItem>,
    index: HashMap<TurnItemId, usize>,
    // Composer
    /// Messages waiting for the run to complete, first to send first.
    pub queue: Vec<QueuedMessage>,
    pub usage: Option<Usage>,
    /// The ordinal where the current backend session began: earlier messages can't be rewound to.
    pub session_from: Option<u64>,
    /// Messages the backend may not have, with why.
    pub undelivered: Vec<ftll_protocol::Undelivered>,
}

impl ThreadView {
    pub fn from_snapshot(snapshot: ThreadSnapshot) -> Self {
        let mut view = ThreadView {
            seq: snapshot.seq,
            thread: snapshot.thread,
            runs: snapshot.runs,
            items: Vec::new(),
            index: HashMap::new(),
            queue: snapshot.queue,
            usage: snapshot.usage,
            session_from: snapshot.session_from,
            undelivered: snapshot.undelivered,
        };
        // A daemon sends items in transcript order with unique ids: taken whole and indexed in
        // one pass, not grown and placed one by one (a 5,000-turn thread's 35,000 items, Q2).
        // Anything else (a straggler, a duplicate id, an equal ordinal, which `upsert` places
        // before its equals) goes through `upsert`, as it always did.
        let ascending = snapshot
            .items
            .windows(2)
            .all(|pair| pair[0].ordinal < pair[1].ordinal);
        if ascending {
            let mut index = HashMap::with_capacity(snapshot.items.len());
            let unique = snapshot
                .items
                .iter()
                .enumerate()
                .all(|(at, item)| index.insert(item.id.clone(), at).is_none());
            if unique {
                view.items = snapshot.items;
                view.index = index;
                return view;
            }
        }
        for item in snapshot.items {
            view.upsert(item);
        }
        view
    }

    pub fn running(&self) -> bool {
        self.thread.status.is_running()
    }

    fn upsert(&mut self, item: TurnItem) {
        match self.index.get(&item.id) {
            Some(&at) => self.items[at] = item,
            None => {
                // Items arrive in ordinal order; place any straggler where it belongs.
                let at = self.items.partition_point(|i| i.ordinal < item.ordinal);
                if at == self.items.len() {
                    self.index.insert(item.id.clone(), at);
                    self.items.push(item);
                } else {
                    self.items.insert(at, item);
                    self.reindex();
                }
            }
        }
    }

    fn reindex(&mut self) {
        self.index = self
            .items
            .iter()
            .enumerate()
            .map(|(at, i)| (i.id.clone(), at))
            .collect();
    }

    pub fn apply(&mut self, record: &EventRecord) {
        if record.seq <= self.seq {
            return;
        }
        self.seq = record.seq;
        match &record.event {
            Event::ThreadRenamed { title, .. } => {
                self.thread.title.clone_from(title);
                // Sidebar & thread management
                self.thread.sidebar.title_revision += 1;
            }
            Event::ThreadCreated { thread } => self.thread = thread.clone(),
            // Thread transfer (H9): the whole thread as it came.
            Event::ThreadImported { thread, runs, items } => {
                self.thread = thread.clone();
                self.runs.clone_from(runs);
                self.items.clear();
                self.index.clear();
                for item in items {
                    self.upsert(item.clone());
                }
            }
            Event::RunStarted { run } => {
                self.runs.push(run.clone());
                self.thread.status = ThreadStatus::Running;
                self.thread.activity = None;
            }
            Event::RunFinished { run, outcome, .. } => {
                self.thread.activity = None;
                if let Some(stored) = self.runs.iter_mut().find(|r| &r.id == run) {
                    stored.status = outcome.status();
                    stored.ended_at = Some(record.at);
                }
                // Once no run is going: a user's run can wait while the agent's own runs.
                if !self.runs.iter().any(|r| r.status == RunStatus::Running) {
                    self.thread.status = ThreadStatus::after(outcome);
                }
            }
            Event::ItemUpserted { item } => self.upsert(item.clone()),
            Event::ItemTextAppended { item, text, .. } => {
                if let Some(&at) = self.index.get(item) {
                    self.items[at].body.append_text(text);
                }
            }
            Event::ProjectAdded { .. } => {}
            // Sidebar & thread management
            Event::ThreadPlaced { place, .. } => self.thread.sidebar.place(*place, record.at),
            Event::ThreadTitled { title, .. } => {
                self.thread.title.clone_from(title);
                self.thread.sidebar.title_revision += 1;
                self.thread.sidebar.title_source = ftll_protocol::TitleSource::User;
            }
            Event::ThreadUnreadSet { unread, .. } => self.thread.sidebar.unread = *unread,
            Event::ProjectUpdated { .. } | Event::ThreadsReordered { .. } | Event::ThreadDeleted { .. } => {}
            // Approvals
            Event::ThreadStatusChanged { status, activity, .. } => {
                if let Some(line) = activity {
                    if self.thread.status == ThreadStatus::Running {
                        self.thread.activity = Some(line.clone());
                    }
                } else {
                    self.thread.status = *status;
                    self.thread.activity = None;
                }
            }
            Event::ThreadRuntimeModeSet { mode, .. } => self.thread.runtime_mode = *mode,
            Event::DefaultRuntimeModeSet { .. } => {}
            Event::ThreadPermissionsGranted { grants, .. } => {
                self.thread.grants.extend(grants.iter().cloned())
            }
            Event::ThreadPermissionRevoked { grant, .. } => self.thread.grants.retain(|held| held != grant),
            Event::ProjectTrustSet { .. } => {}
            // Git actions
            Event::ThreadPrLinked { pr, .. } | Event::ThreadPrUpdated { pr, .. } => {
                self.thread.pr = Some(pr.clone());
            }
            Event::ThreadPrUnlinked { .. } => self.thread.pr = None,
            // Per-thread login
            Event::ThreadLoginChanged { login, .. } => self.thread.login.clone_from(login),
            // Resume at reset (U6)
            Event::ThreadResumeSet { resume, .. } => self.thread.resume_at = *resume,
            // Issues (N3)
            Event::ThreadIssueSet { issue, .. } => self.thread.issue = issue.clone(),
            // Cleanup (N3)
            Event::ThreadWorktreeParked { branch, .. } => {
                if let Some(w) = &mut self.thread.workspace {
                    w.parked = branch.clone();
                }
            }
            // Commander: its subjects reach the app on streams of their own.
            Event::Machine(_)
            | Event::Placement(_)
            | Event::Config(_)
            | Event::Hub(_)
            | Event::Automation(_)
            | Event::Captain(_)
            // Batches (H10)
            | Event::Swarm(_)
            | Event::Tool(_)
            | Event::Executor(_)
            | Event::Catalog(_)
            // Outbox and the decision queue
            | Event::Queue(_) => {}
            // Composer
            event => composer::apply_thread(self, event),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Store {
    pub connection: Connection,
    /// A staged fleet release or a refusal offer. A new link replaces the old offer.
    pub app_upgrade: Option<String>,
    pub construct_upgrade: Option<String>,
    // Connection lamp (O2)
    /// The live link's route and round trip, while connected.
    pub link: Option<LinkInfo>,
    /// The daemon log everything below came from.
    pub log: Option<LogId>,
    pub shell: Shell,
    pub threads: HashMap<ThreadId, ThreadView>,
    /// Threads the daemon couldn't send, and why, until one is opened again.
    pub unavailable: HashMap<ThreadId, RpcError>,
    /// The latest failed command, for the UI to show until the next one succeeds.
    pub last_error: Option<String>,
    // git
    /// The workspace status of each watched thread, as its subscription last sent it.
    pub git: HashMap<ThreadId, ftll_protocol::GitStatus>,
    // Fleet UI
    /// The commander's fleet as it last sent it; `None` until then, and from a satellite.
    pub fleet: Option<ftll_protocol::machine::Fleet>,
    // Hub core
    /// Every project hub as the commander last sent them; empty from a satellite.
    pub hubs: ftll_protocol::hub::Hubs,
    // Automations
    /// Every automation as the commander last sent them; empty from a satellite.
    pub automations: ftll_protocol::automation::Automations,
    // Outbox and the decision queue
    /// The decision queue as the commander last sent it; `None` until then, and from a satellite.
    pub queue: Option<ftll_protocol::queue::Queue>,
    // Board
    /// The Board page the app watches ([`crate::Outbox::watch_board`]), as the commander last
    /// sent it. Its `view` says which page it is.
    pub board: Option<ftll_protocol::hub::board::BoardPage>,
    // The fleet map (V2)
    /// The last sample of the commander's links, while the map is watched.
    pub flows: Option<ftll_protocol::flows::Flows>,
    // The generative canvas (G1)
    /// The Construct's canvas, folded from its snapshot and patches; `None` until the first.
    pub canvas: Option<ftll_protocol::canvas::Document>,
}

impl Store {
    pub fn apply(&mut self, update: Update) {
        match update {
            Update::Connecting => self.connection = Connection::Connecting,
            Update::Connected { machine, log } => {
                if self.log.as_ref().is_some_and(|known| *known != log) {
                    // Another log (wiped data, another machine): what came from the old one is gone.
                    self.shell = Shell::default();
                    self.threads.clear();
                    self.unavailable.clear();
                    self.git.clear();
                    // Hub core
                    self.hubs = Default::default();
                    // Automations
                    self.automations = Default::default();
                    // Outbox and the decision queue
                    self.queue = None;
                    // Board
                    self.board = None;
                    // The fleet map (V2)
                    self.flows = None;
                }
                self.log = Some(log);
                self.app_upgrade = None;
                self.construct_upgrade = None;
                self.connection = Connection::Connected { machine };
            }
            Update::Disconnected { reason } => {
                self.connection = Connection::Disconnected { reason };
                self.link = None;
                self.flows = None;
            }
            Update::AppUpgrade(version) => {
                self.construct_upgrade = None;
                self.app_upgrade = version;
            }
            Update::ConstructUpgrade(version) => {
                self.app_upgrade = None;
                self.construct_upgrade = Some(version);
            }
            Update::Link(info) => self.link = Some(info),
            Update::Stream { topic, item } => self.apply_stream(topic, item),
            Update::Replied { .. } => self.last_error = None,
            Update::Failed { error, .. } => self.last_error = Some(error.message),
            Update::Unavailable {
                topic: Topic::Thread(thread),
                error,
            } => {
                self.threads.remove(&thread);
                if error.code == ftll_protocol::ErrorCode::NotFound {
                    // The subscription can beat the deletion on the shell stream. Leave its
                    // cursor alone so the next event still applies.
                    self.shell.forget_thread(&thread);
                    self.git.remove(&thread);
                }
                self.unavailable.insert(thread, error);
            }
            Update::Unavailable {
                topic: Topic::Shell,
                error,
            } => self.last_error = Some(error.message),
            // Fleet UI and hub core: only a commander has these, and the app subscribes only there.
            // Automations: only a commander has these too.
            // Files panel: a refused search reaches the panel as its request's failure.
            Update::Unavailable {
                topic:
                    Topic::Fleet
                    | Topic::Hub
                    | Topic::Grep(_)
                    | Topic::Automations
                    | Topic::Queue
                    | Topic::Board
                    | Topic::Flows
                    | Topic::Canvas,
                ..
            } => {}
        }
    }

    fn apply_stream(&mut self, topic: Topic, item: StreamItem) {
        match (topic, item) {
            (Topic::Shell, StreamItem::Shell(snapshot)) => self.shell.reset(snapshot),
            (Topic::Shell, StreamItem::Event(record)) => {
                self.shell.apply(&record);
                // Sidebar & thread management: a thread deleted anywhere leaves no transcript here.
                if let Event::ThreadDeleted { thread } = &record.event {
                    self.threads.remove(thread);
                    self.git.remove(thread);
                }
            }
            (Topic::Thread(id), StreamItem::Thread(snapshot)) => {
                self.unavailable.remove(&id);
                self.threads.insert(id, ThreadView::from_snapshot(snapshot));
            }
            (Topic::Thread(id), StreamItem::Event(record)) => {
                if let Some(view) = self.threads.get_mut(&id) {
                    view.apply(&record);
                }
            }
            // git
            (Topic::Thread(id), StreamItem::Git(status)) => {
                self.git.insert(id, status);
            }
            // Fleet UI
            (Topic::Fleet, StreamItem::Fleet(fleet)) => self.fleet = Some(*fleet),
            // Hub core
            (Topic::Hub, StreamItem::Hub(hubs)) => self.hubs = *hubs,
            // Files panel: searches are the panel's, not the store's.
            (Topic::Grep(_), _) => {}
            // Automations
            (Topic::Automations, StreamItem::Automations(all)) => self.automations = *all,
            // Outbox and the decision queue
            (Topic::Queue, StreamItem::Queue(queue)) => self.queue = Some(*queue),
            // Board
            (Topic::Board, StreamItem::Board(page)) => self.board = Some(*page),
            // The fleet map (V2)
            (Topic::Flows, StreamItem::Flows(flows)) => self.flows = Some(*flows),
            // The generative canvas (G1): the connection passes on only patches that follow, and
            // resyncs otherwise, so the canvas shown stays until the missing patches arrive.
            (Topic::Canvas, StreamItem::Canvas(down)) => match *down {
                ftll_protocol::canvas::Down::Snapshot { document, .. } => self.canvas = Some(*document),
                ftll_protocol::canvas::Down::Patch { patch, .. } => {
                    if let Some(doc) = self.canvas.as_mut()
                        && let Err(refusal) = doc.apply(&patch)
                    {
                        tracing::warn!(
                            ?refusal,
                            "a canvas patch didn't apply; keeping the canvas until it resyncs"
                        );
                    }
                }
            },
            (topic, item) => tracing::warn!(?topic, ?item, "a stream item for the wrong topic"),
        }
    }
}

mod sidebar;

mod composer;
