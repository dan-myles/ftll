//! The commander's durable record of every machine it rents: one row per intent, written before
//! the provider is asked for anything, so a crash at any point leaves a row that reconcile can
//! finish ([`crate::reconcile`]).
//!
//! A row carries two states that are never merged: the **provider state** (what Boat says the VM
//! is doing) and the **FTLL health** (whether the satellite on it is registered and answering).
//! A VM can run with its satellite offline, and a satellite can look online for a moment after
//! its VM stopped; the UI shows both.
//!
//! The key is never here: only its [`SecretRef`] and what validation reported.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::guard::{self, Guard, Refusal};
use crate::provider::{Size, Spec, Vm, VmState};
use crate::secret::SecretRef;

/// This crate's tables, in the commander's database. A step on main never changes.
pub const SUBJECT: ftll_store::Subject = ftll_store::Subject {
    name: "provision",
    steps: &[
        // 1: each rented machine (`provision_intents`), the run time counted per machine and month for the
        // spend cap (`usage`), and each provider's connection and guardrails (`provision_providers`).
        "
    CREATE TABLE provision_intents (
        id TEXT PRIMARY KEY,
        provider TEXT NOT NULL,
        idempotency_key TEXT NOT NULL UNIQUE,
        spec TEXT NOT NULL,
        duties TEXT NOT NULL,
        provider_id TEXT UNIQUE,
        provider_state TEXT NOT NULL,
        provider_status TEXT NOT NULL DEFAULT '',
        health TEXT NOT NULL,
        op TEXT,
        machine TEXT,
        error TEXT,
        stops_at INTEGER,
        running_since INTEGER,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    );
    CREATE TABLE provision_usage (
        intent TEXT NOT NULL,
        month TEXT NOT NULL,
        size TEXT NOT NULL,
        run_ms INTEGER NOT NULL,
        PRIMARY KEY (intent, month)
    );
    CREATE TABLE provision_providers (
        name TEXT PRIMARY KEY,
        secret TEXT,
        key_info TEXT,
        guard TEXT NOT NULL,
        connected_at INTEGER
    );
    ",
        // 2: keep the client request with the intent, including after the VM is deleted.
        "ALTER TABLE provision_intents ADD COLUMN request_id TEXT;
         CREATE UNIQUE INDEX provision_request ON provision_intents(request_id);",
        // 3: monthly totals cannot tell where the last session began.
        "ALTER TABLE provision_intents ADD COLUMN last_session_ms INTEGER;",
    ],
    legacy: &[],
};

/// The provider side of a rented machine, as FTLL last saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderState {
    /// Recorded; the provider hasn't confirmed a VM yet.
    Requested,
    Starting,
    Running,
    Stopping,
    Stopped,
    Errored,
    Deleted,
}

impl ProviderState {
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderState::Requested => "requested",
            ProviderState::Starting => "starting",
            ProviderState::Running => "running",
            ProviderState::Stopping => "stopping",
            ProviderState::Stopped => "stopped",
            ProviderState::Errored => "errored",
            ProviderState::Deleted => "deleted",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "starting" => ProviderState::Starting,
            "running" => ProviderState::Running,
            "stopping" => ProviderState::Stopping,
            "stopped" => ProviderState::Stopped,
            "errored" => ProviderState::Errored,
            "deleted" => ProviderState::Deleted,
            _ => ProviderState::Requested,
        }
    }

    /// Counts against the running limit and may be billing.
    pub fn is_active(self) -> bool {
        matches!(
            self,
            ProviderState::Requested
                | ProviderState::Starting
                | ProviderState::Running
                | ProviderState::Stopping
        )
    }
}

impl From<VmState> for ProviderState {
    fn from(state: VmState) -> Self {
        match state {
            VmState::Starting => ProviderState::Starting,
            VmState::Running => ProviderState::Running,
            VmState::Stopping => ProviderState::Stopping,
            VmState::Stopped => ProviderState::Stopped,
            VmState::Errored => ProviderState::Errored,
            VmState::Deleted => ProviderState::Deleted,
        }
    }
}

