//! Loadouts on a satellite: applying the bundle the commander pushes (`config.apply`). See
//! `docs/COMMANDER.md` §2.6 and `ftll_opencode::config`.
//!
//! 1. Skill files the bundle names and this machine lacks are fetched from the commander over the
//!    link the bundle came on (`config.blob`), into the satellite's blob folder.
//! 2. The folder FTLL owns (`<data>/opencode`, see [`files`]) is made to hold exactly the bundle's
//!    skills, rules and `opencode.json`. `opencode serve` was started reading that file
//!    (`OPENCODE_CONFIG`) and reloads it when it changes, so skills, agents, rules, settings and
//!    MCP servers are live at once.
//! 3. Secret values arrive in the bundle, are held in memory only, and reach OpenCode only as its
//!    environment (`FTLL_SECRET_…`), which needs a restart. A restart happens only while no run is
//!    going: from the moment one is wanted, new runs wait at the [`Gate`]; once the runs going
//!    finish, OpenCode restarts and the gate opens. If they don't finish within [`HOLD`], the gate
//!    opens again for a while so the machine isn't stuck, and the restart waits for the next
//!    quiet moment.
//!
//! The answer says how OpenCode took it ([`Took`]); a restart that waited is reported up the
//! uplink when it happens (`config.applied` notice).

pub mod deadbolt;
pub mod files;

use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use ftll_backend::Backend;
use ftll_link::{Link, LinkError};
use ftll_opencode::config::{FILE, RULES, SKILLS, render, secret_variable};
use ftll_protocol::config::{Bundle, Item, Rev, SecretRef, Took};
use ftll_protocol::machine::{Uplink, UplinkNotice};
use ftll_protocol::{ErrorCode, Reply, RpcError};
use tokio::sync::{Mutex, RwLock, RwLockReadGuard, watch};

use crate::orchestrator::Orchestrator;
use crate::server::Blobs;
use files::{Content, Stored};

/// The folder FTLL owns for OpenCode, under the satellite's data folder.
pub const FOLDER: &str = "opencode";
/// How long new runs wait for a restart before they're let through again.
pub const HOLD: Duration = Duration::from_secs(120);
/// How long a restart may take to come back.
const RESTART_WAIT: Duration = Duration::from_secs(90);
/// How often the runs going are counted while a restart waits.
const POLL: Duration = Duration::from_millis(100);
/// How long one skill file may take to fetch.
const FETCH_WAIT: Duration = Duration::from_secs(5 * 60);
/// How often the backend is asked whether it answers, and how long one ask may take.
const PROBE: Duration = Duration::from_secs(15);
pub const PROBE_WAIT: Duration = Duration::from_secs(5);
/// A backend silent this long is restarted once no run is going, like a config restart.
const SILENT: Duration = Duration::from_secs(2 * 60);
/// A backend silent this long is restarted whatever is going: its runs can't end.
const SILENT_FORCED: Duration = Duration::from_secs(5 * 60);

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

/// Where new runs are admitted. A restart closes it; runs admitted before then hold it open only
/// while they are being started.
#[derive(Debug, Default)]
pub struct Gate {
    lock: Arc<RwLock<()>>,
}

impl Gate {
    /// Stop admission across the binary swap. An in-flight start or loadout
    /// restart gets to finish first.
    pub(crate) fn try_close(&self) -> Option<tokio::sync::OwnedRwLockWriteGuard<()>> {
        self.lock.clone().try_write_owned().ok()
    }

    /// Held while a run is being admitted and handed to the backend.
    pub async fn admit(&self) -> RwLockReadGuard<'_, ()> {
        self.lock.read().await
    }
}

/// How many runs are going on this machine.
pub trait Runs: Send + Sync {
    fn running(&self) -> BoxFuture<'_, usize>;
}

impl<B: Backend> Runs for Orchestrator<B> {
    fn running(&self) -> BoxFuture<'_, usize> {
        Box::pin(self.with(|inner, _| inner.active.len()))
    }
}

/// Restarts the agent backend with these secret variables (name to value) in its environment.
pub trait Restarter: Send + Sync {
    fn restart(&self, secrets: BTreeMap<String, String>) -> BoxFuture<'_, Result<(), String>>;

