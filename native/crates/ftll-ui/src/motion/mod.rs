//! Motion (A1): what moves when the machine, not the user, changes something.
//!
//! Rune gives motion a cause: a commit no input in the window caused (data a commander sent, a
//! poll) lands at once, so a reconnect's catch-up or a snapshot never animates. That is right for
//! bulk, but it also froze every change the user should see happen: a thread going from working
//! to waiting, a row arriving, an Inbox item leaving, a Board task changing lanes. [`beat`] names
//! those, one update at a time, and the host asks for motion for them (`Tx::animated`), so they
//! move on the design's springs (docs/DESIGN.md §20) while everything else still lands at once.
//!
//! Headless scenes have no commander, so a scene that shows a beat plays a scripted [`Feed`]:
//! updates at times after the scene opens, applied through the same path the connection uses.
//! The dream (H8) and the batch (H10) are real, fed in their scenes by scripted feeds.

use std::collections::VecDeque;

use ftll_client::{Store, Topic, Update};
use ftll_protocol::{Event, StreamItem};
use rune::Tx;

use crate::app::State;

/// Whether `update` is a change the user should see happen, judged against the `store` it is
/// about to change. Snapshots (a thread opened, a resync) and streamed text are not: they land at
/// once. A whole-value stream (the Inbox, a Board page, the swarms, the fleet) is a beat when
/// it replaces one the app already showed, not when it first arrives.
pub fn beat(store: &Store, update: &Update) -> bool {
    let Update::Stream { topic, item } = update else {
        return false;
    };
    match item {
        StreamItem::Event(record) => event_beat(&record.event),
        StreamItem::Queue(_) => store.queue.is_some(),
        StreamItem::Board(page) => store.board.as_ref().is_some_and(|old| {
            old.view == page.view
                || (old.view.project == page.view.project && old.view.open != page.view.open)
        }),
        StreamItem::Hub(next) => {
            !store.hubs.hubs.is_empty()
                || store
                    .hubs
                    .chief
                    .as_ref()
                    .is_some_and(|old| next.chief.as_ref().is_some_and(|new| old.state != new.state))
        }
        StreamItem::Fleet(_) => store.fleet.is_some(),
        // The fleet map (V2): a sample lands at once; its particles carry the motion.
        StreamItem::Flows(_) => false,
        // The generative canvas (G1): Iris drawing animates; catching up lands at once.
        StreamItem::Canvas(down) => {
            matches!(**down, ftll_protocol::canvas::Down::Patch { replay: false, .. })
                && store.canvas.is_some()
        }
        // A thread's checkout changing (an agent writing a file, a commit): the bar's counts
        // and the changed files move, once the app has shown that thread's status.
        StreamItem::Git(_) => match topic {
            Topic::Thread(id) => store.git.contains_key(id),
            _ => false,
        },
        // The automations, after the first list.
        StreamItem::Automations(_) => !store.automations.automations.is_empty(),
        // A thread's history arriving, the shell's snapshot, search batches.
        _ => false,
    }
}

/// The events a user sees happen: threads arriving, leaving, moving and changing state or name;
/// turns starting and finishing; items arriving in a transcript; a thread's queue and its messages' delivery;
/// what a thread is set to and what its project trusts. Not text deltas, usage, or
/// settings, which change in place or not at all on screen.
fn event_beat(event: &Event) -> bool {
    use Event as E;
    matches!(
        event,
        E::ProjectAdded { .. }
            | E::ThreadCreated { .. }
            | E::ThreadDeleted { .. }
            | E::ThreadPlaced { .. }
            | E::ThreadsReordered { .. }
            | E::ThreadStatusChanged { activity: None, .. }
            | E::ThreadUnreadSet { .. }
            | E::RunStarted { .. }
            | E::RunFinished { .. }
            | E::ItemUpserted { .. }
            | E::ItemsRemoved { .. }
            | E::ItemWithdrawn { .. }
            | E::ThreadSlotWait { .. }
            | E::QueueWaiting { .. }
            | E::QueueAdded { .. }
            | E::QueueRemoved { .. }
            | E::QueueMoved { .. }
            | E::QueueReturned { .. }
            | E::ThreadPrLinked { .. }
            | E::ThreadPrUnlinked { .. }
            // A title the agent gave or a rename from another device; a project renamed or
            // pinned; a pull request's state, an issue linked, Resumes at, a worktree parked.
            | E::ThreadRenamed { .. }
            | E::ThreadTitled { .. }
            | E::ProjectUpdated { .. }
            | E::ThreadPrUpdated { .. }
            | E::ThreadIssueSet { .. }
            | E::ThreadResumeSet { .. }
            | E::ThreadWorktreeParked { .. }
            // The queue's entries changing or failing, threads imported or launched.
            | E::QueueUpdated { .. }
            | E::QueueFailed { .. }
            | E::ThreadImported { .. }
            | E::ThreadLaunched { .. }
            // A message's delivery while its machine is away.
            | E::DeliveryFailed { .. }
            | E::DeliveryRetrying { .. }
            | E::DeliveryDiscarded { .. }
            | E::DeliveryCleared { .. }
            // The agent, model or mode set, a project trusted (its card goes), a permission
            // granted or taken back.
            | E::ThreadConfigured { .. }
            | E::ThreadRuntimeModeSet { .. }
            | E::ProjectTrustSet { .. }
            | E::ThreadPermissionsGranted { .. }
            | E::ThreadPermissionRevoked { .. }
            // Thread groups (N1): a thread joining a group or leaving it.
            | E::ThreadGroupSet { .. }
    )
}

