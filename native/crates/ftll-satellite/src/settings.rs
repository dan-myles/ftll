//! The commander's settings on this machine, and its providers and accounts.
//!
//! - Settings arrive in each config bundle ([`ftll_protocol::settings::MachineSettings`]). The
//!   harness's share is written into `opencode.json` with the loadouts' (live, see
//!   `ftll_opencode::config::apply_settings`); this machine's own (the branch prefix, when idle
//!   threads settle, which OpenCode server to use) are taken here ([`hook`]).
//! - An external OpenCode server's password comes as a commander secret. It is kept in this
//!   machine's keychain, never in a file, so the next start can reach the server before the
//!   commander is linked ([`external`]).
//! - `provider.*` commands ask the backend: listing, signing in and out, switching accounts,
//!   only ever when the user asks.

use std::path::Path;
use std::sync::{PoisonError, RwLock, Weak};
use std::time::Duration;

use ftll_backend::{Backend, SignInOutcome, SignInStep};
use ftll_protocol::config::Secrets;
use ftll_protocol::provider::{self, Catalog, Command, Server, SignIn};
use ftll_protocol::settings::MachineSettings;
use ftll_protocol::{ErrorCode, MachineId, Reply, RpcError};

use crate::orchestrator::{Orchestrator, backend_error};

/// The keychain account holding the external OpenCode server's password.
pub const PASSWORD_ACCOUNT: &str = "opencode-external-password";

/// The settings as last applied, the server this machine's harness runs on, and the branch
/// prefix it started with.
#[derive(Default)]
pub struct Live {
    state: RwLock<State>,
    pub(crate) slots: tokio::sync::watch::Sender<Option<usize>>,
}

#[derive(Default)]
struct State {
    settings: MachineSettings,
    server: Option<Server>,
    machine: Option<MachineId>,
}

impl Live {
    fn read<T>(&self, f: impl FnOnce(&State) -> T) -> T {
        f(&self.state.read().unwrap_or_else(PoisonError::into_inner))
    }

    fn write(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.state.write().unwrap_or_else(PoisonError::into_inner));
    }

    pub fn get(&self) -> MachineSettings {
        self.read(|state| state.settings.clone())
    }

    pub fn set(&self, settings: MachineSettings) {
        let limit = settings
            .values
            .get(ftll_protocol::fleet::THREAD_SLOTS)
            .and_then(serde_json::Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| *n > 0);
        self.write(|state| {
            state.settings = settings;
            self.slots.send_if_modified(|current| {
                let changed = *current != limit;
                *current = limit;
                changed
            });
        });
    }

    /// Where the harness runs, as it was started.
    pub fn set_server(&self, server: Server) {
        self.write(|state| state.server = Some(server));
    }

    #[cfg(unix)]
    pub(crate) fn managed(&self) -> bool {
        self.read(|state| matches!(state.server, Some(Server::Managed)))
    }

    /// This machine's name, for answers that name it.
    pub fn set_machine(&self, machine: MachineId) {
        self.write(|state| state.machine = Some(machine));
    }

    pub(crate) fn idle_delay(&self) -> Duration {
        self.read(|state| {
            let minutes = state
                .settings
                .get("threads.idle_compact_minutes", None)
                .as_u64()
                .unwrap_or(0);
            Duration::from_secs(minutes.saturating_mul(60))
        })
    }

    /// When idle threads settle, when the commander set it: `Some(None)` never.
    pub fn settle_after(&self) -> Option<Option<Duration>> {
        self.read(|state| {
            let days = state.settings.values.get("threads.settle_days")?.as_u64()?;
            Some((days > 0).then(|| Duration::from_secs(days * 86_400)))
        })
    }

    // Text model (U6)
    /// The model that writes titles, summaries, commit messages and pull requests, when set.
    pub fn text_model(&self) -> Option<String> {
        self.read(|state| Some(state.settings.values.get("models.text")?.as_str()?.to_owned()))
    }

    // Thread extras (U4)
    /// Whether a thread settles as its pull request merges, when the commander set it.
    pub fn settle_on_merge(&self) -> Option<bool> {
        self.read(|state| state.settings.values.get("threads.settle_on_merge")?.as_bool())
    }
}