    /// Whether the backend answers within [`PROBE_WAIT`]. One that isn't running yet, or is
    /// being restarted by its own supervisor, counts as answering.
    fn answers(&self) -> BoxFuture<'_, bool>;
}

impl Restarter for ftll_opencode::OpenCode {
    fn restart(&self, secrets: BTreeMap<String, String>) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            ftll_opencode::OpenCode::restart(self, move |config| {
                ftll_opencode::config::set_secrets(config, &secrets);
            })
            .await
            .map_err(|error| error.to_string())
        })
    }

    fn answers(&self) -> BoxFuture<'_, bool> {
        Box::pin(async move {
            let Some(client) = self.client() else { return true };
            tokio::time::timeout(PROBE_WAIT, client.version())
                .await
                .is_ok_and(|version| version.is_ok())
        })
    }
}

/// Set once the backend is up: what restarts it.
pub type RestarterSlot = Arc<OnceLock<Arc<dyn Restarter>>>;

struct State {
    stored: Option<Stored>,
    /// The secret variables the latest bundle wants, and those the running backend has. Memory
    /// only.
    wanted: BTreeMap<String, String>,
    running: BTreeMap<String, String>,
    /// A restart task is alive.
    restarting: bool,
    /// The backend stopped answering: the next restart goes even with the same secrets.
    silent: bool,
}

pub struct Applier {
    dir: PathBuf,
    blobs: Blobs,
    /// The user's own `OPENCODE_CONFIG` file, merged underneath.
    user_file: Option<PathBuf>,
    runs: Arc<dyn Runs>,
    gate: Arc<Gate>,
    restarter: RestarterSlot,
    uplink: crate::mcp::UplinkSlot,
    state: Mutex<State>,
    /// Bumped after every restart attempt, with its outcome.
    restarted: watch::Sender<(u64, Result<(), String>)>,
    /// Since when the backend hasn't answered, while it doesn't.
    silent_since: std::sync::Mutex<Option<tokio::time::Instant>>,
    // Deadbolt
    deadbolt: std::sync::RwLock<deadbolt::Deadbolt>,
    // Settings and providers
    on_settings: std::sync::OnceLock<SettingsHook>,
    // BYOK (K1)
    /// The commander's custom endpoints, as providers in `opencode.json`; kept in
    /// [`ENDPOINTS`] (no keys) so OpenCode has them from its start.
    endpoints: std::sync::RwLock<Providers>,
}

#[derive(Default, Clone, PartialEq)]
struct Providers {
    endpoints: Vec<ftll_protocol::credential::Endpoint>,
    aliases: BTreeMap<String, serde_json::Value>,
}

// BYOK (K1)
/// The file in the folder that keeps the custom endpoints.
pub const ENDPOINTS: &str = "endpoints.json";

/// The endpoints kept in `dir`. Blocking.
fn load_endpoints(dir: &Path) -> Vec<ftll_protocol::credential::Endpoint> {
    std::fs::read(dir.join(ENDPOINTS))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// What the satellite does with each bundle's settings and secrets.
pub type SettingsHook =
    Box<dyn Fn(&ftll_protocol::settings::MachineSettings, &ftll_protocol::config::Secrets) + Send + Sync>;

/// Writes the folder's `opencode.json` before OpenCode starts: the last applied items with no
/// secret available yet (OpenCode starts without them), or an empty set. Blocking.
pub fn prepare(dir: &Path, user_file: Option<&Path>) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let stored = files::load(dir)?;
    let items = stored
        .as_ref()
        .map(|stored| stored.items.clone())
        .unwrap_or_default();
    let settings = stored.map(|stored| stored.settings).unwrap_or_default();
    let deadbolt = deadbolt::Deadbolt::from_env().program();
    let json = render_file(
        dir,
        user_file,
        &items,
        &settings,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &deadbolt,
        // BYOK (K1)
        &Providers {
            endpoints: load_endpoints(dir),
            ..Default::default()
        },
    );
    files::write_atomic(&dir.join(FILE), json.as_bytes(), false)
}