/// File reads complete outside the input transaction. Only a result that
/// actually opens a preview or adds a chip should animate the current draft.
pub(crate) fn device(s: &mut State, event: ftll_client::DeviceEvent, tx: &mut Tx) {
    let dialog = s.organize.dialog();
    let files = s.composer.attachments.len();
    s.on_device(event);
    if (!dialog && s.organize.dialog()) || s.composer.attachments.len() > files {
        tx.animated();
    }
}

/// Applies `update` from the commander, asking for motion when it is a [`beat`] (or an approval
/// arrived, which rises into the dock).
pub fn apply(s: &mut State, update: Update, tx: &mut Tx) {
    // Animate the first drop and the return. A retry only updates the counter.
    let link = match &update {
        Update::Disconnected { .. } => s.offline.connected_at.is_some(),
        Update::Connected { machine, .. } if s.offline.lost_at.is_some() => {
            // Only the same commander shows "Back". One wake folds it away.
            if s.offline.commander.as_deref() == Some(machine.as_str()) {
                tx.wake_after(std::time::Duration::from_millis(
                    crate::connection::BACK_FOR as u64 + 50,
                ));
            }
            true
        }
        // Latency samples update the number without moving the whole header.
        Update::Link(next) => {
            !s.sidebar.hidden()
                && !s.onboarding.open
                && s.store.link.as_ref().is_some_and(|old| old.route != next.route)
        }
        // The first connection finishes pairing, even if it beats the receipt.
        Update::Connected { machine, .. } => s.onboarding.joining(machine),
        _ => false,
    };
    // A shell activity summary changes one line on Home. Keep it out of
    // the transcript's update path and leave the sidebar anchor alone.
    let activity = matches!(
        &update,
        Update::Stream { topic: Topic::Shell, item: StreamItem::Event(record) }
            if matches!(&record.event, Event::ThreadStatusChanged { activity: Some(_), .. })
    ) && tx.window_visible()
        && !s.motion.reduced()
        && crate::home::visible(s);
    let beat = link || beat(&s.store, &update) || ui_beat(s, &update);
    // At the top, hold the list while Rune grows a new row into place.
    // Farther down, let the virtual list anchor the reader's row instead.
    if beat
        && !s.sidebar.hidden()
        && s.sidebar.list.at_top.get()
        && !s.motion.reduced()
        && let Update::Stream { topic, .. } = &update
    {
        use crate::sidebar::{Pane, View};
        match (s.sidebar.view, topic) {
            (View::Inbox, Topic::Queue | Topic::Shell) => tx.keep_on_screen("inbox"),
            (View::Threads, Topic::Hub | Topic::Shell) if s.sidebar.pane == Pane::Threads => {
                tx.keep_on_screen("projects")
            }
            _ => {}
        }
    }
    // Send and move, model comparisons and imports can all leave the draft
    // in place if the user kept typing. Let the reply handler decide first.
    let draft = matches!(update, Update::Replied { .. })
        .then_some((s.composer.generation, s.machines.picker.is_some()));
    // A late catalog only changes the open picker if it adds matching models.
    let mentions = |s: &State| match &s.composer.popover {
        crate::composer::Popover::Files { local, .. } => local.len(),
        _ => 0,
    };
    let catalog = matches!(
        update,
        Update::Replied {
            reply: ftll_protocol::Reply::Models { .. },
            ..
        }
    )
    .then(|| mentions(s));
    if let Update::Connected { machine, .. } = &update
        && show_horizon(s, tx)
        && !matches!(&s.store.connection, ftll_client::Connection::Connected { machine: old } if old == machine)
    {
        s.motion.connected = Some(tx.clock());
        if !s.keys.remembered.hide_connection_activity {
            s.motion.header_until = Some(tx.clock() + 3.6);
        }
        tx.request_poll();
    }
    let before = crossing_candidate(s, &update);
    s.apply(update);
    if let Some((id, old)) = before
        && let Some(thread) = s.store.shell.thread(&id)
        && crate::sidebar::layout::section_of(&s.sidebar, thread).is_some_and(|new| old != new)
    {
        s.motion.lift(id);
    }
    // Approvals: a card that came in waiting rises in.
    let arrival = s.approvals.take_arrival();
    let advanced = draft.is_some_and(|(generation, picking)| {
        generation != s.composer.generation || (!picking && s.machines.picker.is_some())
    });
    if beat || activity || arrival || advanced || catalog.is_some_and(|before| mentions(s) > before) {
        tx.animated();
    }
}