/// The FTLL side: the satellite on the VM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    /// Not yet bootstrapped or paired.
    Pending,
    /// A pairing was delivered; the satellite hasn't registered.
    Pairing,
    /// Registered over iroh, not yet checked.
    Registered,
    /// Registered, its link up, OpenCode answering, its version the one FTLL installed.
    Healthy,
    /// Registered but failing a check.
    Degraded,
    /// Was registered; its link is down.
    Offline,
}

impl Health {
    pub fn as_str(self) -> &'static str {
        match self {
            Health::Pending => "pending",
            Health::Pairing => "pairing",
            Health::Registered => "registered",
            Health::Healthy => "healthy",
            Health::Degraded => "degraded",
            Health::Offline => "offline",
        }
    }

    fn parse(text: &str) -> Self {
        match text {
            "pairing" => Health::Pairing,
            "registered" => Health::Registered,
            "healthy" => Health::Healthy,
            "degraded" => Health::Degraded,
            "offline" => Health::Offline,
            _ => Health::Pending,
        }
    }
}

/// What FTLL is doing to a machine right now, if anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Create,
    Bootstrap,
    Cancel,
    Stop,
    Resume,
    Drain,
    Delete,
}

impl Op {
    pub fn as_str(self) -> &'static str {
        match self {
            Op::Create => "create",
            Op::Bootstrap => "bootstrap",
            Op::Cancel => "cancel",
            Op::Stop => "stop",
            Op::Resume => "resume",
            Op::Drain => "drain",
            Op::Delete => "delete",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "create" => Op::Create,
            "bootstrap" => Op::Bootstrap,
            "cancel" => Op::Cancel,
            "stop" => Op::Stop,
            "resume" => Op::Resume,
            "drain" => Op::Drain,
            "delete" => Op::Delete,
            _ => return None,
        })
    }
}

/// One rented machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Intent {
    pub id: String,
    pub provider: String,
    pub idempotency_key: String,
    pub spec: Spec,
    /// The roles asked for, by name (`threads`, `builds`, `devices`, `3d`).
    pub duties: Vec<String>,
    pub provider_id: Option<String>,
    pub provider_state: ProviderState,
    pub provider_status: String,
    pub health: Health,
    pub op: Option<Op>,
    /// The FTLL machine id once its satellite registered.
    pub machine: Option<String>,
    pub error: Option<String>,
    pub stops_at: Option<i64>,
    pub running_since: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Intent {
    /// The satellite identity used for pairing, health and revocation.
    pub fn satellite(&self) -> &str {
        self.spec.satellite.as_deref().unwrap_or(&self.spec.name)
    }

    /// Ready means the VM runs and its satellite registered and passed the health check.
    pub fn is_ready(&self) -> bool {
        self.provider_state == ProviderState::Running && self.health == Health::Healthy
    }
}

/// A provider's connection: the key's reference and what validation said. Never the key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Connected {
    pub secret: SecretRef,
    pub account: Option<String>,
    pub scope: Option<String>,
    pub connected_at: i64,
}