fn base(user_file: Option<&Path>) -> Option<serde_json::Value> {
    let path = user_file?;
    match std::fs::read(path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(value) => Some(value),
            Err(error) => {
                tracing::warn!(file = %path.display(), %error, "the OPENCODE_CONFIG file isn't plain JSON; FTLL's config replaces it");
                None
            }
        },
        Err(error) => {
            tracing::warn!(file = %path.display(), %error, "could not read the OPENCODE_CONFIG file");
            None
        }
    }
}

/// `opencode.json` for `items`, with each secret available only if the running backend has the
/// value the bundle wants.
#[expect(
    clippy::too_many_arguments,
    reason = "everything one rendered config file is made of, from the bundle and the machine"
)]
fn render_file(
    dir: &Path,
    user_file: Option<&Path>,
    items: &[Item],
    settings: &ftll_protocol::settings::MachineSettings,
    wanted: &BTreeMap<String, String>,
    running: &BTreeMap<String, String>,
    deadbolt: &str,
    // BYOK (K1)
    providers: &Providers,
) -> String {
    let available = |secret: &SecretRef| {
        let variable = secret_variable(secret);
        wanted
            .get(&variable)
            .is_some_and(|value| running.get(&variable) == Some(value))
    };
    let mut config = render(items, dir, base(user_file), available, deadbolt);
    // Settings and providers: the commander's settings, over the loadouts'.
    ftll_opencode::config::apply_settings(&mut config, settings);
    // BYOK (K1)
    ftll_opencode::config::apply_endpoints(&mut config, &providers.endpoints);
    for (name, entry) in &providers.aliases {
        config["providers"][name] = entry.clone();
    }
    // Baku (B1): Baku's own skill, for its Psychoscript reference, where agents have `ftll_3d`.
    if let Some(home) = crate::baku::home()
        && crate::baku::auto::usable()
        && home.skills().join("baku").join("SKILL.md").is_file()
        && let Some(root) = config.as_object_mut()
    {
        let skills = root.entry("skills").or_insert_with(|| serde_json::json!([]));
        if let Some(list) = skills.as_array_mut() {
            list.push(home.skills().display().to_string().into());
        }
    }
    serde_json::to_string_pretty(&config).unwrap_or_else(|_| "{}".into())
}

impl Applier {
    /// The applier for the folder `dir`, keeping skill files in `blobs`. Blocking (reads the
    /// folder's state).
    pub fn open(
        dir: PathBuf,
        blobs: Blobs,
        user_file: Option<PathBuf>,
        runs: Arc<dyn Runs>,
        gate: Arc<Gate>,
        restarter: RestarterSlot,
        uplink: crate::mcp::UplinkSlot,
    ) -> std::io::Result<Arc<Self>> {
        std::fs::create_dir_all(&dir)?;
        let stored = files::load(&dir)?;
        // BYOK (K1)
        let endpoints = std::sync::RwLock::new(Providers {
            endpoints: load_endpoints(&dir),
            ..Default::default()
        });
        Ok(Arc::new(Self {
            dir,
            blobs,
            user_file,
            runs,
            gate,
            restarter,
            uplink,
            state: Mutex::new(State {
                stored,
                wanted: BTreeMap::new(),
                running: BTreeMap::new(),
                restarting: false,
                silent: false,
            }),
            restarted: watch::channel((0, Ok(()))).0,
            silent_since: std::sync::Mutex::new(None),
            deadbolt: std::sync::RwLock::new(deadbolt::Deadbolt::from_env()),
            on_settings: std::sync::OnceLock::new(),
            endpoints,
        }))
    }

    // Settings and providers
    /// Calls `hook` with the settings (and the secrets) of every bundle applied from now on.
    pub fn on_settings(&self, hook: SettingsHook) {
        let _ = self.on_settings.set(hook);
    }