/// A beat in what the app keeps beside the store. The visible Artifacts tab receives its
/// list or the selected document. In Settings a new backup rises into the existing list
/// and "Backing up" gives the button back. The first backup listing lands at once.
///
/// New project and Publish (N1): GitHub's answer to the open sheet.
///
/// Issues (N3) as Pull requests: an act or a thread start answered, and the page and list read
/// again after an act.
///
/// Pull requests (N3): an act answered, done or refused ("Approving" gives way to "Approved",
/// the buttons come back), and the page and list read again after it (the review lands in the
/// conversation, a merged pull request leaves the open list). A visible list also fades in
/// when its loading message gives way to rows, an empty result or an error.
pub(crate) fn ui_beat(s: &State, update: &Update) -> bool {
    use ftll_protocol::Reply;
    use ftll_protocol::issues::Reply as Issues;
    use ftll_protocol::pulls::Reply as Pulls;
    let p = &s.pulls;
    let (request, reply) = match update {
        Update::Replied { request, reply } => (request, Some(reply)),
        Update::Failed { request, .. } => (request, None),
        Update::Unavailable {
            topic: Topic::Thread(id),
            ..
        } => return s.selected.as_ref() == Some(id),
        _ => return false,
    };
    if matches!(reply, Some(Reply::Suggestion { text: Some(_) })) && s.expects_suggestion(request) {
        return true;
    }
    let search = &s.sidebar.search;
    if s.sidebar.view == crate::sidebar::View::Search
        && !s.sidebar.hidden()
        && search.pending.as_ref() == Some(request)
        && search.query.text.trim() == search.sent
        && match reply {
            None => true,
            Some(Reply::SearchResults { query, .. }) => *query == search.sent,
            _ => false,
        }
    {
        return true;
    }
    // The tour covers Ready even if a sign-in is still refreshing its list.
    let visible_reply = if s.onboarding.open {
        s.shows_setup_answer(request)
    } else {
        s.shows_account_listing(request)
            || (s.settings.accounts.list.is_some() && s.settings.accounts.loading.as_ref() == Some(request))
    };
    if visible_reply
        || (matches!(reply, Some(Reply::UsageLimits { limits: Some(_) })) && s.expects_limits(request))
        || s.artifact_beat(request, reply.is_some())
        || s.shows_root_listing(request)
        || s.composer.popover.expects_results(request)
    {
        return true;
    }
    // A project can still owe both lists a reply after switching tabs.
    if p.open.is_some()
        && match p.kind {
            crate::pulls::Kind::Pulls => {
                !p.views.open && !p.views.sorting && p.listing.as_ref() == Some(request)
            }
            crate::pulls::Kind::Issues => p.issues.listing.as_ref() == Some(request),
        }
    {
        return true;
    }
    if p.acting.as_ref().is_some_and(|(id, ..)| id == request)
        || (p.tab == crate::pulls::Tab::Guide && p.guide.writing.as_ref() == Some(request))
    {
        return true;
    }
    // New project and Publish (N1): the answer the open sheet waits on (whose account, published,
    // created, or why not) changes the sheet in place or closes it.
    if create_waits_on(s, request) {
        return true;
    }
    // Only the current create opens a thread. A prompt link fills its draft on that
    // same reply, even if the shell announced the new row a frame earlier.
    if matches!(reply, None | Some(Reply::Thread { .. })) && s.opens_on(request) {
        return true;
    }
    // An act the user waits on elsewhere: git actions (a commit message written, a commit or push
    // done, a link, a pull request found, a thread made), scripts (a run, a clone started, a
    // restore), a swarm or a batch made, a sheet's save, the app's update, onboarding's steps,
    // the Machines screen's acts, a setting saved, a sign-in, a drive file saved, an automation,
    // an approval answered, the swarm's memory changed or saved, a dream started, reverted or
    // configured, a fresh session started from the details.
    if s.git.actions.waits_on(request)
        || s.scripts.waits_on(request)
        || s.app_update.waits_on(request)
        || s.onboarding.waits_on(request)
        || s.machines.waits_on(request)
        || s.organize.relocate.request() == Some(request)
        || s.settings.waits_on(request)
        || s.shows_check(request)
        || s.settings.providers.waits_on(request)
        || s.shows_drive_answer(request)
        || s.hub.automations.asked.contains_key(request)
        || s.approvals.waits_on(request)
        // Secrets: the page read again (Check again), a value set or a secret removed.
        || (s.settings.secrets.overview.is_some() && s.settings.secrets.waits_on(request))
        || s.feedback_waits_on(request)
        || s.settings.updates.waits_on(request)
        || s.settings.backups.waits_on(request)
        || s.boat.waits_on(request)
        // Builds (F2): a page of the log the user opened, so the builds under it make room
        // on a spring rather than jumping.
        || s.fleet.reading.as_ref().is_some_and(|(r, _)| r == request)
        || s.hub.memory.waits_on(request)
        || s.hub.dreams.waits_on(request)
        || s.details.starting.as_ref().is_some_and(|(r, _)| r == request)
        || saves_on(s, request)
    {
        return true;
    }
    // Issues (N3): an act or a thread start answered.
    let issues = &s.pulls.issues;
    if issues.acting.as_ref().is_some_and(|(id, ..)| id == request)
        || issues.starting.as_ref().is_some_and(|(id, ..)| id == request)
    {
        return true;
    }
    let Some(reply) = reply else {
        return false;
    };
    match reply {
        Reply::Swarm(ftll_protocol::swarm::Reply::Report { batch, .. }) => {
            let ui = &s.hub.batches;
            ui.open.as_ref() == Some(batch)
                && ui
                    .asked
                    .as_ref()
                    .is_some_and(|(id, wanted)| id == request && wanted == batch)
        }
        Reply::Pulls(Pulls::View { view }) => {
            p.viewing.as_ref() == Some(request)
                && p.page
                    .as_ref()
                    .is_some_and(|page| page.row.number == view.row.number)
        }
        Reply::Issues(Issues::View { view }) => {
            issues.viewing.as_ref() == Some(request)
                && issues
                    .page
                    .as_ref()
                    .is_some_and(|page| page.row.number == view.row.number)
        }
        // Export, import, backup (P3)
        Reply::Backup(_) => s.settings.backups.status.is_some(),
        _ => false,
    }
}