/// What a create asks for.
#[derive(Debug, Clone)]
pub struct Request {
    pub provider: String,
    pub size: Size,
    pub ttl_secs: Option<u64>,
    pub duties: Vec<String>,
    pub name: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum LedgerError {
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error("the construct's database failed: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("the construct's database failed: {0}")]
    Store(String),
    #[error("A Boat machine already has that name. Choose another name.")]
    NameTaken,
    #[error("no such machine")]
    NotFound,
}

pub type Result<T> = std::result::Result<T, LedgerError>;

/// Estimated charges in millionths of a dollar.
#[derive(Debug, PartialEq, Eq)]
pub struct MachineSpend {
    pub total: u64,
    pub session: Option<u64>,
}

pub struct Ledger {
    conn: Connection,
}

const COLUMNS: &str = "id, provider, idempotency_key, spec, duties, provider_id, provider_state, \
    provider_status, health, op, machine, error, stops_at, running_since, created_at, updated_at";

fn intent_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Intent> {
    fn json<T: serde::de::DeserializeOwned>(i: usize, text: String) -> rusqlite::Result<T> {
        serde_json::from_str(&text).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, Box::new(e))
        })
    }
    Ok(Intent {
        id: row.get(0)?,
        provider: row.get(1)?,
        idempotency_key: row.get(2)?,
        spec: json(3, row.get(3)?)?,
        duties: json(4, row.get(4)?)?,
        provider_id: row.get(5)?,
        provider_state: ProviderState::parse(&row.get::<_, String>(6)?),
        provider_status: row.get(7)?,
        health: Health::parse(&row.get::<_, String>(8)?),
        op: row.get::<_, Option<String>>(9)?.as_deref().and_then(Op::parse),
        machine: row.get(10)?,
        error: row.get(11)?,
        stops_at: row.get(12)?,
        running_since: row.get(13)?,
        created_at: row.get(14)?,
        updated_at: row.get(15)?,
    })
}

/// The UTC calendar month of a Unix-millisecond time, `2026-12`.
pub fn month_of(ms: i64) -> String {
    let (y, m, _) = civil(ms.div_euclid(86_400_000));
    format!("{y:04}-{m:02}")
}

/// The first millisecond of the month after the one `ms` is in.
fn next_month_start(ms: i64) -> i64 {
    let (y, m, _) = civil(ms.div_euclid(86_400_000));
    let (y, m) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    days_from_civil(y, m, 1) * 86_400_000
}

// Howard Hinnant's civil-date algorithms, to need no date crate here.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

impl Ledger {
    pub fn open(path: &Path) -> Result<Self> {
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        ftll_store::migrations::migrate(&mut conn, &[&ftll_store::LOG, &SUBJECT])
            .map_err(|e| LedgerError::Store(e.to_string()))?;
        Ok(Self { conn })
    }

    pub fn in_memory() -> Result<Self> {
        let mut conn = Connection::open_in_memory()?;
        ftll_store::migrations::migrate(&mut conn, &[&ftll_store::LOG, &SUBJECT])
            .map_err(|e| LedgerError::Store(e.to_string()))?;
        Ok(Self { conn })
    }

    /// Calls `changed` after any write to this ledger's tables (SQLite's update hook), so a
    /// screen showing machines can follow every step of a flow.
    pub fn on_change(&self, changed: impl Fn() + Send + 'static) {
        self.conn.update_hook(Some(
            move |_: rusqlite::hooks::Action, _: &str, table: &str, _: i64| {
                if table.starts_with("provision_") {
                    changed();
                }
            },
        ));
    }

    /// On the commander's own connection, already migrated with [`SUBJECT`].
    pub fn with(conn: Connection) -> Self {
        Self { conn }
    }

    // ---- provision_providers ----

    pub fn guard(&self, provider: &str) -> Result<Guard> {
        let text: Option<String> = self
            .conn
            .query_row(
                "SELECT guard FROM provision_providers WHERE name = ?1",
                [provider],
                |r| r.get(0),
            )
            .optional()?;
        Ok(text
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default())
    }

    pub fn set_guard(&mut self, provider: &str, guard: &Guard) -> Result<()> {
        let text = serde_json::to_string(guard).map_err(|e| LedgerError::Store(e.to_string()))?;
        self.conn.execute(
            "INSERT INTO provision_providers (name, guard) VALUES (?1, ?2)
             ON CONFLICT (name) DO UPDATE SET guard = excluded.guard",
            params![provider, text],
        )?;
        Ok(())
    }