/// The secret the settings name as the external server's password, if they choose one.
pub fn password_name(settings: &MachineSettings) -> Option<String> {
    let name = settings.text("opencode.password", None);
    (settings.text("opencode.server", None) == "external" && !name.is_empty()).then_some(name)
}

/// The external OpenCode server the last applied settings name, with its password from the
/// keychain: `None` runs FTLL's own. Blocking.
pub fn external(opencode_dir: &Path, keychain: &ftll_keychain::Keychain) -> Option<(String, String)> {
    let stored = crate::loadout::files::load(opencode_dir).ok()??;
    let settings = stored.settings;
    if settings.text("opencode.server", None) != "external" {
        return None;
    }
    let url = settings.text("opencode.url", None);
    if url.is_empty() {
        tracing::warn!(
            "the settings choose an external OpenCode server but name no address; running FTLL's own"
        );
        return None;
    }
    match keychain.get(PASSWORD_ACCOUNT) {
        Ok(Some(password)) => Some((url, password)),
        _ => {
            tracing::warn!(
                "no password for the external OpenCode server in the keychain yet; running FTLL's own"
            );
            None
        }
    }
}

/// What this satellite does with each applied bundle's settings: keeps them, sets the branch
/// prefixes, and keeps (or forgets) the external server's password.
pub fn hook<B: Backend>(
    orchestrator: Weak<Orchestrator<B>>,
    default_prefix: String,
    keychain: ftll_keychain::Keychain,
) -> crate::loadout::SettingsHook {
    Box::new(move |settings: &MachineSettings, secrets: &Secrets| {
        let Some(orchestrator) = orchestrator.upgrade() else {
            return;
        };
        take(&orchestrator, settings, &default_prefix);
        let password = password_name(settings).and_then(|name| secrets.0.get(&name).cloned());
        let keychain = keychain.clone();
        // The keychain may block (macOS asks it over IPC): off the async workers.
        tokio::task::spawn_blocking(move || {
            let kept = match password {
                Some(value) => keychain.set(PASSWORD_ACCOUNT, value.expose()).map(drop),
                None => keychain.delete(PASSWORD_ACCOUNT),
            };
            if let Err(error) = kept {
                tracing::warn!(%error, "could not keep the external OpenCode server's password");
            }
        });
    })
}

/// Takes `settings` on this machine: keeps them and sets the branch prefixes.
pub fn take<B: Backend>(orchestrator: &Orchestrator<B>, settings: &MachineSettings, default_prefix: &str) {
    orchestrator.settings.set(settings.clone());
    // Baku (B1): installed in the background where 3D is on (the default).
    if let Some(home) = crate::baku::home() {
        let on = settings
            .values
            .get(ftll_protocol::fleet::THREE_D)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true);
        crate::baku::auto::want(&home.data, on);
    }
    let mut git = orchestrator.git.config();
    git.prefix = settings
        .values
        .get("git.branch_prefix")
        .and_then(|value| value.as_str())
        .unwrap_or(default_prefix)
        .to_owned();
    git.prefixes = settings
        .projects
        .iter()
        .filter_map(|(project, values)| {
            let prefix = values.get("git.branch_prefix")?.as_str()?;
            Some((project.clone(), prefix.to_owned()))
        })
        .collect();
    orchestrator.git.configure(git);
    // Projects and scripts: the first settings that keep a default branch up to date pull it.
    let wanted = settings.values.get("git.auto_pull").and_then(|v| v.as_bool()) == Some(true)
        || settings
            .projects
            .values()
            .any(|values| values.get("git.auto_pull").and_then(|v| v.as_bool()) == Some(true));
    if wanted
        && !orchestrator
            .git
            .auto_pulled
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        && let Some(me) = orchestrator.me.upgrade()
    {
        tokio::spawn(async move { me.auto_pull_all().await });
    }
}