/// Whether a sheet or editor waits on `request` to be saved or made: a named swarm or a batch
/// started (H7, H10), an account added or signed in, a tool's settings, an automation.
fn saves_on(s: &State, request: &ftll_protocol::RequestId) -> bool {
    let is = |r: Option<&ftll_protocol::RequestId>| r == Some(request);
    is(s.hub
        .captains
        .create
        .as_ref()
        .and_then(|c| c.sent.as_ref())
        .map(|(r, _)| r))
        || is(s
            .hub
            .batches
            .start
            .as_ref()
            .and_then(|b| b.sent.as_ref())
            .map(|(r, _)| r))
        || is(s.settings.accounts.saving.as_ref())
        || is(s.settings.tools.form.as_ref().and_then(|f| f.saving.as_ref()))
        || is(s.hub.automations.editor.as_ref().and_then(|e| e.saving.as_ref()))
}

/// Whether New project or Publish waits on `request`.
fn create_waits_on(s: &State, request: &ftll_protocol::RequestId) -> bool {
    let new = s.create.new.as_ref().and_then(|d| d.sending.as_ref());
    let publish = s.create.publish.as_ref();
    new == Some(request)
        || publish.and_then(|d| d.sending.as_ref()) == Some(request)
        || publish.is_some_and(|d| d.owners == crate::create::Owners::Asking(Some(request.clone())))
}