    pub fn connected(&self, provider: &str) -> Result<Option<Connected>> {
        let row: Option<(Option<String>, Option<String>)> = self
            .conn
            .query_row(
                "SELECT secret, key_info FROM provision_providers WHERE name = ?1",
                [provider],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(match row {
            Some((Some(secret), Some(info))) => serde_json::from_str::<Connected>(&info)
                .ok()
                .filter(|c| serde_json::to_string(&c.secret).ok().as_deref() == Some(secret.as_str())),
            _ => None,
        })
    }

    pub fn set_connected(&mut self, provider: &str, connected: &Connected) -> Result<()> {
        let secret =
            serde_json::to_string(&connected.secret).map_err(|e| LedgerError::Store(e.to_string()))?;
        let info = serde_json::to_string(connected).map_err(|e| LedgerError::Store(e.to_string()))?;
        let guard =
            serde_json::to_string(&self.guard(provider)?).map_err(|e| LedgerError::Store(e.to_string()))?;
        self.conn.execute(
            "INSERT INTO provision_providers (name, secret, key_info, guard, connected_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (name) DO UPDATE SET secret = excluded.secret, key_info = excluded.key_info,
                connected_at = excluded.connected_at",
            params![provider, secret, info, guard, connected.connected_at],
        )?;
        Ok(())
    }

    pub fn clear_connected(&mut self, provider: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE provision_providers SET secret = NULL, key_info = NULL, connected_at = NULL WHERE name = ?1",
            [provider],
        )?;
        Ok(())
    }

    // ---- provision_intents ----

    /// Records a new intent after checking the guardrails, in one write transaction: two racing
    /// creates can't both take the last slot or the last of the budget.
    pub fn begin_create(&mut self, request: &Request, commander: &str, now: i64) -> Result<Intent> {
        self.record(request, commander, now, None)
            .map(|(intent, _)| intent)
    }

