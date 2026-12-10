//! deadbolt (github.com/anomalyco/deadbolt, alpha): a password manager whose vault syncs device to
//! device. A loadout may name `deadbolt://[vault/]item/field` instead of a commander secret; each
//! satellite resolves it from its own vault, so the commander never sees the value. The machine
//! must be a paired deadbolt device (`deadbolt join` there, `deadbolt approve` on one that has
//! the vault).
//!
//! - **Check** ([`Deadbolt::check`]): `deadbolt run --env FTLL_CHECK_n=REF… -- true` resolves every
//!   reference and prints nothing. Locked is exit 3, refused is exit 4 (deadbolt's own codes).
//! - **Read** ([`Deadbolt::read`]): `deadbolt read REF` prints one value, for the references only
//!   OpenCode can use (a remote server's header); the value goes to OpenCode's environment.
//! - **Probe** ([`Deadbolt::probe`]): whether deadbolt is installed and unlocked, for `ftll
//!   doctor`, from `deadbolt status`, never printing a value.
//!
//! Every call has a deadline, so a locked vault waiting on a person is an error, not a hang.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The variable naming the `deadbolt` program (else `deadbolt` on `PATH`).
pub const ENV: &str = "FTLL_DEADBOLT";
/// How long one deadbolt call may take.
pub const DEADLINE: Duration = Duration::from_secs(15);

/// deadbolt's exit code for a locked vault, and for a caller it refuses.
const LOCKED: i32 = 3;
const FORBIDDEN: i32 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deadbolt {
    pub program: PathBuf,
    pub deadline: Duration,
}

impl Default for Deadbolt {
    fn default() -> Self {
        Self::from_env()
    }
}

/// How deadbolt is on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    Missing,
    Unlocked,
    Locked,
    /// It answered something else: the first line it said.
    Other(String),
}

struct Ran {
    code: Option<i32>,
    stdout: Vec<u8>,
    stderr: String,
}

impl Deadbolt {
    pub fn from_env() -> Self {
        Self {
            program: std::env::var_os(ENV).map_or_else(|| PathBuf::from("deadbolt"), PathBuf::from),
            deadline: DEADLINE,
        }
    }

    pub fn at(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            deadline: DEADLINE,
        }
    }

    /// The program as `opencode.json` names it.
    pub fn program(&self) -> String {
        self.program.display().to_string()
    }

    /// Runs deadbolt with `args`, never waiting past the deadline. Blocking.
    fn run(&self, args: &[String]) -> Result<Ran, String> {
        let mut child = Command::new(&self.program)
            .args(args)
            .env("DEADBOLT_NO_UI", "1")
            .env("DEADBOLT_NO_UPDATE_CHECK", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => format!(
                    "deadbolt isn't installed on this machine (looked for {}); install it and pair this machine \
                     with `deadbolt join`, or use secret: references instead",
                    self.program.display()
                ),
                _ => format!("could not start deadbolt: {error}"),
            })?;
        let mut stdout = child.stdout.take().expect("piped");
        let mut stderr = child.stderr.take().expect("piped");
        let out = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stdout.read_to_end(&mut bytes);
            bytes
        });
        let err = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            text
        });
        let deadline = Instant::now() + self.deadline;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "deadbolt didn't answer within {}s; is its daemon stuck waiting to be unlocked?",
                        self.deadline.as_secs()
                    ));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(error) => return Err(format!("waiting for deadbolt: {error}")),
            }
        };
        Ok(Ran {
            code: status.code(),
            stdout: out.join().unwrap_or_default(),
            stderr: err.join().unwrap_or_default(),
        })
    }

    fn failure(ran: &Ran, what: &str) -> String {
        let said = ran
            .stderr
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("")
            .trim();
        match ran.code {
            Some(LOCKED) => {
                "deadbolt is locked on this machine: unlock it with `deadbolt unlock` (an unattended \
                             machine can unlock with DEADBOLT_PASSPHRASE in its service's environment)"
                    .into()
            }
            Some(FORBIDDEN) => format!("deadbolt refused FTLL {what}: {said}"),
            _ => format!("deadbolt couldn't {what}: {said}"),
        }
    }

    /// Whether every reference in `refs` resolves, without printing any value. Blocking.
    pub fn check<'a>(&self, refs: impl IntoIterator<Item = &'a String>) -> Result<usize, String> {
        let mut args = vec!["run".to_owned()];
        let mut count = 0;
        for (n, reference) in refs.into_iter().enumerate() {
            args.extend(["--env".to_owned(), format!("FTLL_CHECK_{n}={reference}")]);
            count += 1;
        }
        if count == 0 {
            return Ok(0);
        }
        args.extend(["--".to_owned(), "true".to_owned()]);
        let ran = self.run(&args)?;
        if ran.code == Some(0) {
            Ok(count)
        } else {
            Err(Self::failure(&ran, "resolve the loadout's references"))
        }
    }

    /// One reference's value. Blocking.
    pub fn read(&self, reference: &str) -> Result<String, String> {
        let ran = self.run(&["read".to_owned(), reference.to_owned()])?;
        if ran.code != Some(0) {
            return Err(Self::failure(&ran, &format!("read {reference}")));
        }
        let value = String::from_utf8(ran.stdout).map_err(|_| format!("{reference} isn't text"))?;
        let value = value.strip_suffix('\n').unwrap_or(&value);
        Ok(value.strip_suffix('\r').unwrap_or(value).to_owned())
    }

    /// Whether deadbolt is installed and unlocked here. Blocking.
    pub fn probe(&self) -> Probe {
        match self.run(&["status".to_owned()]) {
            Err(error) if error.starts_with("deadbolt isn't installed") => Probe::Missing,
            Err(error) => Probe::Other(error),
            Ok(ran) => {
                let said = format!("{}\n{}", String::from_utf8_lossy(&ran.stdout), ran.stderr).to_lowercase();
                if ran.code == Some(LOCKED) || (said.contains("locked") && !said.contains("unlocked")) {
                    Probe::Locked
                } else if ran.code == Some(0) {
                    Probe::Unlocked
                } else {
                    Probe::Other(
                        said.lines()
                            .find(|line| !line.trim().is_empty())
                            .unwrap_or("")
                            .trim()
                            .to_owned(),
                    )
                }
            }
        }
    }
}