/// Only the thread named by a shell event can change section. Leave the rest of the list
/// alone, especially on the much more frequent transcript and git updates.
fn crossing_candidate(
    s: &State,
    update: &Update,
) -> Option<(ftll_protocol::ThreadId, crate::sidebar::layout::RowSection)> {
    if s.motion.reduced() {
        return None;
    }
    let Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Event(record),
    } = update
    else {
        return None;
    };
    let id = match &record.event {
        Event::ThreadGroupSet { thread, .. } => thread,
        Event::ThreadPlaced { thread, .. }
        | Event::ThreadStatusChanged {
            thread,
            activity: None,
            ..
        } if s.sidebar.working => thread,
        Event::RunStarted { run } if s.sidebar.working => &run.thread,
        _ => return None,
    };
    let section = crate::sidebar::layout::section_of(&s.sidebar, s.store.shell.thread(id)?)?;
    Some((id.clone(), section))
}

/// Keep the backing opaque for the full trip, then let the neighbouring lines fade back in.
const CROSSING: f64 = crate::theme::motion::SNAP.duration as f64;

/// What the app keeps for motion: a scene's scripted feed, and the sidebar rows crossing
/// other rows, until when (set on the first poll after they start).
#[derive(Default)]
pub struct Motion {
    feed: Option<Feed>,
    connected: Option<f64>,
    pub(crate) header_until: Option<f64>,
    pub(crate) routes: Routes,
    pub(crate) horizon: usize,
    crossing: std::collections::HashMap<ftll_protocol::ThreadId, Option<f64>>,
    // Rune supplies the system preference to the view, after the frame's poll.
    reduced: std::cell::Cell<bool>,
    pub(crate) waker: Option<rune::Waker>,
}

pub(crate) struct Routes {
    pub header: ftll_design::theme::connection::Mercury,
    pub map: ftll_design::theme::connection::Mercury,
}

impl Default for Routes {
    fn default() -> Self {
        use ftll_design::theme::connection::Link;
        Self {
            header: Link::Header.load(),
            map: Link::Map.load(),
        }
    }
}

/// One step of a scripted feed.
pub enum Step {
    /// An update as the commander would send it.
    Update(Box<Update>),
    /// A file has finished loading on this device.
    Device(Box<ftll_client::DeviceEvent>),
    /// A change the user would make (a click, a key) at this time: it animates as input does.
    Act(fn(&mut State)),
    /// The commander's answer to what the app asked, made when it is due from the request the
    /// app is waiting on; `None` when it isn't waiting.
    Answer(fn(&State) -> Option<Update>),
}

impl Step {
    pub fn update(update: Update) -> Step {
        Step::Update(Box::new(update))
    }
}

/// Steps at seconds after the scene's first frame.
#[derive(Default)]
pub struct Feed {
    start: Option<f64>,
    steps: VecDeque<(f64, Step)>,
}

impl Feed {
    pub fn new(mut steps: Vec<(f64, Step)>) -> Feed {
        steps.sort_by(|a, b| a.0.total_cmp(&b.0));
        Feed {
            start: None,
            steps: steps.into(),
        }
    }
}

impl Motion {
    pub(crate) fn reduced(&self) -> bool {
        self.reduced.get()
    }

    /// The last reduced frame has no pending tick. Ask for one poll to restart
    /// the clock if work is live when the user opts back in.
    pub(crate) fn set_reduced(&self, reduced: bool) {
        if self.reduced.replace(reduced)
            && !reduced
            && let Some(wake) = &self.waker
        {
            wake();
        }
    }

    /// Plays `feed` from the next frame.
    pub fn play(&mut self, feed: Feed) {
        self.feed = Some(feed);
    }

    /// Shell sequence changes cover new crossings. The sidebar memo also needs to know
    /// when a row lands, which happens on the clock without a shell event.
    pub(crate) fn crossing_count(&self) -> usize {
        self.crossing.len()
    }

    /// Start or retarget a trip within a section or across sections.
    pub(crate) fn lift(&mut self, id: ftll_protocol::ThreadId) {
        if !self.reduced() {
            self.crossing.insert(id, None);
        }
    }

    /// A crossing row paints above its neighbours until it lands.
    pub fn crossing(&self, thread: &ftll_protocol::ThreadId) -> bool {
        self.crossing.contains_key(thread)
    }

    /// Whether anything scripted is still to come.
    pub fn scripted(&self) -> bool {
        self.feed.as_ref().is_some_and(|f| !f.steps.is_empty())
    }
}