    /// The settings last applied, if any bundle ever was.
    pub async fn settings(&self) -> ftll_protocol::settings::MachineSettings {
        let state = self.state.lock().await;
        state
            .stored
            .as_ref()
            .map(|stored| stored.settings.clone())
            .unwrap_or_default()
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    // Onboarding
    /// Starts the backend again now, with the config and secrets it runs with, for the doctor's
    /// fix. Refused while a run is going, rather than cutting it off.
    pub async fn restart_backend(&self) -> Result<(), String> {
        let Some(restarter) = self.restarter.get() else {
            return Err("there is no agent server to start again".into());
        };
        let _closed = self.gate.lock.write().await;
        if self.runs.running().await > 0 {
            return Err("a thread is running; start OpenCode again once it finishes".into());
        }
        let state = self.state.lock().await;
        restarter.restart(state.running.clone()).await
    }

    // Deadbolt
    /// Uses `deadbolt` (a stand-in, in tests) for `deadbolt://` references.
    pub fn use_deadbolt(&self, deadbolt: deadbolt::Deadbolt) {
        *self
            .deadbolt
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = deadbolt;
    }

    fn deadbolt(&self) -> deadbolt::Deadbolt {
        self.deadbolt
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Checks the bundle's deadbolt references on this machine's vault and reads the ones OpenCode
    /// needs as values: the variables to add to its environment, and a line for the status.
    async fn deadbolt_values(
        &self,
        items: &[Item],
    ) -> Result<(BTreeMap<String, String>, Option<String>), RpcError> {
        let refs = ftll_opencode::config::deadbolt_refs(items);
        if refs.wrapped.is_empty() && refs.resolved.is_empty() {
            return Ok((BTreeMap::new(), None));
        }
        let deadbolt = self.deadbolt();
        tokio::task::spawn_blocking(move || {
            let all: std::collections::BTreeSet<&String> =
                refs.wrapped.iter().chain(&refs.resolved).collect();
            let resolved = deadbolt.check(all)?;
            let mut values = BTreeMap::new();
            for reference in &refs.resolved {
                values.insert(
                    secret_variable(&SecretRef::Deadbolt(reference.clone())),
                    deadbolt.read(reference)?,
                );
            }
            let note = format!(
                "deadbolt unlocked, {resolved} reference{} resolve{}",
                if resolved == 1 { "" } else { "s" },
                if resolved == 1 { "s" } else { "" }
            );
            Ok::<_, String>((values, Some(note)))
        })
        .await
        .map_err(internal)?
        .map_err(|error| RpcError::new(ErrorCode::Backend, error))
    }

    /// What is applied now: its revision and hash.
    pub async fn applied(&self) -> Option<(Rev, String)> {
        let state = self.state.lock().await;
        state
            .stored
            .as_ref()
            .map(|stored| (stored.rev, stored.hash.clone()))
    }

    /// Applies `bundle`, which came on `link`: see the module docs.
    /// `link` is where missing skill files are fetched from; without one they must be here.
    pub async fn apply(
        self: &Arc<Self>,
        bundle: Bundle,
        link: Option<&Link>,
    ) -> Result<(Took, Option<String>), RpcError> {
        for item in &bundle.items {
            item.validate()
                .map_err(|error| RpcError::new(ErrorCode::BadRequest, error))?;
            if let Item::McpRef(reference) = item {
                return Err(RpcError::new(
                    ErrorCode::BadRequest,
                    format!(
                        "the bundle names the catalog entry mcp:{} instead of its definition",
                        reference.name
                    ),
                ));
            }
        }
        // Deadbolt: resolved on this machine, before anything is written.
        let (from_deadbolt, note) = self.deadbolt_values(&bundle.items).await?;
        let mut state = self.state.lock().await;
        // Settings and providers: a secret only the settings name (the external server's
        // password) is this satellite's to keep, not OpenCode's environment.
        let named: std::collections::BTreeSet<SecretRef> =
            bundle.items.iter().flat_map(Item::secrets).collect();
        let password = crate::settings::password_name(&bundle.settings);
        let mut wanted: BTreeMap<String, String> = bundle
            .secrets
            .0
            .iter()
            .filter(|(name, _)| {
                password.as_deref() != Some(name.as_str())
                    || named.contains(&SecretRef::Ftll((*name).clone()))
            })
            .map(|(name, value)| {
                (
                    secret_variable(&SecretRef::Ftll(name.clone())),
                    value.expose().to_owned(),
                )
            })
            .collect();
        wanted.extend(from_deadbolt);
        let same = !bundle.force
            && state
                .stored
                .as_ref()
                .is_some_and(|stored| stored.hash == bundle.hash && stored.rev <= bundle.rev)
            && state.wanted == wanted
            && self.dir.join(FILE).is_file();
        if !same {
            self.fetch_skills(&bundle.items, link).await?;
            let next = Stored {
                rev: bundle.rev,
                hash: bundle.hash.clone(),
                items: bundle.items.clone(),
                files: BTreeMap::new(),
                settings: bundle.settings.clone(),
            };
            let wanted_files = self.files(&bundle.items, &bundle.settings, &wanted, &state.running);
            let (dir, old, force) = (self.dir.clone(), state.stored.clone(), bundle.force);
            let stored = tokio::task::spawn_blocking(move || {
                files::write(&dir, old.as_ref(), wanted_files, next, force)
            })
            .await
            .map_err(internal)?
            .map_err(|error| internal(format!("writing the config folder: {error}")))?;
            tracing::info!(rev = %stored.rev, files = stored.files.len(), "config applied");
            state.stored = Some(stored);
        }
        state.wanted = wanted;
        // Settings and providers: the satellite's own settings, and the external server's
        // password kept for the next start.
        if let Some(hook) = self.on_settings.get() {
            hook(&bundle.settings, &bundle.secrets);
        }
        if self.restarter.get().is_none() {
            return Ok((Took::NoBackend, note));
        }
        if state.wanted == state.running {
            return Ok((Took::Live, note));
        }
        let mut restarted = self.restarted.subscribe();
        let seen = restarted.borrow().0;
        if !state.restarting {
            state.restarting = true;
            tokio::spawn(self.clone().restart_when_idle());
        }
        drop(state);
        let runs = self.runs.running().await;
        if runs > 0 {
            let runs = u32::try_from(runs).unwrap_or(u32::MAX);
            return Ok((Took::RestartWaiting { runs }, note));
        }
        // Idle: the restart is under way; answer once it's done.
        let waited = tokio::time::timeout(RESTART_WAIT, restarted.wait_for(|(n, _)| *n != seen))
            .await
            .ok()
            .and_then(|outcome| outcome.ok().map(|outcome| outcome.1.clone()));
        match waited {
            Some(Ok(())) => Ok((Took::Restarted, note)),
            Some(Err(error)) => Err(RpcError::new(
                ErrorCode::Backend,
                format!("OpenCode didn't restart with the new secrets: {error}"),
            )),
            // A run started first after all: the restart waits for it.
            _ => {
                let runs = u32::try_from(self.runs.running().await).unwrap_or(u32::MAX);
                Ok((Took::RestartWaiting { runs }, note))
            }
        }
    }

    /// The folder's files for `items`.
    fn files(
        &self,
        items: &[Item],
        settings: &ftll_protocol::settings::MachineSettings,
        wanted: &BTreeMap<String, String>,
        running: &BTreeMap<String, String>,
    ) -> BTreeMap<String, Content> {
        let mut out = BTreeMap::new();
        for item in items {
            match item {
                Item::Rule(rule) => {
                    out.insert(
                        format!("{RULES}/{}.md", rule.name),
                        Content::Text(rule.text.clone()),
                    );
                }
                Item::Skill(skill) => {
                    for file in &skill.files {
                        out.insert(
                            format!("{SKILLS}/{}/{}", skill.name, file.path),
                            Content::Blob {
                                path: self.blobs.path(&file.blob),
                                id: file.blob.clone(),
                                executable: file.executable,
                            },
                        );
                    }
                }
                _ => {}
            }
        }
        out.insert(
            FILE.to_owned(),
            Content::Text(render_file(
                &self.dir,
                self.user_file.as_deref(),
                items,
                settings,
                wanted,
                running,
                &self.deadbolt().program(),
                // BYOK (K1)
                &self.endpoints(),
            )),
        );
        out
    }

    // BYOK (K1)
    /// Whether FTLL put the provider `id` in the config, as an endpoint.
    pub fn has_endpoint(&self, id: &str) -> bool {
        self.endpoints
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .endpoints
            .iter()
            .any(|endpoint| endpoint.id == id)
    }

    fn endpoints(&self) -> Providers {
        self.endpoints
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Makes the custom endpoints in `opencode.json` exactly `endpoints`, which OpenCode reloads
    /// live. Nothing is written when they are what it has.
    pub async fn set_endpoints(
        &self,
        endpoints: Vec<ftll_protocol::credential::Endpoint>,
    ) -> Result<(), RpcError> {
        let state = self.state.lock().await;
        let providers = Providers {
            endpoints,
            aliases: self.endpoints().aliases,
        };
        self.write_providers(&state, providers).await
    }

    #[cfg(unix)]
    pub(crate) async fn set_aliases(
        &self,
        aliases: BTreeMap<String, serde_json::Value>,
    ) -> Result<(), RpcError> {
        let state = self.state.lock().await;
        let providers = Providers {
            endpoints: self.endpoints().endpoints,
            aliases,
        };
        self.write_providers(&state, providers).await
    }

    async fn write_providers(&self, state: &State, providers: Providers) -> Result<(), RpcError> {
        if self.endpoints() == providers {
            return Ok(());
        }
        let (items, settings) = state
            .stored
            .as_ref()
            .map(|stored| (stored.items.clone(), stored.settings.clone()))
            .unwrap_or_default();
        let json = render_file(
            &self.dir,
            self.user_file.as_deref(),
            &items,
            &settings,
            &state.wanted,
            &state.running,
            &self.deadbolt().program(),
            &providers,
        );
        let dir = self.dir.clone();
        let endpoints = providers.endpoints.clone();
        let kept = serde_json::to_vec_pretty(&endpoints).map_err(internal)?;
        tokio::task::spawn_blocking(move || {
            if endpoints.is_empty() {
                match std::fs::remove_file(dir.join(ENDPOINTS)) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                    _ => {}
                }
            } else {
                files::write_atomic(&dir.join(ENDPOINTS), &kept, false)?;
            }
            files::write_atomic(&dir.join(FILE), json.as_bytes(), false)
        })
        .await
        .map_err(internal)?
        .map_err(|error| internal(format!("writing the endpoints: {error}")))?;
        *self
            .endpoints
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = providers;
        Ok(())
    }

    // Baku (B1)
    /// Writes `opencode.json` again from what it last applied: a tool installed since (Baku)
    /// adds its skill. OpenCode reloads it live.
    pub async fn rewrite(&self) {
        let state = self.state.lock().await;
        let Some(stored) = state.stored.clone() else {
            return;
        };
        let json = render_file(
            &self.dir,
            self.user_file.as_deref(),
            &stored.items,
            &stored.settings,
            &state.wanted,
            &state.running,
            &self.deadbolt().program(),
            &self.endpoints(),
        );
        let path = self.dir.join(FILE);
        let written = tokio::task::spawn_blocking(move || {
            if std::fs::read_to_string(&path).is_ok_and(|now| now == json) {
                return Ok(());
            }
            files::write_atomic(&path, json.as_bytes(), false)
        })
        .await;
        if !matches!(written, Ok(Ok(()))) {
            tracing::warn!("could not rewrite opencode.json for a tool installed since");
        }
        drop(state);
    }

    /// Fetches the skill files this machine doesn't have from the commander on `link`.
    async fn fetch_skills(&self, items: &[Item], link: Option<&Link>) -> Result<(), RpcError> {
        for item in items {
            let Item::Skill(skill) = item else { continue };
            for file in &skill.files {
                let path = self.blobs.path(&file.blob);
                if tokio::task::spawn_blocking(move || path.is_file())
                    .await
                    .unwrap_or(false)
                {
                    continue;
                }
                let Some(link) = link else {
                    return Err(RpcError::new(
                        ErrorCode::NotFound,
                        format!("skill:{}: {} isn't on this machine", skill.name, file.path),
                    ));
                };
                let request = Uplink::ConfigBlob {
                    blob: file.blob.clone(),
                };
                let fetched = async {
                    match link.request_within::<_, Reply>(&request, FETCH_WAIT).await {
                        Ok(Reply::Blob { ticket, size }) => {
                            if size != file.size {
                                return Err(RpcError::new(
                                    ErrorCode::BadRequest,
                                    format!(
                                        "the construct's {} is {size} bytes, not {}",
                                        file.blob, file.size
                                    ),
                                ));
                            }
                            self.blobs.fetch(link, &ticket, &file.blob, size).await
                        }
                        Ok(other) => Err(internal(format!(
                            "the construct answered config.blob with {other:?}"
                        ))),
                        Err(LinkError::Remote(error)) => Err(error),
                        Err(error) => Err(internal(error)),
                    }
                };
                fetched.await.map_err(|error| {
                    RpcError::new(
                        error.code,
                        format!(
                            "skill:{}: fetching {} from the construct: {}",
                            skill.name, file.path, error.message
                        ),
                    )
                })?;
            }
        }
        Ok(())
    }

    /// Asks the backend every [`PROBE`] whether it answers. Silent for [`SILENT`], it is restarted
    /// through the same gate as new secrets: once no run is going, or after [`SILENT_FORCED`]
    /// whatever is.
    pub fn watch_health(self: &Arc<Self>) {
        let applier = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(PROBE).await;
                let Some(applier) = applier.upgrade() else { return };
                let Some(restarter) = applier.restarter.get().cloned() else {
                    continue;
                };
                if restarter.answers().await {
                    *lock(&applier.silent_since) = None;
                    continue;
                }
                let since = *lock(&applier.silent_since).get_or_insert_with(tokio::time::Instant::now);
                if since.elapsed() < SILENT {
                    continue;
                }
                let mut state = applier.state.lock().await;
                if !state.silent {
                    tracing::warn!(
                        "OpenCode hasn't answered for {}s; restarting it once no run is going",
                        since.elapsed().as_secs()
                    );
                    state.silent = true;
                }
                if !state.restarting {
                    state.restarting = true;
                    tokio::spawn(applier.clone().restart_when_idle());
                }
            }
        });
    }

    fn silent_for(&self) -> Duration {
        lock(&self.silent_since).map_or(Duration::ZERO, |since| since.elapsed())
    }

    /// Waits until no run is going, holding new ones at the gate, then restarts the backend with
    /// the secrets wanted then, rewrites `opencode.json` with them available, and reports.
    async fn restart_when_idle(self: Arc<Self>) {
        loop {
            let closed = self.gate.lock.write().await;
            let deadline = tokio::time::Instant::now() + HOLD;
            let mut idle = false;
            while tokio::time::Instant::now() < deadline {
                if self.runs.running().await == 0 || self.silent_for() >= SILENT_FORCED {
                    idle = true;
                    break;
                }
                tokio::time::sleep(POLL).await;
            }
            if !idle {
                drop(closed);
                tracing::info!("runs are still going; letting new ones start while the restart waits");
                tokio::time::sleep(POLL * 20).await;
                continue;
            }
            let mut state = self.state.lock().await;
            let wanted = state.wanted.clone();
            let silent = std::mem::take(&mut state.silent);
            let secrets = wanted != state.running;
            let outcome = match self.restarter.get() {
                Some(restarter) if secrets || silent => {
                    let outcome = restarter.restart(wanted.clone()).await;
                    // The supervisor keeps the new config even if this start failed and retries.
                    state.running = wanted;
                    outcome
                }
                _ => Ok(()),
            };
            if let Some(stored) = state.stored.clone() {
                let json = render_file(
                    &self.dir,
                    self.user_file.as_deref(),
                    &stored.items,
                    &stored.settings,
                    &state.wanted,
                    &state.running,
                    &self.deadbolt().program(),
                    // BYOK (K1)
                    &self.endpoints(),
                );
                let path = self.dir.join(FILE);
                let written =
                    tokio::task::spawn_blocking(move || files::write_atomic(&path, json.as_bytes(), false))
                        .await;
                if !matches!(written, Ok(Ok(()))) {
                    tracing::error!("could not rewrite opencode.json after the restart");
                }
            }
            state.restarting = false;
            let applied = state
                .stored
                .as_ref()
                .map(|stored| (stored.rev, stored.hash.clone()));
            drop(state);
            drop(closed);
            let why = if secrets {
                "with new secrets"
            } else {
                "after it stopped answering"
            };
            match &outcome {
                Ok(()) => tracing::info!("OpenCode restarted {why}"),
                Err(error) => tracing::error!(%error, "OpenCode didn't restart {why}"),
            }
            if silent {
                *lock(&self.silent_since) = None;
            }
            self.restarted.send_modify(|value| {
                value.0 = value.0.wrapping_add(1);
                value.1 = outcome.clone();
            });
            if let (Ok(()), Some((rev, hash)), true) = (outcome, applied, secrets) {
                let link = self
                    .uplink
                    .watch()
                    .borrow()
                    .as_ref()
                    .map(|(_, link)| link.clone());
                if let Some(link) = link {
                    let _ = link.notify(&UplinkNotice::ConfigApplied {
                        rev,
                        hash,
                        took: Took::Restarted,
                    });
                }
            }
            return;
        }
    }
}

fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

    use super::*;

    /// Runs going on a stand-in machine, and a stand-in backend that may stop answering.
    #[derive(Default)]
    struct Machine {
        running: AtomicUsize,
        answers: AtomicBool,
        restarts: AtomicUsize,
    }

    struct Going(Arc<Machine>);

    impl Runs for Going {
        fn running(&self) -> BoxFuture<'_, usize> {
            Box::pin(async move { self.0.running.load(SeqCst) })
        }
    }

    struct Backend(Arc<Machine>);

    impl Restarter for Backend {
        fn restart(&self, _: BTreeMap<String, String>) -> BoxFuture<'_, Result<(), String>> {
            Box::pin(async move {
                self.0.restarts.fetch_add(1, SeqCst);
                self.0.answers.store(true, SeqCst);
                Ok(())
            })
        }

        fn answers(&self) -> BoxFuture<'_, bool> {
            Box::pin(async move { self.0.answers.load(SeqCst) })
        }
    }

    /// An applier over `machine`, watching its backend; the backend has stopped answering.
    fn watching(machine: &Arc<Machine>) -> (tempfile::TempDir, Arc<Applier>) {
        let dir = tempfile::tempdir().unwrap();
        let slot = RestarterSlot::default();
        let _ = slot.set(Arc::new(Backend(machine.clone())) as Arc<dyn Restarter>);
        let applier = Applier::open(
            dir.path().join(FOLDER),
            Blobs::new(dir.path().join("blobs")),
            None,
            Arc::new(Going(machine.clone())),
            Arc::new(Gate::default()),
            slot,
            crate::mcp::UplinkSlot::default(),
        )
        .unwrap();
        applier.watch_health();
        (dir, applier)
    }

    /// Lets every task woken run, moves the paused clock on by `time`, and lets every timer due
    /// run too: a task spawned just before starts its own timers before the clock moves.
    async fn pass(time: Duration) {
        settle().await;
        tokio::time::advance(time).await;
        settle().await;
    }

    async fn settle() {
        for _ in 0..8 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_backend_is_restarted_once_no_run_is_going() {
        let machine = Arc::new(Machine::default());
        machine.running.store(1, SeqCst);
        let (_dir, _applier) = watching(&machine);
        pass(PROBE).await;
        pass(SILENT).await;
        pass(Duration::from_secs(60)).await;
        assert_eq!(machine.restarts.load(SeqCst), 0, "a run going holds the restart");
        machine.running.store(0, SeqCst);
        pass(POLL * 30).await;
        assert_eq!(machine.restarts.load(SeqCst), 1, "restarted once the run ended");
        for _ in 0..10 {
            pass(PROBE).await;
        }
        assert_eq!(
            machine.restarts.load(SeqCst),
            1,
            "it answers again: no second restart"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_backend_silent_too_long_is_restarted_whatever_runs() {
        let machine = Arc::new(Machine::default());
        machine.running.store(1, SeqCst);
        let (_dir, _applier) = watching(&machine);
        pass(PROBE).await;
        for _ in 0..(SILENT.as_secs() / 30) {
            pass(Duration::from_secs(30)).await;
        }
        assert_eq!(
            machine.restarts.load(SeqCst),
            0,
            "within the forced limit a run holds it"
        );
        for _ in 0..((SILENT_FORCED - SILENT).as_secs() / 30 + 4) {
            pass(Duration::from_secs(30)).await;
        }
        assert_eq!(
            machine.restarts.load(SeqCst),
            1,
            "a run on a silent server can't end"
        );
    }
}