#[cfg(all(test, unix))]
pub(crate) mod tests {
    use super::*;

    /// A stand-in `deadbolt`: `state` beside it says `locked` or `unlocked`; it knows two items.
    pub fn fake(dir: &std::path::Path) -> PathBuf {
        let program = dir.join("deadbolt");
        std::fs::write(
            &program,
            r#"#!/bin/sh
here=$(dirname "$0")
state=$(cat "$here/state" 2>/dev/null || echo unlocked)
value() {
  case "$1" in
    deadbolt://work/db/password) printf 'db-pass-value-31337' ;;
    deadbolt://work/api/token) printf 'api-token-value-27182' ;;
    deadbolt://AI/OpenAI/key) printf 'sk-openai-fake-value-16180' ;;
    *) return 1 ;;
  esac
}
case "$1" in
  status) echo "vault: $state"; [ "$state" = unlocked ] || exit 3 ;;
  read)
    [ "$state" = locked ] && { echo "error: locked" >&2; exit 3; }
    value "$2" || { echo "error: no item matches $2" >&2; exit 2; } ;;
  run)
    [ "$state" = locked ] && { echo "error: locked" >&2; exit 3; }
    shift
    while [ "$1" != "--" ]; do
      case "$1" in
        --env) shift; value "${1#*=}" > /dev/null || { echo "error: no item matches ${1#*=}" >&2; exit 2; }; export "${1%%=*}=$(value "${1#*=}")" ;;
        --broker) ;;
        --route) shift; echo "$1" >> "$here/routes" ;;
      esac
      shift
    done
    shift
    exec "$@" ;;
esac
"#,
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    #[test]
    fn references_resolve_without_printing_and_a_locked_vault_says_how_to_unlock() {
        let dir = tempfile::tempdir().unwrap();
        let deadbolt = Deadbolt::at(fake(dir.path()));
        assert_eq!(deadbolt.probe(), Probe::Unlocked);
        let refs = [
            "deadbolt://work/db/password".to_owned(),
            "deadbolt://work/api/token".to_owned(),
        ];
        assert_eq!(deadbolt.check(&refs), Ok(2));
        assert_eq!(
            deadbolt.read("deadbolt://work/api/token").unwrap(),
            "api-token-value-27182"
        );
        let missing = deadbolt
            .check(&["deadbolt://work/nope/x".to_owned()])
            .unwrap_err();
        assert!(missing.contains("no item matches"), "{missing}");
        std::fs::write(dir.path().join("state"), "locked").unwrap();
        assert_eq!(deadbolt.probe(), Probe::Locked);
        let locked = deadbolt.check(&refs).unwrap_err();
        assert!(
            locked.contains("deadbolt unlock") && locked.contains("DEADBOLT_PASSPHRASE"),
            "{locked}"
        );
        assert!(
            deadbolt
                .read("deadbolt://work/api/token")
                .unwrap_err()
                .contains("locked")
        );
    }

    #[test]
    fn a_missing_or_stuck_deadbolt_is_an_error_not_a_hang() {
        let dir = tempfile::tempdir().unwrap();
        let missing = Deadbolt::at(dir.path().join("nowhere"));
        assert_eq!(missing.probe(), Probe::Missing);
        assert!(
            missing
                .check(&["deadbolt://a/b".to_owned()])
                .unwrap_err()
                .contains("isn't installed")
        );
        let stuck = dir.path().join("stuck");
        std::fs::write(&stuck, "#!/bin/sh\nsleep 30\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o755)).unwrap();
        let stuck = Deadbolt {
            program: stuck,
            deadline: Duration::from_millis(300),
        };
        let started = Instant::now();
        assert!(
            stuck
                .read("deadbolt://a/b")
                .unwrap_err()
                .contains("didn't answer")
        );
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