fn show_horizon(s: &State, tx: &Tx) -> bool {
    !s.motion.reduced()
        && tx.window_visible()
        && !s.onboarding.open
        && !s.sidebar.hidden()
        && s.appearance.look.frame == ftll_design::window::Frame::L
        && s.appearance.look.backdrop != Some(ftll_design::theme::backdrop::Backdrop::Lookout)
        && s.appearance.texture != crate::theme::Texture::Off
}

fn poll_horizon(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    use ftll_design::theme::{brand::HORIZON, motion::LIVE_FPS};
    let Some(start) = s.motion.connected else {
        return false;
    };
    let tick = ((now - start) * LIVE_FPS + 1e-9) as usize;
    let next = if show_horizon(s, tx)
        && matches!(s.store.connection, ftll_client::Connection::Connected { .. })
        && let Some(&offset) = HORIZON.get(tick)
    {
        tx.wake_at(start + (tick + 1) as f64 / LIVE_FPS);
        offset
    } else {
        s.motion.connected = None;
        0
    };
    std::mem::replace(&mut s.motion.horizon, next) != next
}

/// The app's poll, for motion: due steps of a scene's feed. Asks for a wake at the next step, and
/// none once the script has run out, so the window rests.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let mut changed = poll_horizon(s, now, tx);
    // One sweep on connection. A persistent sidebar must not keep an idle
    // app awake, and restoring an occluded window never replays the sweep.
    const HEADER: rune::WakeKey = rune::WakeKey::new(u64::from_be_bytes(*b"link-end"));
    if let Some(end) = s.motion.header_until {
        if now < end
            && !s.keys.remembered.hide_connection_activity
            && show_horizon(s, tx)
            && matches!(s.store.connection, ftll_client::Connection::Connected { .. })
        {
            tx.wake_at_key(HEADER, end);
        } else {
            tx.cancel_wake(HEADER);
            s.motion.header_until = None;
            changed = true;
        }
    }
    if s.motion.routes.header.image().is_some() {
        changed |= s.motion.routes.header.poll(s.motion.header_until.is_some(), tx);
    }
    let map = crate::fleet::map::shown(s);
    changed |= s.motion.routes.map.poll(map, tx);
    // The one wake scheduled on reconnect must also invalidate an otherwise idle window.
    if s.offline
        .back_at
        .is_some_and(|back| s.sidebar.now() - back >= crate::connection::BACK_FOR)
    {
        s.offline.back_at = None;
        tx.animated();
        changed = true;
    }
    // Fade the backing once the moving rows have landed.
    if s.motion.reduced() {
        s.motion.crossing.clear();
    } else if !s.motion.crossing.is_empty() {
        for until in s.motion.crossing.values_mut() {
            until.get_or_insert(now + CROSSING);
        }
        let before = s.motion.crossing.len();
        s.motion
            .crossing
            .retain(|_, until| until.is_some_and(|t| t > now));
        if s.motion.crossing.len() != before {
            changed = true;
            tx.animated();
        }
        if let Some(next) = s.motion.crossing.values().flatten().copied().reduce(f64::min) {
            tx.wake_at(next);
        }
    }
    let Some(feed) = s.motion.feed.as_mut() else {
        return changed;
    };
    let start = *feed.start.get_or_insert(now);
    let mut due = Vec::new();
    while feed.steps.front().is_some_and(|(at, _)| start + at <= now + 1e-9) {
        if let Some((_, step)) = feed.steps.pop_front() {
            due.push(step);
        }
    }
    if let Some((at, _)) = feed.steps.front() {
        tx.wake_at(start + at);
    } else {
        s.motion.feed = None;
    }
    for step in due {
        changed = true;
        match step {
            Step::Update(update) => apply(s, *update, tx),
            Step::Device(event) => device(s, *event, tx),
            Step::Act(act) => {
                act(s);
                tx.animated();
            }
            Step::Answer(answer) => {
                if let Some(update) = answer(s) {
                    apply(s, update, tx);
                }
            }
        }
    }
    changed
}

/// A topic's event, as a scene's feed sends it.
pub fn event(topic: Topic, seq: u64, event: Event) -> Update {
    Update::Stream {
        topic,
        item: StreamItem::Event(ftll_protocol::EventRecord {
            seq: ftll_protocol::Seq(seq),
            at: crate::scenes::SCENE_EPOCH,
            event,
        }),
    }
}
