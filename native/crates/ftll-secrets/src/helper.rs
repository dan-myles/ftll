//! The operator vault: a program the operator chose, asked for one secret at a time, the way git
//! asks a credential helper or the AWS CLI asks a `credential_process`. It lets the operator keep
//! FTLL's secrets in whatever vault they already trust (1Password's `op`, `pass`, Bitwarden,
//! Deadbolt, a hardware-backed store) and move the commander without moving the secrets.
//!
//! ## Protocol (`ftll-secret-helper/1`)
//!
//! FTLL runs `<argv...> <verb>`, never through a shell, with one JSON object on stdin:
//!
//! ```text
//! {"protocol":1,"name":"provider/boat/api-key"}                       get, erase, status
//! {"protocol":1,"name":"provider/boat/api-key","value":"…"}           put, rotate
//! ```
//!
//! (`status` gets `{"protocol":1}`.) Verbs:
//!
//! | verb | does | stdout |
//! | --- | --- | --- |
//! | `get` | prints the value | `{"value":"…"}` |
//! | `put` | files a new secret; exit 5 if the name is taken | nothing |
//! | `rotate` | replaces an existing secret's value; exit 2 if absent | nothing |
//! | `erase` | forgets it; absent is fine | nothing |
//! | `status` | says whether this commander can use the vault now | nothing |
//!
//! Exit codes: 0 done, 2 not found, 3 locked, 4 this commander isn't authorised (never was, or
//! was revoked), 5 already exists, anything else a failure. The first line of stderr is shown to
//! the operator with the error ("run `op signin`"), so it must never contain a value.
//!
//! Every call has a deadline ([`DEADLINE`]) and bounded output. A program that is missing, hangs
//! or exits otherwise is the vault being unavailable: FTLL fails closed and never looks
//! elsewhere.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::{
    Metadata, Scheme, SecretError, SecretName, SecretRef, SecretStore, SecretValue, Status, check_scheme,
    check_value, now_ms, process,
};

/// The protocol version FTLL speaks.
pub const PROTOCOL: u32 = 1;
/// How long one call may take. Generous: a vault may wait on a touch or a network round trip.
pub const DEADLINE: Duration = Duration::from_secs(30);

/// Which program to run, from the commander's settings. Not secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelperConfig {
    /// The program and its leading arguments; the verb is added last.
    pub argv: Vec<String>,
}

#[derive(Serialize)]
struct Request<'a> {
    protocol: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<&'a str>,
}

#[derive(Deserialize)]
struct Got {
    value: Zeroizing<String>,
}

/// The operator's vault, through their helper program.
#[derive(Debug, Clone)]
pub struct HelperStore {
    config: HelperConfig,
    deadline: Duration,
}

impl HelperStore {
    pub fn new(config: HelperConfig) -> Self {
        Self {
            config,
            deadline: DEADLINE,
        }
    }

    /// The same store with another deadline (tests).
    pub fn with_deadline(mut self, deadline: Duration) -> Self {
        self.deadline = deadline;
        self
    }

    fn program(&self) -> &str {
        self.config
            .argv
            .first()
            .map_or("the vault helper", String::as_str)
    }

    /// Runs `verb`, mapping its exit code to an error. `Ok` holds stdout.
    fn call(
        &self,
        verb: &str,
        name: Option<&SecretName>,
        value: Option<&SecretValue>,
    ) -> Result<Zeroizing<Vec<u8>>, SecretError> {
        let request = Request {
            protocol: PROTOCOL,
            name: name.map(SecretName::as_str),
            value: value.map(SecretValue::expose),
        };
        let stdin = Zeroizing::new(serde_json::to_vec(&request).map_err(|error| SecretError::Failed {
            reason: error.to_string(),
        })?);
        let mut argv = self.config.argv.clone();
        argv.push(verb.to_owned());
        let output = process::run(&argv, &[], &[], &stdin, self.deadline)?;
        let hint = |fallback: &str| {
            if output.hint.is_empty() {
                fallback.to_owned()
            } else {
                output.hint.clone()
            }
        };
        let missing = || SecretError::NotFound {
            name: name.cloned().unwrap_or_else(|| SecretName("?".into())),
        };
        match output.code {
            Some(0) => Ok(output.stdout),
            Some(2) => Err(missing()),
            Some(3) => Err(SecretError::Locked {
                hint: hint("unlock it, then try again"),
            }),
            Some(4) => Err(SecretError::NotAuthorized {
                hint: hint("authorise this commander on your vault"),
            }),
            Some(5) => Err(SecretError::Exists {
                name: name.cloned().unwrap_or_else(|| SecretName("?".into())),
            }),
            Some(code) => Err(SecretError::Failed {
                reason: format!("{} {verb} exited {code}: {}", self.program(), hint("no message")),
            }),
            None => Err(SecretError::Unavailable {
                reason: format!("{} {verb} was killed by a signal", self.program()),
            }),
        }
    }
}

impl SecretStore for HelperStore {
    fn scheme(&self) -> Scheme {
        Scheme::Helper
    }

    fn describe(&self) -> String {
        format!("your vault ({})", self.program())
    }

    fn status(&self) -> Status {
        match self.call("status", None, None) {
            Ok(_) => Status::Ok,
            Err(SecretError::Locked { hint }) => Status::Locked { hint },
            Err(SecretError::NotAuthorized { hint }) => Status::NotAuthorized { hint },
            Err(error) => Status::Unavailable {
                reason: error.to_string(),
            },
        }
    }

    fn resolve(&self, reference: &SecretRef) -> Result<SecretValue, SecretError> {
        check_scheme(self, reference)?;
        let stdout = self.call("get", Some(&reference.name), None)?;
        let got: Got = serde_json::from_slice(&stdout).map_err(|_| SecretError::Failed {
            reason: format!(
                "{} get printed something that isn't {{\"value\":…}}",
                self.program()
            ),
        })?;
        let value = SecretValue(got.value);
        check_value(&value)?;
        Ok(value)
    }

    fn put(
        &self,
        name: &SecretName,
        value: &SecretValue,
        mut metadata: Metadata,
    ) -> Result<SecretRef, SecretError> {
        check_value(value)?;
        self.call("put", Some(name), Some(value))?;
        let now = now_ms();
        metadata.created_ms = now;
        metadata.updated_ms = now;
        Ok(SecretRef {
            scheme: Scheme::Helper,
            name: name.clone(),
            version: 1,
            metadata,
        })
    }

    fn rotate(&self, reference: &SecretRef, value: &SecretValue) -> Result<SecretRef, SecretError> {
        check_scheme(self, reference)?;
        check_value(value)?;
        self.call("rotate", Some(&reference.name), Some(value))?;
        let mut next = reference.clone();
        next.version += 1;
        next.metadata.updated_ms = now_ms();
        Ok(next)
    }

    fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        check_scheme(self, reference)?;
        match self.call("erase", Some(&reference.name), None) {
            Ok(_) | Err(SecretError::NotFound { .. }) => Ok(()),
            Err(error) => Err(error),
        }
    }
}