fn wait() -> Duration {
    Duration::from_millis(provider::WAIT_MS)
}

impl<B: Backend> Orchestrator<B> {
    /// Answers one `provider.*` command from this machine's backend.
    pub(crate) async fn provider(&self, command: Command) -> Result<Reply, RpcError> {
        command
            .validate()
            .map_err(|error| RpcError::new(ErrorCode::BadRequest, error))?;
        let backend = self.backend()?;
        if !backend.capabilities().providers {
            return Err(RpcError::new(
                ErrorCode::Unsupported,
                "this machine's agent backend can't list or sign in to providers",
            ));
        }
        let machine = command
            .machine()
            .cloned()
            .or_else(|| self.settings.read(|state| state.machine.clone()))
            .unwrap_or_else(|| "this-machine".into());
        let state = |outcome: SignInOutcome| match outcome {
            SignInOutcome::State(state) => Ok(Reply::Provider(provider::Reply::SignInState { state })),
            SignInOutcome::Started { .. } => Err(RpcError::new(
                ErrorCode::Internal,
                "the backend started a sign-in it was not asked to",
            )),
        };
        match command {
            Command::List { .. } => {
                let listed = backend.providers().await.map_err(backend_error)?;
                let settings = self.settings.get();
                let disabled = settings.get("providers.disabled", None);
                let disabled: Vec<&str> = disabled
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|value| value.as_str())
                    .collect();
                let mut providers = listed.providers;
                providers.retain(|provider| crate::credentials::dispatch::public(&provider.id));
                providers.truncate(provider::MAX_PROVIDERS);
                for provider in &mut providers {
                    provider.disabled = disabled.contains(&provider.id.as_str());
                }
                Ok(Reply::Provider(provider::Reply::Catalog {
                    catalog: Catalog {
                        machine,
                        harness: listed.harness,
                        server: self
                            .settings
                            .read(|state| state.server.clone())
                            .unwrap_or(Server::Managed),
                        default_model: listed
                            .default_model
                            .filter(|m| crate::credentials::dispatch::public(m)),
                        providers,
                    },
                }))
            }
            Command::SignIn { provider, method, .. } => {
                let started = backend
                    .sign_in(SignInStep::Start {
                        provider: provider.clone(),
                        method,
                        // BYOK (K1): accounts start theirs with `credentials.sign_in`.
                        answers: Default::default(),
                        label: None,
                    })
                    .await
                    .map_err(backend_error)?;
                let SignInOutcome::Started {
                    attempt,
                    url,
                    instructions,
                    paste,
                    expires_at,
                } = started
                else {
                    return Err(RpcError::new(ErrorCode::Backend, "the sign-in didn't start"));
                };
                Ok(Reply::Provider(provider::Reply::SignIn {
                    sign_in: SignIn {
                        machine,
                        provider,
                        attempt,
                        url,
                        code: provider::code_in(&instructions),
                        instructions,
                        paste,
                        expires_at,
                    },
                }))
            }
            Command::SignInWait {
                provider, attempt, ..
            } => state(
                backend
                    .sign_in(SignInStep::Wait {
                        provider,
                        attempt,
                        wait: wait(),
                    })
                    .await
                    .map_err(backend_error)?,
            ),
            Command::SignInCode {
                provider,
                attempt,
                code,
                ..
            } => state(
                backend
                    .sign_in(SignInStep::Code {
                        provider,
                        attempt,
                        code,
                    })
                    .await
                    .map_err(backend_error)?,
            ),
            Command::SignInCancel {
                provider, attempt, ..
            } => {
                backend
                    .sign_in(SignInStep::Cancel { provider, attempt })
                    .await
                    .map_err(backend_error)?;
                Ok(Reply::Accepted)
            }
            Command::Account {
                provider,
                account,
                action,
                ..
            } => {
                backend
                    .account(&provider, &account, action)
                    .await
                    .map_err(backend_error)?;
                Ok(Reply::Accepted)
            }
        }
    }
}
