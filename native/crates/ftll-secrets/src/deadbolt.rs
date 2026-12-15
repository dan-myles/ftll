//! Deadbolt (github.com/anomalyco/deadbolt), opt-in and **alpha**: FTLL's secrets as items in a
//! Deadbolt vault the operator set aside for FTLL (`ftll` by default), through the `deadbolt` CLI.
//! FTLL links none of Deadbolt's code or crypto; Deadbolt's own daemon and iroh sync run beside
//! FTLL's, and FTLL's trust and identity don't depend on them. See `docs/SECRETS.md` §5 for the
//! evaluation and what this adapter can and can't serve.
//!
//! Each secret is an `api` item titled `ftll/<name>`, its value in the `credential` field.
//!
//! - **Authorising a commander** is Deadbolt's pairing: `deadbolt join` on the commander, then
//!   `deadbolt approve <code> --vault ftll` on a device that has the vault. A commander that
//!   never joined, or was removed (`deadbolt devices remove`), answers
//!   [`SecretError::NotAuthorized`].
//! - **Locked** is exit 3: [`SecretError::Locked`]. FTLL never unlocks on its own unless the
//!   operator chose an unlock source ([`DeadboltStore::unlock`]); it never reads
//!   `DEADBOLT_PASSPHRASE`, and scrubs it from every call.
//! - **A removed device keeps its last copy.** Deadbolt's local read still answers after the
//!   device is removed (observed on dev-198), so [`SecretStore::resolve`] syncs first and refuses
//!   when a peer says this device isn't a member. Offline, it can't tell: rotate the real key
//!   after removing a commander.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{
    Metadata, Scheme, SecretError, SecretName, SecretRef, SecretStore, SecretValue, Status, check_scheme,
    check_value, now_ms, process,
};

/// The vault FTLL uses unless the operator names another.
pub const DEFAULT_VAULT: &str = "ftll";
/// How long one `deadbolt` call may take. Sync dials peers, so it gets the longest.
pub const DEADLINE: Duration = Duration::from_secs(30);
/// Never passed to Deadbolt by accident: unlocking is an explicit, separate step.
const PASSPHRASE_ENV: &str = "DEADBOLT_PASSPHRASE";

/// Where Deadbolt is and which vault holds FTLL's secrets. Not secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeadboltConfig {
    /// The `deadbolt` program.
    pub program: PathBuf,
    /// The vault set aside for FTLL.
    pub vault: String,
    /// Extra environment for every call (tests: `DEADBOLT_HOME` and the XDG folders of a
    /// throwaway home).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<(String, String)>,
}

impl DeadboltConfig {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            vault: DEFAULT_VAULT.into(),
            env: Vec::new(),
        }
    }
}

/// Secrets in a Deadbolt vault.
#[derive(Debug, Clone)]
pub struct DeadboltStore {
    config: DeadboltConfig,
}

fn title(name: &SecretName) -> String {
    format!("ftll/{name}")
}

/// A `deadbolt://` reference to `name`'s value: `/` in the title is `%2F`.
fn reference(vault: &str, name: &SecretName) -> String {
    format!("deadbolt://{vault}/{}/credential", title(name).replace('/', "%2F"))
}

impl DeadboltStore {
    pub fn new(config: DeadboltConfig) -> Self {
        Self { config }
    }

    fn authorise_hint(&self) -> String {
        format!(
            "run `deadbolt join` on this commander, then `deadbolt approve <code> --vault {}` on a device that has the vault",
            self.config.vault
        )
    }

    /// Runs `deadbolt <args>`, mapping Deadbolt's failures to errors. `Ok` holds stdout.
    fn call(&self, args: &[&str], stdin: &[u8]) -> Result<process::Output, SecretError> {
        let mut argv = vec![self.config.program.to_string_lossy().into_owned()];
        argv.extend(args.iter().map(|arg| (*arg).to_owned()));
        let mut env = self.config.env.clone();
        env.push(("DEADBOLT_NO_UI".into(), "1".into()));
        env.push(("DEADBOLT_NO_UPDATE_CHECK".into(), "1".into()));
        let output = process::run(&argv, &env, &[PASSPHRASE_ENV], stdin, DEADLINE)?;
        // Sync reports each peer on stdout, other failures go to stderr.
        let stdout = String::from_utf8_lossy(&output.stdout);
        let says = |text: &str| output.stderr.contains(text) || stdout.contains(text);
        match output.code {
            Some(0) => Ok(output),
            Some(3) => Err(SecretError::Locked {
                hint: "run `deadbolt unlock` on this commander".into(),
            }),
            Some(4) => Err(SecretError::NotAuthorized {
                hint: format!("Deadbolt refused this caller: {}", output.hint),
            }),
            _ if says("not set up") || says("no vault named") || says("not a member") => {
                Err(SecretError::NotAuthorized {
                    hint: self.authorise_hint(),
                })
            }
            Some(code) => Err(SecretError::Failed {
                reason: format!("deadbolt {} exited {code}: {}", args[0], output.hint),
            }),
            None => Err(SecretError::Unavailable {
                reason: "deadbolt was killed by a signal".into(),
            }),
        }
    }

    fn vault_args<'a>(&'a self, verb: &'a str) -> Vec<&'a str> {
        vec![verb, "--vault", &self.config.vault]
    }

