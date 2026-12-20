//! The commander's state and every change to it, synchronous and in SQLite: its own log with the
//! machine registry, a mirror per satellite log, and the thread directory (which mirror holds
//! which thread). The server ([`crate::server`]) runs it behind one lock on the blocking pool;
//! the mirror simulation drives it directly.
//!
//! The commander's log is the shell stream clients follow. It holds the registry's events and a
//! copy of every satellite shell event (`Event::in_shell`), re-emitted with a commander
//! [`Seq`] so the sidebar is one ordered stream across machines. Those copies are relayed: they
//! change no projection here, because the mirrors already hold that state. A shell snapshot is
//! the union of the mirrors' projects and threads at the commander's last seq, which they match
//! because a batch is mirrored and relayed under the same lock, and [`Core::open`] relays what a
//! crash between the two commits left behind before anything is served.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use ftll_protocol::machine::{self, Load, Machine, Registration};
use ftll_protocol::{Event, EventRecord, LogId, MachineId, Millis, Seq, ShellSnapshot, Thread, ThreadId};
use ftll_store::{Append, RawThread};
use rusqlite::{OptionalExtension, params};
use tokio::sync::broadcast;

use crate::mirror::{Index, LIVE_BUFFER, Mirror};
use crate::registry::Registry;
use crate::schema::COMMANDER;
use crate::{Error, Result};

/// The commander's database, under its data folder.
pub const DATABASE: &str = "commander.sqlite";
/// Mirrors, one file per satellite log, under the data folder.
pub const MIRRORS: &str = "mirrors";

/// How a shell subscription starts.
pub enum ShellStart {
    /// The events after the subscriber's cursor.
    Events(Vec<EventRecord>),
    Snapshot(ShellSnapshot),
}

/// How a thread subscription starts.
pub enum ThreadStart {
    /// The thread's events after the subscriber's cursor.
    Events(Vec<EventRecord>),
    /// Rows to fold into a snapshot once the lock is released.
    Raw(Box<RawThread>),
}

/// A thread subscription's start: the mirror it follows, its live feed (subscribed before the
/// read, so nothing falls between), the first items and the cursor they leave it at.
pub struct ThreadFeed {
    pub log: LogId,
    /// The machine whose log that is.
    pub machine: Option<MachineId>,
    pub live: broadcast::Receiver<EventRecord>,
    pub start: ThreadStart,
    pub cursor: Seq,
}

/// What one ingested batch changed.
#[derive(Debug, Default)]
pub struct Ingested {
    /// New to the mirror, with the satellite's seqs.
    pub mirrored: Vec<EventRecord>,
    /// Re-emitted into the commander's log, with its seqs.
    pub relayed: Vec<EventRecord>,
}

pub struct Core {
    // FTLL Vault (K3). Open lazily on the blocking pool, never per simulated machine.
    pub(crate) vault: std::sync::OnceLock<Result<ftll_secrets::vault::VaultStore, String>>,
    dir: PathBuf,
    store: ftll_store::Store,
    pub(crate) registry: Registry,
    pub(crate) mirrors: BTreeMap<LogId, Mirror>,
    pub(crate) directory: HashMap<ThreadId, LogId>,
    // Thread transfer (H9)
    /// Threads that moved or are moving, with the log that holds them: the source's until the
    /// switch, the destination's after. A thread held here is in the directory, the sidebar and
    /// the shell stream only from that log, whatever copies other logs have meanwhile.
    pub(crate) pins: HashMap<ThreadId, LogId>,
    /// Placement: the machine new things go to by default (`ftll up`'s own satellite).
    pub(crate) home: Option<MachineId>,
    /// Every event the commander's log commits, for shell subscribers.
    shell_live: broadcast::Sender<EventRecord>,
    /// Links: the newest link generation of each online machine, and the one feeding each
    /// mirror. Only those may write: an older link of the same machine still draining what it had
    /// received would leave a gap behind the newer link's feed.
    links: HashMap<MachineId, Generation>,
    feeds: HashMap<LogId, Generation>,
    next_generation: u64,
    // Hub core
    /// Bumped when a mirrored event may change a hub.
    hub: crate::hub::Signal,
    /// The time ingests stamp what they feed the hubs, when a simulation sets it.
    clock: Option<Millis>,
    // Automations
    /// Bumped when an automation or a fire may look different.
    scheduler: crate::hub::Signal,
    // Outbox and the decision queue
    /// The threads waiting on the user, folded from each mirrored batch.
    pub(crate) waiting: crate::queue::Waiting,
    /// Bumped when the decision queue may look different.
    queue: crate::hub::Signal,
    // Board
    /// Bumped when a Board may look different.
    board: crate::hub::Signal,
    // The generative canvas (G1)
    /// The canvases in memory and their subscribers' signal.
    pub(crate) canvas: crate::canvas::Canvases,
}