    /// Returns the original intent on a resend. Only the writer of a new row starts setup.
    pub(crate) fn record(
        &mut self,
        request: &Request,
        commander: &str,
        now: i64,
        request_id: Option<&str>,
    ) -> Result<(Intent, bool)> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(key) = request_id
            && let Some(intent) = tx
                .query_row(
                    &format!("SELECT {COLUMNS} FROM provision_intents WHERE request_id = ?1"),
                    [key],
                    intent_of,
                )
                .optional()?
        {
            return Ok((intent, false));
        }
        let connected: Option<String> = tx
            .query_row(
                "SELECT secret FROM provision_providers WHERE name = ?1",
                [&request.provider],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        if connected.is_none() {
            return Err(Refusal::NotConnected.into());
        }
        let guard: Guard = tx
            .query_row(
                "SELECT guard FROM provision_providers WHERE name = ?1",
                [&request.provider],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let ttl = request.ttl_secs.unwrap_or(guard.ttl_default_secs);
        let running = active_count(&tx, &request.provider)?;
        let spent = spend(&tx, now)?;
        guard::check(&guard, request.size, ttl, running, spent)?;

        let id = uuid::Uuid::new_v4().simple().to_string();
        let key = format!("ftll-{id}");
        let mut labels = std::collections::BTreeMap::new();
        labels.insert(crate::provider::OWNER_LABEL.to_owned(), commander.to_owned());
        labels.insert(crate::provider::INTENT_LABEL.to_owned(), id.clone());
        let satellite = format!("boat-{}", &id[..16]);
        let name = request.name.clone().unwrap_or_else(|| satellite.clone());
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM provision_intents WHERE provider_state != 'deleted'
             AND json_extract(spec, '$.name') = ?1)",
            [&name],
            |row| row.get::<_, bool>(0),
        )? {
            return Err(LedgerError::NameTaken);
        }
        let spec = Spec {
            size: request.size,
            ttl_secs: ttl,
            satellite: request.name.as_ref().map(|_| satellite),
            name,
            labels,
        };
        let intent = Intent {
            id: id.clone(),
            provider: request.provider.clone(),
            idempotency_key: key,
            spec,
            duties: request.duties.clone(),
            provider_id: None,
            provider_state: ProviderState::Requested,
            provider_status: String::new(),
            health: Health::Pending,
            op: Some(Op::Create),
            machine: None,
            error: None,
            stops_at: None,
            running_since: None,
            created_at: now,
            updated_at: now,
        };
        insert(&tx, &intent)?;
        if let Some(key) = request_id {
            tx.execute(
                "UPDATE provision_intents SET request_id = ?2 WHERE id = ?1",
                params![intent.id, key],
            )?;
        }
        tx.commit()?;
        Ok((intent, true))
    }

    /// Checks the guardrails for resuming `id` (a stopped VM starting again).
    pub fn check_resume(&mut self, id: &str, now: i64) -> Result<Intent> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let intent = get(&tx, id)?.ok_or(LedgerError::NotFound)?;
        let guard: Guard = tx
            .query_row(
                "SELECT guard FROM provision_providers WHERE name = ?1",
                [&intent.provider],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let running = active_count(&tx, &intent.provider)?;
        let spent = spend(&tx, now)?;
        let ttl = intent.spec.ttl_secs.min(guard.ttl_max_secs);
        // A resume may keep a size the user has since disallowed: it isn't a new machine.
        let mut allowed = guard.clone();
        allowed.sizes.push(intent.spec.size);
        guard::check(&allowed, intent.spec.size, ttl, running, spent)?;
        tx.execute(
            "UPDATE provision_intents SET op = 'resume', provider_state = 'starting', error = NULL, updated_at = ?2
             WHERE id = ?1",
            params![id, now],
        )?;
        tx.commit()?;
        get(&self.conn, id)?.ok_or(LedgerError::NotFound)
    }

    pub fn get(&self, id: &str) -> Result<Option<Intent>> {
        get(&self.conn, id)
    }

    pub fn by_provider_id(&self, provider_id: &str) -> Result<Option<Intent>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM provision_intents WHERE provider_id = ?1"),
                [provider_id],
                intent_of,
            )
            .optional()?)
    }

    /// Every intent not yet deleted, oldest first.
    pub fn live(&self) -> Result<Vec<Intent>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM provision_intents WHERE provider_state != 'deleted' ORDER BY created_at, id"
        ))?;
        let rows = stmt.query_map([], intent_of)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every intent, deleted ones too, newest first, at most `limit`.
    pub fn all(&self, limit: usize) -> Result<Vec<Intent>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM provision_intents ORDER BY created_at DESC, id LIMIT ?1"
        ))?;
        let rows = stmt.query_map([limit as i64], intent_of)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Records the provider's id for an intent. Only the first id sticks: a second answer for the
    /// same intent (an adopt racing a retry) can't swap it.
    pub fn set_provider_id(&mut self, id: &str, provider_id: &str, now: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE provision_intents SET provider_id = ?2, updated_at = ?3 WHERE id = ?1 AND provider_id IS NULL",
            params![id, provider_id, now],
        )?;
        Ok(())
    }

    /// Takes the provider's view of the VM, counting run time for the spend cap.
    pub fn observe(&mut self, id: &str, vm: &Vm, now: i64) -> Result<Intent> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut intent = get(&tx, id)?.ok_or(LedgerError::NotFound)?;
        // A list fetched before a concurrent delete must never resurrect the VM.
        if intent.provider_state == ProviderState::Deleted {
            return Ok(intent);
        }
        let state = ProviderState::from(vm.state);
        let billed = vm.state.is_billed();
        match (intent.running_since, billed) {
            (None, true) => intent.running_since = Some(now),
            (Some(since), false) => {
                count(&tx, &intent, since, now)?;
                intent.running_since = None;
            }
            _ => {}
        }
        intent.provider_state = state;
        intent.provider_status = vm.status.clone();
        intent.stops_at = vm.stops_at;
        if state == ProviderState::Errored {
            intent.error = vm.reason.clone().or(Some("the provider reports an error".into()));
        }
        if !billed && intent.health != Health::Pending && intent.health != Health::Pairing {
            intent.health = Health::Offline;
        }
        intent.updated_at = now;
        update(&tx, &intent)?;
        tx.commit()?;
        Ok(intent)
    }

    /// Marks a VM gone, ending its run time.
    pub fn mark_deleted(&mut self, id: &str, now: i64) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(mut intent) = get(&tx, id)? {
            if let Some(since) = intent.running_since.take() {
                count(&tx, &intent, since, now)?;
            }
            intent.provider_state = ProviderState::Deleted;
            intent.provider_status = "deleted".into();
            intent.health = Health::Offline;
            intent.op = None;
            intent.updated_at = now;
            update(&tx, &intent)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_health(&mut self, id: &str, health: Health, now: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE provision_intents SET health = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, health.as_str(), now],
        )?;
        Ok(())
    }

    pub fn set_machine(&mut self, id: &str, machine: &str, now: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE provision_intents SET machine = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, machine, now],
        )?;
        Ok(())
    }

    pub fn set_op(&mut self, id: &str, op: Option<Op>, now: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE provision_intents SET op = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, op.map(Op::as_str), now],
        )?;
        Ok(())
    }

    /// Records a failure and ends the operation. The machine stays for the user to retry, stop
    /// or delete.
    pub fn fail(&mut self, id: &str, error: &str, now: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE provision_intents SET error = ?2, op = NULL, updated_at = ?3 WHERE id = ?1",
            params![id, error, now],
        )?;
        Ok(())
    }

    pub fn clear_error(&mut self, id: &str, now: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE provision_intents SET error = NULL, updated_at = ?2 WHERE id = ?1",
            params![id, now],
        )?;
        Ok(())
    }

    /// Machines starting or running.
    pub fn active(&self, provider: &str) -> Result<u32> {
        active_count(&self.conn, provider)
    }

    /// This month's spend so far in millionths of a dollar, running machines included up to now.
    pub fn spent(&self, now: i64) -> Result<u64> {
        spend(&self.conn, now)
    }

    pub fn machine_spent(&self, intent: &Intent, now: i64) -> Result<MachineSpend> {
        // Read both sides of a stop in one snapshot. The same time must never be open and counted.
        let (counted, since, last): (i64, Option<i64>, Option<i64>) = self.conn.query_row(
            "SELECT (SELECT COALESCE(SUM(run_ms), 0) FROM provision_usage WHERE intent = ?1),
                    running_since, last_session_ms FROM provision_intents WHERE id = ?1",
            [&intent.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let ongoing = since.map(|start| now.saturating_sub(start).max(0));
        let size = intent.spec.size;
        Ok(MachineSpend {
            total: cost(size, counted + ongoing.unwrap_or_default()),
            session: ongoing.or(last).map(|ms| cost(size, ms)),
        })
    }
}

fn cost(size: Size, run_ms: i64) -> u64 {
    (size.micro_dollars_per_hour() as u128 * run_ms.max(0) as u128 / 3_600_000) as u64
}

fn get(conn: &Connection, id: &str) -> Result<Option<Intent>> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM provision_intents WHERE id = ?1"),
            [id],
            intent_of,
        )
        .optional()?)
}