    /// Asks a peer whether this device is still a member. Offline, or alone in the vault, it
    /// passes: Deadbolt can't say.
    fn check_membership(&self) -> Result<(), SecretError> {
        match self.call(&self.vault_args("sync"), &[]) {
            Ok(_) | Err(SecretError::Failed { .. }) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// The short ids of items titled for `name`.
    fn find(&self, name: &SecretName) -> Result<Vec<String>, SecretError> {
        let wanted = title(name);
        let mut args = self.vault_args("ls");
        args.extend(["--type", "api", &wanted]);
        let output = self.call(&args, &[])?;
        Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                let mut columns = line.split('\t');
                let id = columns.next()?;
                (columns.next()? == wanted).then(|| id.to_owned())
            })
            .collect())
    }

    /// Unlocks Deadbolt with `passphrase`, from an unlock source the operator chose (their OS
    /// keychain, say). Never called unless they did.
    pub fn unlock(&self, passphrase: &SecretValue) -> Result<(), SecretError> {
        let mut line = zeroize::Zeroizing::new(passphrase.expose().as_bytes().to_vec());
        line.push(b'\n');
        self.call(&["unlock", "--passphrase-stdin"], &line).map(drop)
    }
}

impl SecretStore for DeadboltStore {
    fn scheme(&self) -> Scheme {
        Scheme::Deadbolt
    }

    fn describe(&self) -> String {
        format!("Deadbolt (alpha), vault {}", self.config.vault)
    }

    fn status(&self) -> Status {
        let state = match self.call(&["debug", "daemon", "status"], &[]) {
            Ok(output) => String::from_utf8_lossy(&output.stdout).into_owned(),
            Err(error) => return Status::Unavailable {
                reason: error.to_string(),
            },
        };
        let last = state.lines().last().unwrap_or_default().trim();
        match last {
            "unlocked" => match self.check_membership().and_then(|()| self.find(&SecretName("probe".into()))) {
                Ok(_) => Status::Ok,
                Err(SecretError::Locked { hint }) => Status::Locked { hint },
                Err(SecretError::NotAuthorized { hint }) => Status::NotAuthorized { hint },
                Err(error) => Status::Unavailable {
                    reason: error.to_string(),
                },
            },
            "locked" => Status::Locked {
                hint: "run `deadbolt unlock` on this commander".into(),
            },
            "not set up" => Status::NotAuthorized {
                hint: self.authorise_hint(),
            },
            other => Status::Unavailable {
                reason: format!("Deadbolt says {other:?}"),
            },
        }
    }

    fn resolve(&self, reference: &SecretRef) -> Result<SecretValue, SecretError> {
        check_scheme(self, reference)?;
        self.check_membership()?;
        let target = self::reference(&self.config.vault, &reference.name);
        match self.call(&["read", &target], &[]) {
            Ok(output) => {
                let mut bytes = output.stdout;
                // `read` ends the value with one newline.
                if bytes.last() == Some(&b'\n') {
                    bytes.pop();
                }
                let text = std::str::from_utf8(&bytes).map_err(|_| SecretError::Failed {
                    reason: "Deadbolt's value isn't text".into(),
                })?;
                let value = SecretValue::new(text);
                check_value(&value)?;
                Ok(value)
            }
            Err(SecretError::Failed { reason }) if reason.contains("no item titled") => Err(SecretError::NotFound {
                name: reference.name.clone(),
            }),
            Err(error) => Err(error),
        }
    }

    fn put(&self, name: &SecretName, value: &SecretValue, mut metadata: Metadata) -> Result<SecretRef, SecretError> {
        check_value(value)?;
        if !self.find(name)?.is_empty() {
            return Err(SecretError::Exists { name: name.clone() });
        }
        let wanted = title(name);
        let mut args = self.vault_args("new");
        args.extend(["api", "credential=-", "--name", &wanted]);
        self.call(&args, value.expose().as_bytes())?;
        let now = now_ms();
        metadata.created_ms = now;
        metadata.updated_ms = now;
        Ok(SecretRef {
            scheme: Scheme::Deadbolt,
            name: name.clone(),
            version: 1,
            metadata,
        })
    }

    fn rotate(&self, reference: &SecretRef, value: &SecretValue) -> Result<SecretRef, SecretError> {
        check_scheme(self, reference)?;
        check_value(value)?;
        let ids = self.find(&reference.name)?;
        let [id] = ids.as_slice() else {
            return Err(if ids.is_empty() {
                SecretError::NotFound {
                    name: reference.name.clone(),
                }
            } else {
                SecretError::Failed {
                    reason: format!("{} items are titled {}; keep one", ids.len(), title(&reference.name)),
                }
            });
        };
        let mut args = self.vault_args("set");
        args.extend([id.as_str(), "credential=-"]);
        self.call(&args, value.expose().as_bytes())?;
        let mut next = reference.clone();
        next.version += 1;
        next.metadata.updated_ms = now_ms();
        Ok(next)
    }

    /// Moves the item to Deadbolt's deleted items (`deadbolt restore` brings it back). Its value
    /// also stays in the vault's history: rotate the real key if it must be gone.
    fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        check_scheme(self, reference)?;
        for id in self.find(&reference.name)? {
            let mut args = self.vault_args("rm");
            args.push(&id);
            self.call(&args, &[])?;
        }
        Ok(())
    }
}