/// One satellite link's turn, from its registration to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Generation(pub u64);

/// A registered link: its generation, and where its replication feed resumes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Registered {
    pub generation: Generation,
    pub cursor: Seq,
    /// Recovery: when the mirror's event at `cursor` was written, for the satellite to check
    /// its log still holds that event.
    pub at: Option<Millis>,
    /// Recovery: the machine's history went backwards and it isn't re-mirrored yet: nothing is
    /// followed.
    pub diverged: bool,
}

impl Core {
    /// Opens the commander's data in `dir`, creating it if needed, and finishes what a crash left:
    /// shell events mirrored but not yet relayed are relayed, and machines the log still shows
    /// online go offline, since no link survives a restart.
    pub fn open(dir: &Path) -> Result<Self> {
        crate::private_dir(dir)?;
        std::fs::create_dir_all(dir.join(MIRRORS))?;
        let store = ftll_store::Store::open(
            &dir.join(DATABASE),
            &[
                &COMMANDER,
                // SQLite reparses the schema on each ADD COLUMN. Run these independent
                // migrations while a new database still has few tables.
                &crate::feedback::ISSUES,
                &crate::chief::CHIEF,
                &crate::repos::edits::SUBJECT,
                &crate::repos::create::SUBJECT,
                &crate::auth::TRUST,
                &crate::tools::TOOLS,
                &crate::loadout::CONFIG,
                &crate::executor::EXECUTOR,
                &crate::catalog::CATALOG,
                // Hub core
                &crate::hub::HUB,
                // Onboarding
                &crate::setup::SETUP,
                // Settings and providers
                &crate::settings::SETTINGS,
                // Automations
                &crate::scheduler::SCHEDULER,
                // Memory (H2)
                &crate::hub::memory::MEMORY,
                // Artifacts (H5)
                &crate::hub::artifact::ARTIFACT,
                // Outbox and the decision queue
                &crate::queue::QUEUE,
                &crate::slack::SLACK,
                // BYOK (K1)
                &crate::credentials::CREDENTIALS,
                // Board
                &crate::hub::board::BOARD,
                // Dreaming (H8)
                &crate::hub::dream::DREAM,
                // Named swarms (H7)
                &crate::captain::CAPTAIN,
                // Thread transfer (H9)
                &crate::transfer::TRANSFER,
                // S5: collecting renders
                &crate::visual::VISUAL,
                // Batches (H10)
                &crate::swarm::SWARM,
                // Builds (F2)
                &crate::build::BUILD,
                // Build hosts and device mirrors (F1)
                &crate::devices::DEVICES,
                // Boat machines (V1)
                &crate::provision::SUBJECT,
                // Portable secrets (K2)
                &crate::secrets::SECRETS,
                // Autopilot (AP1)
                &crate::autopilot::SUBJECT,
                // The generative canvas (G1)
                &crate::canvas::CANVAS,
            ],
        )?;
        let registry = Registry::load(store.conn())?;
        let pins = crate::transfer::pins(store.conn())?;
        let mut mirrors = BTreeMap::new();
        let mut directory = HashMap::new();
        let mut waiting = crate::queue::Waiting::default();
        let mut recovered = Vec::new();
        {
            let mut statement = store
                .conn()
                .prepare("SELECT log, machine, relayed, floor, resume FROM mirrors ORDER BY log")?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                let log = LogId(row.get(0)?);
                let machine = MachineId(row.get(1)?);
                let relayed = Seq(row.get(2)?);
                let floor = Seq(row.get(3)?);
                let cached = row
                    .get::<_, Option<String>>(4)?
                    .and_then(|json| serde_json::from_str::<Index>(&json).ok())
                    .filter(|index| index.schema == ftll_store::LOG.steps.len());
                let dir = dir.join(MIRRORS);
                let (mirror, index) = match cached {
                    Some(index) => {
                        let mirror = Mirror::resume(&dir, &log, machine, relayed, floor, &index)?;
                        (mirror, index)
                    }
                    None => {
                        // A live link, a backup or an older database: inspect the mirror
                        // itself and finish any outstanding relay before caching it.
                        let mirror = Mirror::open(&dir, &log, machine, relayed, floor)?;
                        let index = mirror.index()?;
                        recovered.push((log.clone(), serde_json::to_string(&index)?));
                        (mirror, index)
                    }
                };
                for (thread, pending) in index.threads {
                    // An imported copy can exist on both sides of a move.
                    if pins.get(&thread).is_none_or(|holder| holder == &log) {
                        if pending {
                            waiting.insert(thread.clone(), log.clone());
                        }
                        directory.insert(thread, log.clone());
                    }
                }
                mirrors.insert(log, mirror);
            }
        }
        let mut core = Self {
            vault: Default::default(),
            dir: dir.to_owned(),
            store,
            registry,
            mirrors,
            directory,
            pins,
            shell_live: broadcast::channel(LIVE_BUFFER).0,
            links: HashMap::new(),
            feeds: HashMap::new(),
            next_generation: 1,
            home: None,
            hub: crate::hub::Signal::default(),
            clock: None,
            // Automations
            scheduler: crate::hub::Signal::default(),
            waiting,
            queue: crate::hub::Signal::default(),
            // Board
            board: crate::hub::Signal::default(),
            canvas: crate::canvas::Canvases::default(),
        };
        core.recover()?;
        if !recovered.is_empty() {
            let tx = core.conn().unchecked_transaction()?;
            for (log, index) in recovered {
                tx.execute(
                    "UPDATE mirrors SET resume = ?2 WHERE log = ?1",
                    params![log.as_str(), index],
                )?;
            }
            tx.commit()?;
        }
        // Memory (H2): the disk back to the committed revisions.
        if let Err(error) = crate::hub::memory::reconcile(&core) {
            tracing::warn!(%error, "could not check the memory files against their revisions");
        }
        // Named swarms (H7): the Drives' disk copies back to their revisions.
        if let Err(error) = crate::captain::reconcile(&core) {
            tracing::warn!(%error, "could not check the Drive files against their revisions");
        }
        Ok(core)
    }

    fn recover(&mut self) -> Result<()> {
        let behind: Vec<LogId> = self
            .mirrors
            .iter()
            .filter(|(_, mirror)| mirror.relayed < mirror.last && mirror.unrelayed)
            .map(|(log, _)| log.clone())
            .collect();
        for log in behind {
            let mirror = &self.mirrors[&log];
            let (from, through) = (mirror.relayed, mirror.last);
            let shell = mirror.store()?.events_after(from, None)?;
            tracing::info!(%log, from = from.0, through = through.0, "relaying shell events a restart left behind");
            self.relay(&log, shell, through)?;
        }
        let online: Vec<(MachineId, Millis)> = self
            .registry
            .online()
            .map(|machine| (machine.id.clone(), machine.last_seen))
            .collect();
        if !online.is_empty() {
            let events = online
                .into_iter()
                .map(|(machine, last_seen)| machine::Event::Offline { machine, last_seen })
                .collect();
            self.write_machine(events, ftll_store::now(), |_| Ok(()))?;
        }
        // Hub core: what a crash left unfed, the wake loop's first plan feeds.
        Ok(())
    }

    pub fn log(&self) -> &LogId {
        self.store.log()
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    // Hub core
    /// Bumped whenever a hub may look different.
    pub fn hub_signal(&self) -> &crate::hub::Signal {
        &self.hub
    }

    // Automations
    /// Bumped whenever an automation or a fire may look different.
    pub fn scheduler_signal(&self) -> &crate::hub::Signal {
        &self.scheduler
    }

    // Outbox and the decision queue
    /// Bumped whenever the decision queue may look different.
    pub fn queue_signal(&self) -> &crate::hub::Signal {
        &self.queue
    }

    // Board
    /// Bumped whenever a Board may look different.
    pub fn board_signal(&self) -> &crate::hub::Signal {
        &self.board
    }

    /// Now, as ingests stamp it: the system's clock, or a simulation's.
    pub fn now(&self) -> Millis {
        self.clock.unwrap_or_else(ftll_store::now)
    }

    /// Makes [`Core::now`] say `at` (`None`: the system's clock again). For simulations.
    #[doc(hidden)]
    pub fn set_clock(&mut self, at: Option<Millis>) {
        self.clock = at;
    }

    /// The commander's database, for its subjects' reads and row writes.
    pub(crate) fn conn(&self) -> &rusqlite::Connection {
        self.store.conn()
    }

    /// Appends commander `events` and whatever `more` writes, in one transaction, and publishes
    /// them to shell subscribers.
    pub(crate) fn write(
        &mut self,
        events: Vec<Event>,
        more: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<()>,
    ) -> Result<Vec<EventRecord>> {
        let mut append = self.store.begin()?;
        for event in events {
            append.event(event)?;
        }
        more(append.tx())?;
        let records = append.commit()?;
        self.publish(&records);
        Ok(records)
    }

    // Thread transfer (H9)
    /// As [`Core::write`], with `relayed`: events of a machine's that clients see on the shell
    /// stream, re-emitted without projecting here (the mirrors hold their state).
    pub(crate) fn write_relaying(
        &mut self,
        events: Vec<Event>,
        relayed: Vec<Event>,
        more: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<()>,
    ) -> Result<Vec<EventRecord>> {
        let at = self.now();
        let mut append = self.store.begin()?;
        for event in events {
            append.event(event)?;
        }
        for event in relayed {
            append.relay(event, at)?;
        }
        more(append.tx())?;
        let records = append.commit()?;
        self.publish(&records);
        Ok(records)
    }

    /// Appends registry `events` and whatever `more` writes, in one transaction, and publishes
    /// them to shell subscribers. The registry changes only if it commits.
    fn write_machine(
        &mut self,
        events: Vec<machine::Event>,
        at: Millis,
        more: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<()>,
    ) -> Result<Vec<EventRecord>> {
        let mut registry = self.registry.clone();
        let mut append = self.store.begin()?;
        for event in events {
            registry.apply(append.tx(), &event, at)?;
            append.event(Event::Machine(event))?;
        }
        more(append.tx())?;
        let records = append.commit()?;
        self.registry = registry;
        self.publish(&records);
        Ok(records)
    }

    fn publish(&self, records: &[EventRecord]) {
        crate::mirror::publish(&self.shell_live, records);
    }

    /// A satellite's link is up and it said who it is. Records it in the registry, starts a
    /// mirror for a log not seen before, and makes this link the machine's newest and its log's
    /// feed. Returns the link's generation and where its replication feed resumes.
    pub fn register(&mut self, registration: Registration, name: String, now: Millis) -> Result<Registered> {
        let machine = registration.machine.clone();
        let log = registration.log.clone();
        let event = self.registry.register(registration, name, now);
        let opened = match self.mirrors.get(&log) {
            Some(mirror) => {
                mirror.store()?;
                None
            }
            None => {
                // A mirror started over keeps its row, with where the old one ended.
                let (relayed, floor): (i64, i64) = self
                    .store
                    .conn()
                    .query_row(
                        "SELECT relayed, floor FROM mirrors WHERE log = ?1",
                        params![log.as_str()],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?
                    .unwrap_or_default();
                let seq = |n: i64| Seq(u64::try_from(n).unwrap_or_default());
                Some(Mirror::open(
                    &self.dir.join(MIRRORS),
                    &log,
                    machine.clone(),
                    seq(relayed),
                    seq(floor),
                )?)
            }
        };
        let (row_log, row_machine) = (log.clone(), machine.clone());
        self.write_machine(vec![event], now, move |tx| {
            // A new mirror, or a log that changed hands (the machine was renamed).
            tx.execute(
                "INSERT INTO mirrors (log, machine) VALUES (?1, ?2)
                 ON CONFLICT (log) DO UPDATE SET machine = excluded.machine, resume = NULL",
                params![row_log.as_str(), row_machine.as_str()],
            )?;
            Ok(())
        })?;
        if let Some(mirror) = opened {
            // Outbox and the decision queue: a mirror started over holds no one waiting yet.
            self.waiting.index(&log, mirror.store()?)?;
            self.mirrors.insert(log.clone(), mirror);
        }
        let mirror = self.mirrors.get_mut(&log).expect("registered above");
        mirror.machine = machine.clone();
        let cursor = mirror.last;
        let at = match cursor.0.checked_sub(1) {
            Some(before) => mirror
                .store()?
                .log_after(Seq(before), 1)?
                .into_iter()
                .next()
                .filter(|record| record.seq == cursor)
                .map(|record| record.at),
            None => None,
        };
        let diverged = self
            .registry
            .get(&machine)
            .is_some_and(|known| known.log == log && known.diverged.is_some());
        let generation = Generation(self.next_generation);
        self.next_generation += 1;
        self.links.insert(machine, generation);
        if !diverged {
            self.feeds.insert(log, generation);
        }
        // Batches (H10): a machine back may take queued items.
        self.hub.bump();
        Ok(Registered {
            generation,
            cursor,
            at,
            diverged,
        })
    }

    /// Recovery: `machine`'s satellite refused its mirror's cursor, on link `generation`: its log
    /// went backwards. The mirror stops following it, as the machine's registry entry says, until
    /// the user has it re-mirrored ([`Core::remirror`]). Nothing if a newer link took over.
    pub fn diverge(
        &mut self,
        machine: &MachineId,
        log: &LogId,
        generation: Generation,
        reason: String,
        now: Millis,
    ) -> Result<()> {
        if !self.is_current(machine, generation) {
            return Ok(());
        }
        if self.feeds.get(log) == Some(&generation) {
            self.feeds.remove(log);
        }
        let mirrored = self.mirrors.get(log).map_or(Seq(0), |mirror| mirror.last);
        let event = machine::Event::Diverged {
            machine: machine.clone(),
            diverged: machine::Diverged { mirrored, reason },
        };
        self.write_machine(vec![event], now, |_| Ok(()))?;
        Ok(())
    }

    /// Recovery: starts `machine`'s mirror over, with the user's consent, after its history went
    /// backwards. The old mirror file is set aside (kept, with the history only it holds), its
    /// threads leave the directory until the new feed brings them back, and cursors from it get
    /// a snapshot from the new one. False if the machine isn't diverged. The caller ends the
    /// machine's link, so it registers again and its feed starts from the log's beginning.
    pub fn remirror(&mut self, machine: &MachineId, now: Millis) -> Result<bool> {
        let Some(log) = self
            .registry
            .get(machine)
            .filter(|known| known.diverged.is_some())
            .map(|known| known.log.clone())
        else {
            return Ok(false);
        };
        let (floor, threads) = match self.mirrors.get(&log) {
            Some(mirror) => (mirror.last.max(mirror.floor), mirror.store()?.threads()?),
            None => (Seq(0), Vec::new()),
        };
        // One transaction: the registry entry, the floor, and the old mirror's threads leaving
        // the sidebar (the new feed relays back each the machine still has). The file is set
        // aside only once that commits; a crash in between leaves the old file to be refused and
        // flagged again.
        let event = machine::Event::Remirrored {
            machine: machine.clone(),
        };
        let mut registry = self.registry.clone();
        let mut append = self.store.begin()?;
        registry.apply(append.tx(), &event, now)?;
        append.event(Event::Machine(event))?;
        for thread in threads {
            append.relay(Event::ThreadDeleted { thread: thread.id }, now)?;
        }
        append.tx().execute(
            "UPDATE mirrors SET relayed = 0, floor = ?2, resume = NULL WHERE log = ?1",
            params![log.as_str(), i64::try_from(floor.0).unwrap_or(i64::MAX)],
        )?;
        // Hub core: the hubs read the new mirror from its start. What it repeats of the old one
        // carries the same origin (`<log>:<seq>`), so it feeds nothing twice.
        append
            .tx()
            .execute("UPDATE hub_feeds SET fed = 0 WHERE log = ?1", [log.as_str()])?;
        // Automations: start at the new mirror's end. Reading it again from its start would fire
        // event triggers for what happened long ago.
        append
            .tx()
            .execute("DELETE FROM automation_feeds WHERE log = ?1", [log.as_str()])?;
        let records = append.commit()?;
        self.registry = registry;
        self.publish(&records);
        self.directory.retain(|_, held| *held != log);
        self.feeds.remove(&log);
        if let Some(mirror) = self.mirrors.remove(&log) {
            drop(mirror);
            crate::mirror::set_aside(&crate::mirror::path(&self.dir.join(MIRRORS), &log)?, now)?;
        }
        Ok(true)
    }

    /// Whether `generation` is the newest link of `machine`.
    pub fn is_current(&self, machine: &MachineId, generation: Generation) -> bool {
        self.links.get(machine) == Some(&generation)
    }

    /// Link `generation` of `machine`, which fed `log`, ended. Takes the machine offline unless a
    /// newer link has taken over. Returns whether it did.
    pub fn disconnect(
        &mut self,
        machine: &MachineId,
        log: &LogId,
        generation: Generation,
        now: Millis,
    ) -> Result<bool> {
        if self.feeds.get(log) == Some(&generation) {
            self.feeds.remove(log);
            // A failed cache write must not leave the machine online. The next open
            // will rebuild from the mirror, as it does after a crash.
            if let Some(mirror) = self.mirrors.get(log).filter(|m| !m.unrelayed)
                && let Err(error) = mirror.checkpoint(self.conn())
            {
                tracing::warn!(%log, %error, "could not cache the disconnected mirror");
            }
        }
        if self.links.get(machine) != Some(&generation) {
            return Ok(false);
        }
        self.links.remove(machine);
        self.offline(machine, now)?;
        // Batches (H10): items placed there go elsewhere.
        self.hub.bump();
        Ok(true)
    }

    /// Records `machine` offline. Nothing if it was not online.
    fn offline(&mut self, machine: &MachineId, now: Millis) -> Result<Vec<EventRecord>> {
        let online = self
            .registry
            .get(machine)
            .is_some_and(|known| known.status == machine::MachineStatus::Online);
        if !online {
            return Ok(Vec::new());
        }
        let event = machine::Event::Offline {
            machine: machine.clone(),
            last_seen: now,
        };
        self.write_machine(vec![event], now, |_| Ok(()))
    }

    // Fleet UI
    /// A person calls `machine` `label` from now on (`None`: its own name again). Nothing when
    /// it already is so.
    pub fn rename(&mut self, machine: &MachineId, label: Option<String>, now: Millis) -> Result<bool> {
        let Some(known) = self.registry.get(machine) else {
            return Err(Error::NoMachine(machine.clone()));
        };
        if known.label == label {
            return Ok(false);
        }
        let event = machine::Event::Renamed {
            machine: machine.clone(),
            label,
        };
        self.write_machine(vec![event], now, |_| Ok(()))?;
        Ok(true)
    }

    pub fn set_load(&mut self, machine: &MachineId, load: Load) {
        self.registry.set_load(machine, load);
    }

    pub fn machines(&self) -> Vec<Machine> {
        let mut machines = self.registry.machines();
        for machine in &mut machines {
            machine.last_mirrored = self
                .mirrors
                .get(&machine.log)
                .and_then(|mirror| mirror.last_mirrored);
        }
        machines
    }

    /// Mirrors `records` from `log`'s replication feed on link `generation`, then relays their
    /// shell events into the commander's log. Records the mirror already has are skipped, so a
    /// resumed feed that repeats some is harmless. A link that is no longer the log's feed is
    /// refused with [`Error::Superseded`].
    pub fn ingest(
        &mut self,
        log: &LogId,
        generation: Generation,
        records: Vec<EventRecord>,
    ) -> Result<Ingested> {
        if self.feeds.get(log) != Some(&generation) {
            return Err(Error::Superseded);
        }
        let now = self.now();
        let mirror = self
            .mirrors
            .get_mut(log)
            .ok_or_else(|| Error::NoMirror(log.clone()))?;
        let mirrored = mirror.append(records, now)?;
        for record in &mirrored {
            match &record.event {
                // Thread transfer (H9): a copy of a thread pinned to another log (a move's import
                // before the switch, or a source's copy after it) doesn't take it over.
                Event::ThreadCreated { thread } | Event::ThreadImported { thread, .. } => {
                    if self.pins.get(&thread.id).is_none_or(|pinned| pinned == log) {
                        self.directory.insert(thread.id.clone(), log.clone());
                    }
                }
                Event::ThreadDeleted { thread } if self.directory.get(thread) == Some(log) => {
                    self.directory.remove(thread);
                }
                _ => {}
            }
        }
        // Outbox and the decision queue: who waits on the user now.
        if self.waiting.observe(log, &mirrored) {
            self.queue.bump();
        }
        // Set before the relay and cleared once it commits, so a relay that failed is retried
        // with the next batch instead of being skipped.
        mirror.unrelayed |= mirrored.iter().any(|record| record.event.in_shell());
        let relayed = if mirror.unrelayed {
            let (from, through) = (mirror.relayed, mirror.last);
            let shell = mirror.store()?.events_after(from, None)?;
            self.relay(log, shell, through)?
        } else {
            Vec::new()
        };
        // Autopilot (AP1)
        for record in &mirrored {
            if let Event::ThreadPrLinked { thread, .. }
            | Event::ThreadPrUpdated { thread, .. }
            | Event::ThreadPrUnlinked { thread }
            | Event::ThreadPlaced { thread, .. }
            | Event::ThreadDeleted { thread } = &record.event
                && let Err(error) = crate::autopilot::linked_changed(self, thread)
            {
                tracing::warn!(%error, "could not refresh the Autopilot binding");
            }
        }
        // Hub core: the hubs' feeders. One that fails is fed again with the next batch, or when
        // the commander next opens; mirroring goes on.
        match crate::hub::inbox::feed(self, log, now) {
            Ok(true) => self.hub.bump(),
            Ok(false) => {}
            Err(error) => {
                tracing::error!(%log, %error, "could not feed the hubs; the next batch tries again")
            }
        }
        // Named swarms (H7): the captains' feeder, beside the hubs'.
        match crate::captain::inbox::feed(self, log, now) {
            Ok(true) => self.hub.bump(),
            Ok(false) => {}
            Err(error) => {
                tracing::error!(%log, %error, "could not feed the named swarms; the next batch tries again")
            }
        }
        // The generative canvas (G1): Iris's canvas lines, as they stream. One that fails is
        // read again from its stored position when its message next streams.
        if let Err(error) = crate::canvas::feed(self, log, &mirrored) {
            tracing::error!(%log, %error, "could not draw Iris's canvas lines");
        }
        // Automations: event triggers and cancel-on-event keys. One that fails is read again by
        // the scheduler's next plan.
        if let Err(error) = crate::scheduler::fire::feed(self, log, now) {
            tracing::error!(%log, %error, "could not feed the automations; the next plan tries again");
        }
        Ok(Ingested { mirrored, relayed })
    }

    /// Re-emits `records` (shell events of `log`, in order) into the commander's log and marks
    /// the mirror relayed through `through`, in one transaction.
    fn relay(&mut self, log: &LogId, records: Vec<EventRecord>, through: Seq) -> Result<Vec<EventRecord>> {
        let mut append: Append<'_> = self.store.begin()?;
        for record in records {
            // Thread transfer (H9): a copy pinned to another log isn't the thread clients see.
            if record
                .event
                .thread()
                .is_some_and(|thread| self.pins.get(thread).is_some_and(|pinned| pinned != log))
            {
                continue;
            }
            append.relay(record.event, record.at)?;
        }
        append.tx().execute(
            "UPDATE mirrors SET relayed = ?2 WHERE log = ?1",
            params![log.as_str(), i64::try_from(through.0).unwrap_or(i64::MAX)],
        )?;
        let relayed = append.commit()?;
        if let Some(mirror) = self.mirrors.get_mut(log) {
            mirror.relayed = through;
            mirror.unrelayed = false;
        }
        self.publish(&relayed);
        Ok(relayed)
    }

    // Reads

    /// Every thread on every mirrored machine, naming its machine.
    fn threads(&self) -> Result<Vec<Thread>> {
        let mut threads = Vec::new();
        for (log, mirror) in &self.mirrors {
            let mut held = mirror.store()?.threads()?;
            // Thread transfer (H9): one copy of a thread two logs hold, the directory's. A moved
            // thread deleted where it went is in no directory; the copy its source has until it
            // releases it (or forever, if the source was wiped) isn't the thread.
            held.retain(|thread| match self.directory.get(&thread.id) {
                Some(holder) => holder == log,
                None => self.pins.get(&thread.id).is_none_or(|pinned| pinned == log),
            });
            for thread in &mut held {
                self.decorate_thread(log, thread);
            }
            threads.extend(held);
        }
        threads.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id)));
        Ok(threads)
    }

    pub fn shell_snapshot(&self) -> Result<ShellSnapshot> {
        let threads = self.threads()?;
        // S5: which of them an agent started, every one: as many as the threads at most.
        let listed: std::collections::HashSet<&ThreadId> = threads.iter().map(|t| &t.id).collect();
        let agents = {
            let mut statement = self.conn().prepare_cached("SELECT thread FROM tool_children")?;
            let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
            let mut agents = Vec::new();
            for id in rows {
                let id = ThreadId(id?);
                if listed.contains(&id) {
                    agents.push(id);
                }
            }
            agents
        };
        Ok(ShellSnapshot {
            seq: self.store.last_seq()?,
            projects: self.projects()?,
            threads,
            // Approvals: as the mirrored log last set it.
            default_runtime_mode: self.store.default_runtime_mode()?,
            agents,
        })
    }

    /// A shell subscription's live feed and first items: the events after `after` when it is a
    /// cursor of this log, else a snapshot. Returns the cursor they leave it at.
    pub fn shell_start(
        &self,
        after: Option<Seq>,
    ) -> Result<(broadcast::Receiver<EventRecord>, ShellStart, Seq)> {
        let live = self.shell_live.subscribe();
        let last = self.store.last_seq()?;
        let start = match after.filter(|after| *after <= last) {
            Some(after) => ShellStart::Events(self.store.events_after(after, None)?),
            None => ShellStart::Snapshot(self.shell_snapshot()?),
        };
        Ok((live, start, last))
    }

    /// Shell events after `after`, for a subscriber that fell behind.
    pub fn shell_after(&self, after: Seq) -> Result<Vec<EventRecord>> {
        Ok(self.store.events_after(after, None)?)
    }

    /// The mirror holding `thread`, if any does.
    pub fn thread_log(&self, thread: &ThreadId) -> Option<&LogId> {
        self.directory.get(thread)
    }

    /// A thread subscription's start from the mirror that holds it; `None` when none does.
    /// `cursor_log` names the log `after` is a cursor of, when the client knows it: a cursor of
    /// another log (the thread moved machines) starts from a snapshot.
    pub fn thread_start(
        &self,
        thread: &ThreadId,
        after: Option<Seq>,
        cursor_log: Option<&LogId>,
    ) -> Result<Option<ThreadFeed>> {
        let Some(log) = self.directory.get(thread) else {
            return Ok(None);
        };
        // Thread transfer (H9)
        let after = after.filter(|_| cursor_log.is_none_or(|cursor_log| cursor_log == log));
        let mirror = &self.mirrors[log];
        let live = mirror.live.subscribe();
        let last = mirror.last;
        // Recovery: a cursor from a mirror that was started over is no place in this one.
        let floor = mirror.floor;
        let start = match after.filter(|after| *after <= last && *after > floor) {
            Some(after) => ThreadStart::Events(mirror.store()?.events_after(after, Some(thread))?),
            None => match mirror.store()?.thread_snapshot_raw(thread)? {
                Some(raw) => ThreadStart::Raw(Box::new(raw)),
                None => return Ok(None),
            },
        };
        Ok(Some(ThreadFeed {
            log: log.clone(),
            machine: Some(mirror.machine.clone()),
            live,
            start,
            cursor: last,
        }))
    }

    /// `thread`'s events in mirror `log` after `after`, for a subscriber that fell behind.
    pub fn thread_after(&self, log: &LogId, thread: &ThreadId, after: Seq) -> Result<Vec<EventRecord>> {
        let mirror = self
            .mirrors
            .get(log)
            .ok_or_else(|| Error::NoMirror(log.clone()))?;
        Ok(mirror.store()?.events_after(after, Some(thread))?)
    }

    /// Where `log`'s replication feed resumes.
    pub fn mirror_cursor(&self, log: &LogId) -> Option<Seq> {
        self.mirrors.get(log).map(|mirror| mirror.last)
    }

    /// Every event in the mirror of `log`, in order, for checks.
    pub fn mirror_events(&self, log: &LogId) -> Result<Vec<EventRecord>> {
        let mirror = self
            .mirrors
            .get(log)
            .ok_or_else(|| Error::NoMirror(log.clone()))?;
        Ok(mirror.store()?.log_after(Seq(0), usize::MAX)?)
    }

    /// Every mirror's database file, for reads on connections of their own.
    pub fn mirror_paths(&self) -> Vec<PathBuf> {
        let dir = self.dir.join(MIRRORS);
        self.mirrors
            .keys()
            .filter_map(|log| crate::mirror::path(&dir, log).ok())
            .collect()
    }

    // Thread extras (U4)
    /// Every mirror's file with the machine it mirrors, for searches.
    pub fn search_sources(&self) -> Vec<crate::search::Source> {
        let dir = self.dir.join(MIRRORS);
        self.mirrors
            .iter()
            .filter_map(|(log, mirror)| {
                Some(crate::search::Source {
                    path: crate::mirror::path(&dir, log).ok()?,
                    machine: mirror.machine.clone(),
                })
            })
            .collect()
    }

    /// The mirror of `log`, for reads.
    pub fn mirror_store(&self, log: &LogId) -> Option<&ftll_store::Store> {
        self.mirrors
            .get(log)?
            .store()
            .inspect_err(|error| {
                tracing::error!(%log, %error, "could not open mirror");
            })
            .ok()
    }

    pub(crate) fn thread_store(&self, thread: &ThreadId) -> Result<Option<&ftll_store::Store>> {
        self.thread_log(thread)
            .and_then(|log| self.mirrors.get(log))
            .map(Mirror::store)
            .transpose()
    }

    /// Every event in the commander's own log, in order, for checks.
    pub fn events(&self) -> Result<Vec<EventRecord>> {
        Ok(self.store.log_after(Seq(0), usize::MAX)?)
    }
}