fn insert(conn: &Connection, intent: &Intent) -> Result<()> {
    conn.execute(
        &format!("INSERT INTO provision_intents ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)"),
        params_of(intent)?,
    )?;
    Ok(())
}

fn update(conn: &Connection, intent: &Intent) -> Result<()> {
    conn.execute(
        "UPDATE provision_intents SET provider = ?2, idempotency_key = ?3, spec = ?4, duties = ?5, provider_id = ?6,
            provider_state = ?7, provider_status = ?8, health = ?9, op = ?10, machine = ?11, error = ?12,
            stops_at = ?13, running_since = ?14, created_at = ?15, updated_at = ?16
         WHERE id = ?1",
        params_of(intent)?,
    )?;
    Ok(())
}

type Row16 = (
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    &'static str,
    String,
    &'static str,
    Option<&'static str>,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<i64>,
    i64,
    i64,
);

fn params_of(intent: &Intent) -> Result<Row16> {
    Ok((
        intent.id.clone(),
        intent.provider.clone(),
        intent.idempotency_key.clone(),
        to_json(&intent.spec)?,
        to_json(&intent.duties)?,
        intent.provider_id.clone(),
        intent.provider_state.as_str(),
        intent.provider_status.clone(),
        intent.health.as_str(),
        intent.op.map(Op::as_str),
        intent.machine.clone(),
        intent.error.clone(),
        intent.stops_at,
        intent.running_since,
        intent.created_at,
        intent.updated_at,
    ))
}

fn to_json<T: Serialize>(value: &T) -> Result<String> {
    serde_json::to_string(value).map_err(|e| LedgerError::Store(e.to_string()))
}

fn active_count(conn: &Connection, provider: &str) -> Result<u32> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM provision_intents WHERE provider = ?1
            AND provider_state IN ('requested', 'starting', 'running', 'stopping')",
        [provider],
        |r| r.get(0),
    )?;
    Ok(n as u32)
}

/// Adds the run time from `since` to `until` to `usage`, split at month boundaries.
fn count(conn: &Connection, intent: &Intent, since: i64, until: i64) -> Result<()> {
    conn.execute(
        "UPDATE provision_intents SET last_session_ms = ?2 WHERE id = ?1",
        params![intent.id, until.saturating_sub(since).max(0)],
    )?;
    let mut from = since;
    while from < until {
        let end = next_month_start(from).min(until);
        conn.execute(
            "INSERT INTO provision_usage (intent, month, size, run_ms) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (intent, month) DO UPDATE SET run_ms = run_ms + excluded.run_ms",
            params![intent.id, month_of(from), intent.spec.size.as_str(), end - from],
        )?;
        from = end;
    }
    Ok(())
}

fn spend(conn: &Connection, now: i64) -> Result<u64> {
    let month = month_of(now);
    let mut total = 0u64;
    let mut stmt = conn.prepare("SELECT size, run_ms FROM provision_usage WHERE month = ?1")?;
    for row in stmt.query_map([&month], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (size, ms) = row?;
        total += cost(Size::parse(&size).unwrap_or(Size::Xlarge), ms);
    }
    let mut stmt =
        conn.prepare("SELECT spec, running_since FROM provision_intents WHERE running_since IS NOT NULL")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (spec, since) = row?;
        let size = serde_json::from_str::<Spec>(&spec).map_or(Size::Xlarge, |spec| spec.size);
        // Only this month's share of a run that began last month.
        let start = since.max(this_month_start(now));
        total += cost(size, now - start);
    }
    Ok(total)
}

fn this_month_start(ms: i64) -> i64 {
    let (y, m, _) = civil(ms.div_euclid(86_400_000));
    days_from_civil(y, m, 1) * 86_400_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_split() {
        // 2026-12-31T23:00Z to 2027-01-01T01:00Z.
        let dec31 = days_from_civil(2026, 12, 31) * 86_400_000 + 23 * 3_600_000;
        assert_eq!(month_of(dec31), "2026-12");
        assert_eq!(month_of(dec31 + 2 * 3_600_000), "2027-01");
        assert_eq!(next_month_start(dec31), dec31 + 3_600_000);
        assert_eq!(this_month_start(dec31 + 2 * 3_600_000), dec31 + 3_600_000);
    }
}
